//! What still runs in a conversation, and holding it while its task ends or its tool is replaced.

use super::{
    actor::{ActorMessage, runs},
    conversation::features_of,
    model::{ChatProcess, ChatRecord},
    procs::{self, Named, Own, Proc, host_generation, line, of_scopes, of_task},
    reopen::ReopenFor,
    store::{self as chats, ReadChat},
    wire::ConfigureChat,
};
use crate::{
    model::{AgentMode, AgentTask, AgentsError},
    resources::control_group,
    service::{AgentsService, Result},
};
use devbox_harness::{
    adapter::{Tool, TurnBy},
    client::own_uid,
};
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

/// What a confirmation is bound to. A list of what runs would be another one with every second of
/// a build.
struct Shown {
    generation: u32,
    /// The instruction that is open or on its way, as the number of those that went out by then.
    instruction: Option<u64>,
}

impl Shown {
    fn text(&self) -> String {
        let instruction = self.instruction.map(|number| number.to_string());
        format!("{}:{}", self.generation, instruction.unwrap_or_default())
    }

    /// Whether who confirmed `state` knew of all that is open or on its way now. What was open
    /// then may have ended.
    fn known_to(&self, state: &str) -> bool {
        let of = state.split_once(':').map(|(generation, _)| generation);
        match self.instruction {
            Some(_) => state == self.text(),
            None => of == Some(self.generation.to_string().as_str()),
        }
    }
}

/// What is stored of a conversation, as far as it can be read.
struct Stored {
    generation: u32,
    record: Option<ChatRecord>,
    /// An instruction is being sent.
    sending: bool,
    /// The database did not answer, so nothing is known. `record` alone can also be missing
    /// because this version cannot read it.
    failed: bool,
}

impl Stored {
    fn shown(&self) -> Shown {
        let record = self.record.as_ref();
        let open = record.is_some_and(|record| {
            let turn = record.turn.as_ref();
            record.awaiting_turn.is_some() || turn.is_some_and(|turn| turn.by == TurnBy::User)
        });
        Shown {
            generation: self.generation,
            // Nothing more goes out of a conversation that cannot be read.
            instruction: (open || self.sending).then(|| record.map_or(0, |record| record.sends)),
        }
    }

    fn known_to(&self, state: &str) -> bool {
        !self.failed && self.shown().known_to(state)
    }
}

/// What an end of the conversation's tool would end too.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StillRunning {
    /// Names this answer in the request that confirms it.
    pub state: String,
    /// A turn is open, or an instruction is on its way.
    pub turn: bool,
    pub items: Vec<String>,
    pub total: u32,
    /// Everything could be read. What is not known counts as running.
    pub known: bool,
}

impl StillRunning {
    /// Nothing ends that the user would have to be asked about.
    pub(super) fn none(&self) -> bool {
        !self.turn && self.total == 0 && self.known
    }

    /// What names it to the user, who has to say yes to its end.
    fn refusal(self, id: &str) -> Fail<AgentsError> {
        let StillRunning {
            state,
            turn,
            items,
            total,
            known,
        } = self;
        // How many alone: a command line can hold a secret.
        tracing::info!(agent = %id, turn, total, known, "what still runs is named first");
        AgentsError::WorkRunning {
            state,
            turn,
            items,
            total,
            known,
        }
        .into()
    }
}

/// The processes of a task.
pub(super) struct Processes {
    /// Of every generation, the oldest first.
    all: Vec<Proc>,
    /// Those of the generation that was asked for.
    pub(super) now: Vec<(i32, u64)>,
    /// There may be more of them.
    hidden: bool,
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

    /// All processes of a task that is in a terminal, `None` when there can be more.
    pub(crate) async fn terminal_processes(&self, id: &str) -> Option<Vec<Proc>> {
        // A terminal has no generation that would tell them apart.
        let read = self.processes(id, 0).await.ok()?;
        (!read.hidden).then_some(read.all)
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
            Ok(Processes {
                all,
                now,
                hidden: false,
            })
        })
        .await
    }

    /// Without scopes only the time tells the generations apart: all that runs in one came after
    /// its host.
    async fn by_environment(&self, id: &str, generation: u32) -> Result<Processes> {
        let (instance, task) = (self.paths.instance.as_str().to_owned(), id.to_owned());
        blocking(move || {
            let Named {
                procs: mut all,
                hidden,
            } = of_task(PROC.as_ref(), &instance, &task, own_uid())?;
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
            Ok(Processes { all, now, hidden })
        })
        .await
    }

    async fn stored(&self, task: &AgentTask) -> Stored {
        let id = task.id.clone();
        let read = self
            .db
            .read(move |tx| Ok((chats::read(tx, &id)?, chats::sending(tx, &id)?)))
            .await;
        match read {
            Ok((ReadChat::Found(chat), sending)) => Stored {
                generation: chat.generation,
                record: Some(chat.record),
                sending,
                failed: false,
            },
            read => Stored {
                generation: task.chat.map_or(0, |chat| chat.generation),
                record: None,
                failed: read.is_err(),
                sending: read.is_ok_and(|(_, sending)| sending),
            },
        }
    }

    pub(crate) async fn still_running(&self, task: &AgentTask) -> StillRunning {
        let stored = self.stored(task).await;
        let state = stored.shown().text();
        let (generation, sending) = (stored.generation, stored.sending);
        let readable = stored.record.is_some();
        let record = stored.record.unwrap_or_default();
        let tool = crate::reserve::named_tool(&record.tool);
        let processes = self.processes(&task.id, generation).await;
        let on = record.process == ChatProcess::On;
        let told = !features_of(&record).work || record.work.is_some();
        let known = readable
            && processes.as_ref().is_ok_and(|found| !found.hidden)
            && record.process != ChatProcess::Unknown
            && (!on || told);
        let processes = processes.unwrap_or(Processes {
            all: Vec::new(),
            now: Vec::new(),
            hidden: false,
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
            state,
            turn: record.turn.is_some() || record.awaiting_turn.is_some() || sending,
            items: lines.iter().take(NAMED).copied().map(line).collect(),
            total: u32::try_from(lines.len()).unwrap_or(u32::MAX),
            known,
        }
    }

    /// The first step of every ending: from now on nothing of this conversation opens, sends or
    /// changes until the value is dropped. What still runs, or is not known, refuses it unless
    /// the user has confirmed that it ends: `confirmed` is the `state` of that refusal. A
    /// command-line task is not held.
    pub(crate) async fn hold_chat(
        &self,
        task: &AgentTask,
        stop_running: bool,
        confirmed: Option<&str>,
    ) -> Result<HeldChat> {
        if task.mode != AgentMode::Chat {
            return Ok(HeldChat {
                stop_running,
                asked: true,
                held: None,
            });
        }
        let service = self.chats.service()?;
        let (lets_go, until) = oneshot::channel();
        self.chats
            .ask(&task.id, |reply| ActorMessage::Hold { until, reply })
            .await?;
        let asked = match confirmed {
            Some(state) if stop_running => self.stored(task).await.known_to(state),
            _ => false,
        };
        let held = HeldChat {
            stop_running,
            asked,
            held: Some(Held {
                service,
                id: task.id.clone(),
                _lets_go: lets_go,
            }),
        };
        self.look_again(&held, task).await?;
        Ok(held)
    }

    /// Refuses with what still runs, unless the user was asked about it. Where an ending reads for
    /// a while after it has taken hold, it looks once more right before it ends anything: the tool
    /// can begin a turn by itself.
    pub(crate) async fn look_again(&self, held: &HeldChat, task: &AgentTask) -> Result<()> {
        if held.asked {
            return Ok(());
        }
        let left = self.still_running(task).await;
        if left.none() {
            return Ok(());
        }
        Err(left.refusal(&task.id))
    }

    /// Whether the user has `confirmed` that what still runs ends with the tool. Without that it
    /// is refused with what runs. During a turn nobody is asked: nothing ends before it is over,
    /// and what runs then is looked at then.
    pub(super) async fn may_end(&self, task: &AgentTask, confirmed: Option<&str>) -> Result<bool> {
        let left = self.still_running(task).await;
        if left.turn || left.none() {
            return Ok(false);
        }
        if let Some(state) = confirmed
            && self.stored(task).await.known_to(state)
        {
            return Ok(true);
        }
        Err(left.refusal(&task.id))
    }

    /// Ends every process of a conversation, of all its generations: what its tools started
    /// apart too.
    pub(crate) async fn end_processes(&self, id: &str) -> Result<()> {
        if self.use_scope {
            return self.stop_scopes(id).await;
        }
        let left = self.processes(id, 0).await?.all;
        end_all(left, || async { Ok(self.processes(id, 0).await?.all) }).await
    }
}

/// Ends the processes of `left` and those that `list` finds meanwhile. When it cannot be read,
/// what was found last is still ended.
pub(super) async fn end_all<L: Future<Output = Result<Vec<Proc>>>>(
    mut left: Vec<Proc>,
    list: impl Fn() -> L,
) -> Result<()> {
    for signal in [Signal::SIGTERM, Signal::SIGKILL] {
        for proc in left.iter().filter(|proc| runs(proc.id())) {
            let _ = kill(Pid::from_raw(proc.pid), signal);
        }
        let deadline = Instant::now() + END;
        while !left.is_empty() && Instant::now() < deadline {
            sleep(Duration::from_millis(20)).await;
            match list().await {
                Ok(found) => left = found,
                Err(_) => left.retain(|proc| runs(proc.id())),
            }
        }
    }
    if left.is_empty() {
        return Ok(());
    }
    Err(Fail::Internal(
        "a process of a conversation is still alive after stop".into(),
    ))
}

/// A conversation that waits for whoever ends or reopens it. Dropping it lets go.
pub(crate) struct HeldChat {
    stop_running: bool,
    /// The user has confirmed the end of what runs, or it is a command-line task.
    asked: bool,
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
    /// Stores a change that has the tool opened again. Whether that is still to be done: a turn
    /// that began meanwhile comes first.
    pub(super) async fn configure(&self, request: ConfigureChat) -> Result<bool> {
        let Some(held) = &self.held else {
            return Err(AgentsError::NotChat {}.into());
        };
        held.service
            .chats
            .ask(&held.id, |reply| ActorMessage::Configure {
                request,
                held: true,
                reply,
            })
            .await
    }

    /// Ends the tool and opens the conversation again. It answers, and lets go, once the new
    /// generation is stored. What the user confirmed is ended before that.
    pub(crate) async fn reopen(
        self,
        why: ReopenFor,
        trust: Option<super::wire::TrustAnswer>,
    ) -> Result<()> {
        let stop_running = self.stop_running;
        let Some(held) = self.held else {
            return Err(AgentsError::NotChat {}.into());
        };
        held.service
            .chats
            .ask(&held.id, |reply| ActorMessage::ReopenHeld {
                trust,
                why,
                stop_running,
                reply,
            })
            .await
    }
}
