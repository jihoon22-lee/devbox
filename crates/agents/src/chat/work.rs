//! What still runs in a conversation, and holding it while its task ends or its tool is replaced.

use super::{
    actor::{ActorMessage, runs},
    model::{ChatProcess, ChatRecord},
    procs::{self, Own, Proc, host_generation, line, of_scopes, of_task},
    reopen::ReopenFor,
    store::{self as chats, ReadChat},
};
use crate::{
    model::{AgentMode, AgentTask, AgentsError},
    resources::control_group,
    service::{AgentsService, Result},
};
use devbox_harness::adapter::{self, Tool};
use devbox_protocol::{Fail, Internal};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{convert::Infallible, path::Path, sync::Arc};
use tokio::{
    sync::oneshot,
    time::{Duration, Instant, sleep, timeout},
};

/// How many of the running things an answer names; it counts all of them.
const NAMED: usize = 20;
/// How long the processes of a task may take to be read.
const READ: Duration = Duration::from_secs(5);
/// How long what is told to end has, without a scope that would do it.
const END: Duration = Duration::from_secs(2);
const PROC: &str = "/proc";
const CGROUPS: &str = "/sys/fs/cgroup";

/// What an end of the conversation's tool would end too.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StillRunning {
    /// A turn is open, or an instruction is on its way.
    pub turn: bool,
    pub items: Vec<String>,
    pub total: u32,
    /// Everything could be read. What is not known counts as running.
    pub known: bool,
}

/// The processes of a task.
pub(super) struct Processes {
    /// Of every generation, the oldest first.
    all: Vec<Proc>,
    /// Those of the generation that was asked for.
    pub(super) now: Vec<(i32, u64)>,
}

async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(read)
        .await
        .internal("read the processes of a task")?
        // The kind alone: a path is nobody's business.
        .map_err(|error| Fail::Internal(format!("processes of a task: {:?}", error.kind())))
}

impl AgentsService {
    /// The processes of a task, `now` those of `generation`.
    pub(super) async fn processes(&self, id: &str, generation: u32) -> Result<Processes> {
        let read = async {
            if !self.use_scope {
                return self.by_environment(id, generation).await;
            }
            // A scope can end between two of the steps. The next list is without it.
            for _ in 0..2 {
                if let Ok(read) = self.in_scopes(id, generation).await {
                    return Ok(read);
                }
                sleep(Duration::from_millis(100)).await;
            }
            self.in_scopes(id, generation).await
        };
        let late = |_| Err(Fail::Internal("processes of a task: too slow".into()));
        timeout(READ, read)
            .await
            .unwrap_or_else(late)
            .inspect_err(|error| {
                tracing::warn!(agent = %id, generation, ?error, "what a task runs is not known");
            })
    }

    async fn in_scopes(&self, id: &str, generation: u32) -> Result<Processes> {
        let (mut present, mut before) = (Vec::new(), Vec::new());
        for scope in self.task_scopes(id).await? {
            if !scope.alive {
                continue;
            }
            let folder = control_group("systemctl".as_ref(), &scope.unit, READ)
                .await
                .internal("find an agent scope")?;
            let of = if scope.generation == Some(generation) {
                &mut present
            } else {
                &mut before
            };
            of.push(Path::new(CGROUPS).join(folder));
        }
        blocking(move || {
            let mut all = of_scopes(PROC.as_ref(), &present)?;
            let now = all.iter().map(Proc::id).collect();
            all.extend(of_scopes(PROC.as_ref(), &before)?);
            all.sort_by_key(|proc| (proc.started, proc.pid));
            Ok(Processes { all, now })
        })
        .await
    }

    /// Without scopes only the time tells the generations apart: all that runs in one came after
    /// its host.
    async fn by_environment(&self, id: &str, generation: u32) -> Result<Processes> {
        let (instance, task) = (self.paths.instance.as_str().to_owned(), id.to_owned());
        blocking(move || {
            let mut all = of_task(PROC.as_ref(), &instance, &task)?;
            // A daemon that was started from within the task is no work of it.
            all.retain(|proc| u32::try_from(proc.pid) != Ok(std::process::id()));
            let host = all
                .iter()
                .find(|proc| host_generation(proc, &instance, &task) == Some(generation))
                .map(|proc| proc.started);
            let present = all
                .iter()
                .filter(|proc| host.is_some_and(|host| proc.started >= host));
            let now = present.map(Proc::id).collect();
            Ok(Processes { all, now })
        })
        .await
    }

    pub(crate) async fn still_running(&self, task: &AgentTask) -> StillRunning {
        let id = task.id.clone();
        let read = self
            .db
            .read(move |tx| Ok((chats::read(tx, &id)?, chats::sending(tx, &id)?)))
            .await;
        let (chat, sending) = match read {
            Ok((ReadChat::Found(chat), sending)) => (Some(chat), sending),
            Ok((_, sending)) => (None, sending),
            Err(_) => (None, false),
        };
        let readable = chat.is_some();
        let (generation, record) = match chat {
            Some(chat) => (chat.generation, chat.record),
            None => (
                task.chat.map_or(0, |chat| chat.generation),
                ChatRecord::default(),
            ),
        };
        let tool = crate::profile::resolve(&self.profiles, &task.profile)
            .and_then(|profile| crate::profile::chat_family(&profile))
            .map(adapter::tool);
        let processes = self.processes(&task.id, generation).await;
        let on = record.process == ChatProcess::On;
        // Without its profile nobody knows whether the tool tells of its work.
        let told = tool.is_some_and(|tool| !tool.features().work) || record.work.is_some();
        let known = readable
            && processes.is_ok()
            && record.process != ChatProcess::Unknown
            && (!on || told);
        let processes = processes.unwrap_or(Processes {
            all: Vec::new(),
            now: Vec::new(),
        });
        let own = Own {
            instance: self.paths.instance.as_str(),
            task: &task.id,
            tool: record.tool_process,
            baseline: procs::baseline(&record, &processes.now),
            helpers: tool.map_or(&[], Tool::helpers),
        };
        let mut lines: Vec<&str> = procs::work(&processes.all, &own)
            .into_iter()
            .map(|proc| proc.command.as_str())
            .collect();
        // Work that is a process as well is among them already.
        let alone = lines.is_empty();
        let told = record.work.iter().flatten().filter(|_| on);
        lines.extend(
            told.filter(|work| alone || !work.process)
                .map(|work| work.command.as_str()),
        );
        StillRunning {
            turn: record.turn.is_some() || record.awaiting_turn.is_some() || sending,
            items: lines.iter().take(NAMED).copied().map(line).collect(),
            total: u32::try_from(lines.len()).unwrap_or(u32::MAX),
            known,
        }
    }

    /// The first step of every ending: from now on nothing of this conversation opens, sends or
    /// changes until the value is dropped. What still runs, or is not known, refuses it unless
    /// the user has confirmed that it ends. A command-line task is not held.
    pub(crate) async fn hold_chat(&self, task: &AgentTask, stop_running: bool) -> Result<HeldChat> {
        if task.mode != AgentMode::Chat {
            return Ok(HeldChat {
                stop_running,
                held: None,
            });
        }
        let service = self.chats.service()?;
        let (lets_go, until) = oneshot::channel();
        self.chats
            .ask(&task.id, |reply| ActorMessage::Hold { until, reply })
            .await?;
        let held = HeldChat {
            stop_running,
            held: Some(Held {
                service,
                id: task.id.clone(),
                _lets_go: lets_go,
            }),
        };
        if !stop_running {
            let left = self.still_running(task).await;
            let StillRunning {
                turn,
                items,
                total,
                known,
            } = left;
            if turn || total > 0 || !known {
                // How many alone: a command line can hold a secret.
                tracing::info!(agent = %task.id, turn, total, known, "what still runs is named first");
                return Err(AgentsError::WorkRunning {
                    state: task
                        .chat
                        .as_ref()
                        .map_or(0, |chat| chat.generation)
                        .to_string(),
                    turn,
                    items,
                    total,
                    known,
                }
                .into());
            }
        }
        Ok(held)
    }

    /// Ends every process of a conversation, of all its generations: what its tools started
    /// apart too.
    pub(crate) async fn end_processes(&self, id: &str) -> Result<()> {
        if self.use_scope {
            return self.stop_scopes(id).await;
        }
        let mut left = self.processes(id, 0).await?.all;
        for signal in [Signal::SIGTERM, Signal::SIGKILL] {
            for proc in left.iter().filter(|proc| runs(proc.id())) {
                let _ = kill(Pid::from_raw(proc.pid), signal);
            }
            let deadline = Instant::now() + END;
            while !left.is_empty() && Instant::now() < deadline {
                sleep(Duration::from_millis(20)).await;
                left = self.processes(id, 0).await?.all;
            }
        }
        if left.is_empty() {
            return Ok(());
        }
        Err(Fail::Internal(
            "a process of a conversation is still alive after stop".into(),
        ))
    }
}

/// A conversation that waits for whoever ends or reopens it. Dropping it lets go.
pub(crate) struct HeldChat {
    stop_running: bool,
    /// `None` for a command-line task.
    held: Option<Held>,
}

struct Held {
    service: Arc<AgentsService>,
    id: String,
    /// Its actor sees that this is gone, however that came.
    _lets_go: oneshot::Sender<Infallible>,
}

impl HeldChat {
    /// Ends the tool and opens the conversation again. It answers, and lets go, once the new
    /// generation is stored. What the user confirmed is ended before that.
    pub(crate) async fn reopen(self, why: ReopenFor) -> Result<()> {
        let stop_running = self.stop_running;
        let Some(held) = self.held else {
            return Err(AgentsError::NotChat {}.into());
        };
        held.service
            .chats
            .ask(&held.id, |reply| ActorMessage::ReopenHeld {
                why,
                stop_running,
                reply,
            })
            .await
    }
}
