//! What still runs in a conversation, and holding it while its task ends or its tool is replaced.

use super::{
    actor::{ActorMessage, runs},
    conversation::features_of,
    model::{ChatProcess, ChatRecord},
    procs::{self, Named, Own, Proc, host_generation, line, of_scopes, of_task},
    reopen::{ReopenFor, timed_out_without_turn},
    store::{self as chats, ReadChat},
    wire::ConfigureChat,
};
use crate::{
    model::{AgentMode, AgentTask, AgentsError},
    resources::control_group,
    service::{AgentsService, Result, now_ms},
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
use sha2::{Digest, Sha256};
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

/// What is stored of a conversation, as far as it can be read.
struct Stored {
    generation: u32,
    record: Option<ChatRecord>,
    /// An instruction is being sent.
    sending: bool,
    requests: Vec<(u64, String)>,
    /// The database did not answer, so nothing is known. `record` alone can also be missing
    /// because this version cannot read it.
    failed: bool,
}

fn live_compaction(record: &ChatRecord) -> Option<i64> {
    record
        .compacting
        .filter(|&since| !timed_out_without_turn(since, record.turn.is_some(), now_ms()))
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

// Keep identities separate so the end of one job never invalidates consent
// for another. No commands or request bodies leave the daemon in this value.
#[derive(serde::Serialize, serde::Deserialize)]
struct Consent {
    scope: String,
    sending: bool,
    user_turn: Option<String>,
    work: std::collections::BTreeSet<String>,
}

fn digest(value: impl serde::Serialize) -> String {
    let bytes = serde_json::to_vec(&value).expect("work identity");
    format!("{:x}", Sha256::digest(bytes))
}

impl Consent {
    fn include_jobs(&mut self, work: &[&Proc]) {
        // Only a parent that is itself work can cover its workers. Siblings
        // started independently by the tool each need their own confirmation.
        let starts: std::collections::HashMap<_, _> = work.iter().map(|proc| proc.id()).collect();
        for proc in work {
            // A multiplexer can launch a new session under an already confirmed job.
            if proc.pid == proc.session
                || starts
                    .get(&proc.ppid)
                    .is_none_or(|start| *start > proc.started)
            {
                self.work.insert(digest(("process", proc.id())));
            }
        }
    }
}

impl StillRunning {
    fn known_to(&self, confirmed: Option<&str>) -> bool {
        let Some(shown) = confirmed.and_then(|text| serde_json::from_str::<Consent>(text).ok())
        else {
            return false;
        };
        let Ok(now) = serde_json::from_str::<Consent>(&self.state) else {
            return false;
        };
        now.scope == shown.scope
            && now.work.is_subset(&shown.work)
            && (!now.sending || shown.sending)
            && (now.user_turn.is_none()
                || now.user_turn == shown.user_turn
                || (shown.sending && shown.user_turn.is_none()))
    }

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
            .read(move |tx| {
                let requests = chats::open_requests(tx, &id)?
                    .into_iter()
                    .map(|row| (row.position, row.key))
                    .collect();
                Ok((chats::read(tx, &id)?, chats::sending(tx, &id)?, requests))
            })
            .await;
        match read {
            Ok((ReadChat::Found(chat), sending, requests)) => Stored {
                requests,
                generation: chat.generation,
                record: Some(chat.record),
                sending,
                failed: false,
            },
            read => Stored {
                generation: task.chat.map_or(0, |chat| chat.generation),
                record: None,
                failed: read.is_err(),
                sending: read.is_ok_and(|(_, sending, _)| sending),
                requests: Vec::new(),
            },
        }
    }

    /// Only facts that can change consent while the host is reporting output.
    /// Do not restart a process scan for text, usage or other timeline changes.
    pub(super) async fn consent_facts(&self, task: &AgentTask) -> Result<Vec<u8>> {
        let stored = self.stored(task).await;
        if stored.failed {
            return Err(Fail::Internal("read work for confirmation".into()));
        }
        let facts = stored.record.as_ref().map(|r| {
            (
                r.process,
                r.sends,
                &r.turn,
                &r.awaiting_turn,
                live_compaction(r),
                &r.work,
                r.tool_process,
                &r.baseline,
                features_of(r).work,
            )
        });
        serde_json::to_vec(&(stored.generation, stored.sending, stored.requests, facts))
            .internal("compare work for confirmation")
    }

    pub(crate) async fn still_running(&self, task: &AgentTask) -> StillRunning {
        let stored = self.stored(task).await;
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
        let work = procs::work(&processes.all, &own);
        let jobs = record.work.iter().flatten().filter(|_| on);
        let compacting = live_compaction(&record);
        let state = if stored.failed {
            String::new()
        } else {
            let mut consent = Consent {
                scope: digest((&task.id, generation, record.sends, known)),
                sending: sending || record.awaiting_turn.is_some(),
                user_turn: None,
                work: Default::default(),
            };
            if let Some(turn) = &record.turn {
                let id = digest(("turn", turn.by, &turn.id, turn.started_ms));
                if turn.by == TurnBy::User && !turn.quiet {
                    consent.user_turn = Some(id);
                } else {
                    consent.work.insert(id);
                }
            }
            if let Some(since) = compacting {
                consent.work.insert(digest(("compact", since)));
            }
            for request in &stored.requests {
                consent.work.insert(digest(("request", request)));
            }
            for job in jobs.clone() {
                consent.work.insert(digest(("job", job)));
            }
            consent.include_jobs(&work);
            serde_json::to_string(&consent).expect("work identities")
        };
        let mut lines: Vec<&str> = work.into_iter().map(|proc| proc.command.as_str()).collect();
        // Work that is a process as well is among them already.
        let alone = lines.is_empty();
        lines.extend(
            jobs.filter(|work| alone || !work.process)
                .map(|work| work.command.as_str()),
        );
        StillRunning {
            state,
            turn: record.turn.is_some()
                || compacting.is_some()
                || record.awaiting_turn.is_some()
                || sending
                || !stored.requests.is_empty(),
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
                confirmed: None,
                held: None,
            });
        }
        let service = self.chats.service()?;
        let (lets_go, until) = oneshot::channel();
        let confirmed = confirmed.filter(|_| stop_running).map(str::to_owned);
        self.chats
            .ask(&task.id, |reply| ActorMessage::Hold {
                until,
                confirmed: confirmed.clone(),
                reply,
            })
            .await?;
        let held = HeldChat {
            stop_running,
            confirmed,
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
        if held.held.is_none() {
            return Ok(());
        }
        self.check_work(task, held.confirmed.as_deref()).await
    }

    pub(super) async fn check_work(&self, task: &AgentTask, confirmed: Option<&str>) -> Result<()> {
        let left = self.still_running(task).await;
        if left.none() || left.known_to(confirmed) {
            return Ok(());
        }
        Err(left.refusal(&task.id))
    }

    /// Whether the user has `confirmed` that what still runs ends with the tool. Without that it
    /// is refused with what runs. During a turn nobody is asked: nothing ends before it is over,
    /// and what runs then is looked at then.
    pub(crate) async fn may_end(&self, task: &AgentTask, confirmed: Option<&str>) -> Result<bool> {
        let left = self.still_running(task).await;
        if left.turn || left.none() {
            return Ok(false);
        }
        if left.known_to(confirmed) {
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
    confirmed: Option<String>,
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

    pub(crate) async fn save_delegation(
        self,
        save: crate::delegation::settings::Save,
    ) -> Result<()> {
        let Some(held) = self.held else {
            return Err(AgentsError::NotChat {}.into());
        };
        held.service
            .chats
            .ask(&held.id, |reply| ActorMessage::SaveDelegation {
                save: Box::new(save),
                stop_running: self.stop_running,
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
