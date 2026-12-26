//! What becomes of the conversations when the daemon starts, and the table that decides it for
//! the host of one conversation. The actor follows the same table whenever it starts or has lost
//! its connection (`actor/attach.rs`).

use super::{
    apply::{Change, apply, restarted},
    launch::take_back,
    model::*,
    store::{self as chats, ReadChat},
    write::ChatWrite,
};
use crate::{
    model::{AgentMode, AgentTask},
    resources::list_scopes,
    service::{AgentsService, Result, now_ms},
    state::AgentState,
    store,
};
use devbox_core::agent_scope::AgentScope;
use devbox_protocol::{Fail, Internal};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// How long a host that may still be starting has to listen, with and without a sign of it.
const COMING: Duration = Duration::from_secs(10);
const NOT_COMING: Duration = Duration::from_secs(1);

/// What answers on the socket of the stored generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answers {
    /// `readable`: this version can go on with what is stored of the adapter.
    Hello { last_write: u64, readable: bool },
    /// No socket, or nobody listens on it.
    Nobody,
    /// Another protocol, or numbers that do not fit.
    Refused,
    /// Something is there and does not say what.
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    GoOn,
    /// The end is stored: the greeting alone confirms it.
    Confirm,
    /// The database is older than its host.
    EndAsStale,
    AwaitStart,
    SuddenEnd,
    Unknown,
    Again,
    Nothing,
}

pub(super) fn then(process: ChatProcess, sent_write: u64, answers: Answers) -> Then {
    match answers {
        // Also for an ended one: something this database does not know has been sent.
        Answers::Hello { last_write, .. } if last_write > sent_write => Then::EndAsStale,
        Answers::Hello { .. } if process == ChatProcess::Off => Then::Confirm,
        Answers::Hello { readable: true, .. } => Then::GoOn,
        Answers::Hello { .. } | Answers::Refused => Then::Unknown,
        Answers::Nobody => match process {
            ChatProcess::Off => Then::Nothing,
            ChatProcess::Starting => Then::AwaitStart,
            ChatProcess::On | ChatProcess::Unknown => Then::SuddenEnd,
        },
        Answers::Silent => Then::Again,
    }
}

/// The work folder was being made when the daemon ended: no tool was ever started.
pub(super) fn left_half_made(generation: u32, process: ChatProcess) -> bool {
    generation == 0 && process == ChatProcess::Starting
}

/// How long the socket of a starting generation is waited for.
pub(super) fn start_wait(scope: bool, start_file: bool) -> Duration {
    if scope || start_file {
        COMING
    } else {
        NOT_COMING
    }
}

/// What there is of one task's hosts, by generation.
#[derive(Debug, Clone, Default)]
pub(crate) struct Found {
    pub sockets: Vec<u32>,
    pub scopes: Scopes,
}

/// The scopes of one task that run, by generation, as far as they were asked for.
#[derive(Debug, Clone, Default)]
pub(crate) enum Scopes {
    #[default]
    NotAsked,
    /// They could not be listed.
    NotListed,
    Running(Vec<u32>),
}

impl Scopes {
    /// Without a list each counts as there.
    pub fn may_run(&self, generation: u32) -> bool {
        match self {
            Self::Running(all) => all.contains(&generation),
            Self::NotAsked | Self::NotListed => true,
        }
    }
}

/// The part of a task id that names its socket (`Paths::agent_socket`).
fn short(id: &str) -> String {
    id.strip_prefix('a')
        .unwrap_or(id)
        .chars()
        .take(12)
        .collect()
}

impl AgentsService {
    /// The generations that have a socket, by the short name of their task.
    fn sockets(&self) -> HashMap<String, Vec<u32>> {
        let mut found: HashMap<String, Vec<u32>> = HashMap::new();
        let entries = match std::fs::read_dir(&self.paths.agent_sockets) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return found,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "the sockets of hosts are not read");
                return found;
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let parsed = name
                .to_str()
                .and_then(|name| name.strip_suffix(".sock")?.rsplit_once('-'))
                .and_then(|(of, number)| Some((of.to_owned(), number.parse().ok()?)));
            if let Some((of, generation)) = parsed {
                found.entry(of).or_default().push(generation);
            }
        }
        found
    }

    /// The generations of one task that have a socket, read now.
    pub(super) fn sockets_of(&self, id: &str) -> Vec<u32> {
        self.sockets().remove(&short(id)).unwrap_or_default()
    }

    /// The scopes of one task, asked for now.
    pub(super) async fn scopes(&self, id: &str) -> Scopes {
        match self.task_scopes(id).await {
            Ok(scopes) => Scopes::Running(
                scopes
                    .into_iter()
                    .filter(|scope| scope.alive)
                    .filter_map(|scope| scope.generation)
                    .collect(),
            ),
            Err(_) => Scopes::NotListed,
        }
    }

    /// Every scope of this instance's agent tasks, by task.
    async fn all_scopes(&self) -> Option<HashMap<String, Vec<u32>>> {
        let mut found: HashMap<String, Vec<u32>> = HashMap::new();
        if !self.use_scope {
            return Some(found);
        }
        let instance = self.paths.instance.as_str();
        let pattern = AgentScope::pattern(instance, "");
        let listed = list_scopes("systemctl".as_ref(), &pattern, Duration::from_secs(10)).await;
        let Ok(listed) = listed else {
            tracing::warn!("the scopes of agent tasks are not listed");
            return None;
        };
        for unit in listed {
            if unit.scope.instance == instance && unit.alive() {
                found
                    .entry(unit.scope.id)
                    .or_default()
                    .extend(unit.scope.generation);
            }
        }
        Some(found)
    }

    /// Before the daemon serves requests: stops what waits to be sent and gives each
    /// conversation that may have a host its actor, without waiting for it.
    pub async fn restore_chats(self: &Arc<Self>) -> Result<()> {
        // An empty recovery must leave the shared revision for the first real write.
        let available = self.delegation_available;
        let _ = self
            .db
            .write_checked(move |tx| {
                let before = tx.total_changes();
                if !available {
                    crate::delegation::switch_off_all(tx)?;
                }
                crate::delegation::calls::restore(tx)?;
                crate::delegation::seats::restore(tx)?;
                if tx.total_changes() == before {
                    return Ok(Err(()));
                }
                Ok(Ok(()))
            })
            .await
            .internal("settle delegation calls")?;
        self.chats.connect(self);
        // Open reads resume only after their host's replay.
        let tasks = self
            .db
            .read(|tx| store::list(tx, 0))
            .await
            .internal("list conversations")?;
        self.remove_stale_askers().await;
        let mut sockets = self.sockets();
        let scopes = self.all_scopes().await;
        let unknown_scopes = scopes
            .iter()
            .flatten()
            .filter(|(id, _)| !tasks.iter().any(|task| task.id == **id));
        let unknown_scopes = unknown_scopes.count();
        for task in &tasks {
            let found = Found {
                sockets: sockets.remove(&short(&task.id)).unwrap_or_default(),
                scopes: match &scopes {
                    Some(all) => Scopes::Running(all.get(&task.id).cloned().unwrap_or_default()),
                    None => Scopes::NotListed,
                },
            };
            if task.mode != AgentMode::Chat || task.state == AgentState::Closed {
                continue;
            }
            if let Err(error) = self.restore_chat(task, found).await {
                let code = match &error {
                    Fail::Domain(code) => code.to_string(),
                    Fail::Internal(_) => "internal".to_owned(),
                };
                tracing::warn!(agent = %task.id, code, "a conversation was not restored");
            }
        }
        let waiting = self
            .db
            .read(crate::delegation::stop::waiting)
            .await
            .internal("restore child interruptions")?;
        self.chats.send_halts(self, waiting);
        if !sockets.is_empty() || unknown_scopes > 0 {
            tracing::warn!(
                sockets = sockets.len(),
                scopes = unknown_scopes,
                "hosts or scopes of no known task are left alone"
            );
        }
        Ok(())
    }

    async fn restore_chat(self: &Arc<Self>, task: &AgentTask, found: Found) -> Result<()> {
        let id = task.id.clone();
        let read = self
            .db
            .read(move |tx| chats::read(tx, &id))
            .await
            .internal("read conversation")?;
        let chat = match read {
            ReadChat::Absent => return Ok(()),
            // The write itself marks the task.
            ReadChat::Unreadable { generation } => {
                self.chat_write(&task.id, generation, |_, _, _| Ok(()))
                    .await?;
                return Ok(());
            }
            ReadChat::Found(chat) => *chat,
        };
        let mut process = chat.record.process;
        if left_half_made(chat.generation, process) {
            self.never_made(task).await?;
            process = ChatProcess::Off;
        } else {
            let paused = self
                .chat_write(&task.id, chat.generation, restarted)
                .await?;
            if !matches!(paused, ChatWrite::Done(())) {
                return Ok(());
            }
        }
        self.chats.stopped(&task.id);
        if process != ChatProcess::Off || !found.sockets.is_empty() {
            self.chats.restore(self, &task.id, found);
        }
        Ok(())
    }

    /// The folder of a task was half made: what was made is checked and the start has failed.
    async fn never_made(&self, task: &AgentTask) -> Result<()> {
        if let Err(error) = self.reconcile_resources(task).await {
            let code = match &error {
                Fail::Domain(code) => code.to_string(),
                Fail::Internal(_) => "internal".to_owned(),
            };
            tracing::warn!(agent = %task.id, code, "a half made work folder was not checked");
        }
        let failed = Change::Failed {
            at_ms: now_ms(),
            failure: ChatFailure::Start {
                text: String::new(),
            },
        };
        self.chat_write(&task.id, 0, move |tx, chat, task| {
            take_back(tx, chat).internal("take instructions back")?;
            apply(tx, chat, task, vec![failed])
        })
        .await?;
        Ok(())
    }
}
