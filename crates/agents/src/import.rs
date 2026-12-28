//! Taking over a conversation that was made outside Devbox. It becomes a task that is over: the
//! tool's own ID and, where the tool tells it, the history. The tool is only read. Going on with
//! the conversation is a start of its own (`StartTarget::Past`).

use crate::{
    chat::{
        launch::{call_tool, place, unusable},
        model::{ChatProcess, ChatRecord, ChatSummary, StoredItem},
        store::{self as chats, ChatRow},
    },
    create::new_id,
    events::changed,
    model::{AgentMode, AgentTask, AgentsError, TaskLocation},
    past::{TaskRef, holder, last_user, mentioned},
    profile::{ToolProfile, chat_family},
    reserve::tool_name,
    service::{AgentsService, Result, now_ms},
    start_task::same_request,
    state::{AgentState, CloseHow},
    store,
    title::auto_title,
    tracker::Binding,
};
use chrono::{DateTime, Local};
use devbox_harness::{
    adapter::{
        self, Conversation, Family, Importing, PastAsk, PastFound, PastItem, PastRefusal, PastTalk,
        claude::past::{is_uuid, linked},
    },
    model::{ChatItemBody, NoticeCode, NoticeLevel},
};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::patterns::mask_known_tokens;
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use tokio::time::{Duration, Instant};
use ts_rs::TS;

/// Of a history the last items are kept: so many, and so many bytes of them.
const MAX_ITEMS: usize = 1000;
const MAX_HISTORY: usize = 32 * 1024 * 1024;
const MAX_TITLE: usize = 200;
const MAX_ID: usize = 1024;
const MAX_CURSOR: usize = 4 * 1024;
/// How long the look for Claude Code's own record may take.
const LOOK: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetImportCandidates {
    pub profile: String,
    pub folder: String,
    /// The `next` of the page before.
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
}

/// The conversations of a tool in a folder, as far as it can tell them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ImportCandidates {
    /// The newest first, at most 20. With `alone` the user has to say before one is read that no
    /// other program has it open.
    List {
        items: Vec<ImportCandidate>,
        next: Option<String>,
        alone: bool,
    },
    /// The tool has no list: the user gives the whole ID.
    ById,
    No {
        reason: ImportRefusal,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportCandidate {
    /// The tool's own ID.
    pub id: String,
    /// Empty when the tool has none.
    pub title: String,
    pub updated_ms: Option<i64>,
    /// The task that has this conversation already.
    pub task: Option<TaskRef>,
}

/// Why a conversation is not taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ImportRefusal {
    /// The tool cannot open one without writing into it.
    Changes,
    NotFound,
    /// It was held in another folder than the one asked for.
    OtherFolder,
    /// The reader cannot exclude settings for which the folder has no matching approval.
    FolderSettings,
    SignIn,
    Failed,
}

impl From<PastRefusal> for ImportRefusal {
    fn from(refusal: PastRefusal) -> Self {
        match refusal {
            PastRefusal::NotFound => Self::NotFound,
            PastRefusal::OtherFolder => Self::OtherFolder,
            PastRefusal::FolderSettings => Self::FolderSettings,
            PastRefusal::SignIn => Self::SignIn,
            PastRefusal::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportSession {
    /// Chosen by the app, as for `agents.start`.
    pub request_id: String,
    pub profile: String,
    pub folder: String,
    /// The tool's own ID, all of it.
    pub conversation: String,
    pub project_id: Option<String>,
    /// The user has said that no other program has the conversation open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub alone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportedSession {
    pub task: AgentTask,
    /// Devbox had the conversation already: `task` is the one that has it, and nothing was read.
    pub existing: bool,
}

/// Everything but the ID and the answer about other programs, as received.
fn content_hash(p: &ImportSession) -> Result<String> {
    let content = (
        "import",
        &p.profile,
        &p.folder,
        &p.conversation,
        &p.project_id,
    );
    let content = serde_json::to_vec(&content).internal("encode import request")?;
    Ok(format!("{:x}", Sha256::digest(content)))
}

fn plain(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && !text.chars().any(char::is_control)
}

/// Masked before it is cut: what is left of a token that was cut would not be known for one.
fn shown(title: &str) -> String {
    mask_known_tokens(title).chars().take(MAX_TITLE).collect()
}

/// The end of a history that is kept, with a notice in front of it when there was more.
fn history(items: Vec<PastItem>, mut cut: bool, now: i64) -> Vec<StoredItem> {
    let stored = |at_ms, turn, item| StoredItem {
        tail: None,
        own: false,
        by_parent: false,
        at_ms,
        generation: 0,
        turn,
        part: 0,
        item,
    };
    let (mut kept, mut bytes) = (Vec::new(), 0);
    for mut item in items.into_iter().rev() {
        // Nobody can answer it any more.
        if matches!(item.body, ChatItemBody::Request(_)) {
            continue;
        }
        item.body.bound();
        let item = stored(item.at_ms.unwrap_or(now), item.turn, item.body);
        bytes += serde_json::to_vec(&item).map_or(0, |body| body.len());
        if kept.len() == MAX_ITEMS || bytes > MAX_HISTORY {
            cut = true;
            break;
        }
        kept.push(item);
    }
    if cut {
        let notice = ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::ImportCut,
            text: String::new(),
        };
        let at_ms = kept.last().map_or(now, |first: &StoredItem| first.at_ms);
        kept.push(stored(at_ms, None, notice));
    }
    kept.reverse();
    kept
}

/// The task that has the conversation: one that is open, or else the last that closed.
fn known(tx: &Transaction<'_>, tool: &str, id: &str) -> rusqlite::Result<Option<TaskRef>> {
    if let Some(open) = holder(tx, tool, id, None)? {
        return Ok(Some(open));
    }
    Ok(last_user(tx, tool, id)?.map(|task| TaskRef {
        id: task.id,
        title: task.title,
        closed: true,
    }))
}

fn known_task(tx: &Transaction<'_>, tool: &str, id: &str) -> rusqlite::Result<Option<AgentTask>> {
    match known(tx, tool, id)? {
        Some(task) => store::get(tx, &task.id),
        None => Ok(None),
    }
}

fn candidates(
    tx: &Transaction<'_>,
    tool: &str,
    talks: Vec<PastTalk>,
) -> rusqlite::Result<Vec<ImportCandidate>> {
    let candidate = |talk: PastTalk| {
        let task = if mentioned(tx, tool, &talk.id)? {
            known(tx, tool, &talk.id)?
        } else {
            None
        };
        Ok(ImportCandidate {
            task,
            title: shown(&talk.title),
            id: talk.id,
            updated_ms: talk.updated_ms,
        })
    };
    talks.into_iter().map(candidate).collect()
}

/// A conversation that was read, and what is stored of it.
struct Taken {
    task: AgentTask,
    chat: ChatRow,
    items: Vec<StoredItem>,
}

impl Taken {
    fn put(&self, tx: &Transaction<'_>) -> rusqlite::Result<()> {
        let id = &self.task.id;
        store::put(tx, &self.task)?;
        store::put_binding(tx, id, &Binding::new(self.task.created_ms))?;
        // The row comes before its items, so it names the change that the last of them will have.
        chats::insert(tx, &self.chat)?;
        let mut chat = ChatRow {
            change: 0,
            ..self.chat.clone()
        };
        for (at, item) in self.items.iter().enumerate() {
            chats::put_item(tx, &mut chat, &format!("past:{}", at + 1), false, item)?;
        }
        Ok(())
    }
}

fn refused(reason: ImportRefusal) -> Fail<AgentsError> {
    tracing::info!(?reason, "a conversation is not imported");
    AgentsError::ImportRefused { reason }.into()
}

impl AgentsService {
    fn import_tool(&self, id: &str) -> Result<(ToolProfile, Family)> {
        let profile = crate::profile::resolve(&self.profiles, id)
            .ok_or_else(|| AgentsError::ProfileNotFound { id: id.into() })?;
        let family = chat_family(&profile).ok_or_else(|| AgentsError::ChatUnsupported {
            tool: profile.label.clone(),
        })?;
        Ok((profile, family))
    }

    /// `agents.import_candidates`. The tool gives titles and times, never what was said.
    pub async fn import_candidates(
        self: &Arc<Self>,
        p: GetImportCandidates,
    ) -> Result<ImportCandidates> {
        let is_cursor = |cursor: &String| plain(cursor, MAX_CURSOR);
        if !p.cursor.iter().all(is_cursor) {
            return Err(AgentsError::InvalidInput.into());
        }
        let (profile, family) = self.import_tool(&p.profile)?;
        if unusable(family, &profile.command).is_some() {
            return Ok(ImportCandidates::No {
                reason: ImportRefusal::Failed,
            });
        }
        let alone = match adapter::tool(family).importing() {
            Importing::List { alone } => alone,
            Importing::ById => return Ok(ImportCandidates::ById),
            Importing::Changes => {
                let reason = ImportRefusal::Changes;
                return Ok(ImportCandidates::No { reason });
            }
        };
        let ask = PastAsk::List {
            folder: self.checked_folder(&p.folder).await?,
            cursor: p.cursor,
        };
        let (talks, next) = match self.read_past(&profile, family, ask).await? {
            Ok(PastFound::List { talks, next }) => (talks, next),
            Ok(PastFound::One { .. }) => {
                let reason = ImportRefusal::Failed;
                return Ok(ImportCandidates::No { reason });
            }
            Err(reason) => {
                tracing::info!(?reason, "conversations are not listed");
                return Ok(ImportCandidates::No { reason });
            }
        };
        let tool = tool_name(family, &profile.id);
        let items = self.db.read(move |tx| candidates(tx, &tool, talks));
        Ok(ImportCandidates::List {
            items: items
                .await
                .internal("read the tasks of past conversations")?,
            // One that would be refused is not given.
            next: next.filter(is_cursor),
            alone,
        })
    }

    /// `agents.import_session`. The list is not trusted: tool, ID and folder are looked at again.
    pub async fn import_session(self: &Arc<Self>, p: ImportSession) -> Result<ImportedSession> {
        crate::limits::identity(&p.request_id)?;
        let hash = content_hash(&p)?;
        let new = |task| ImportedSession {
            task,
            existing: false,
        };
        if let Some(task) = self.requested(&p.request_id, &hash).await? {
            return Ok(new(task));
        }
        if !plain(&p.conversation, MAX_ID) {
            return Err(AgentsError::InvalidInput.into());
        }
        let (profile, family) = self.import_tool(&p.profile)?;
        if unusable(family, &profile.command).is_some() {
            return Err(refused(ImportRefusal::Failed));
        }
        let importing = adapter::tool(family).importing();
        match importing {
            Importing::Changes => return Err(refused(ImportRefusal::Changes)),
            Importing::ById if !is_uuid(&p.conversation) => {
                return Err(AgentsError::InvalidInput.into());
            }
            Importing::ById | Importing::List { .. } => {}
        }
        let tool = tool_name(family, &profile.id);
        let guard = self.lock_import(&tool, &p.conversation).await;
        let service = self.clone();
        // The reader and commit outlive a cancelled waiter. Keep the lock with them.
        self.background
            .spawn(async move {
                let _guard = guard;
                service
                    .take_conversation(p, profile, family, tool, hash)
                    .await
            })
            .await
            .map_err(|_| Fail::Internal("read a conversation".into()))?
    }

    async fn take_conversation(
        self: &Arc<Self>,
        p: ImportSession,
        profile: ToolProfile,
        family: Family,
        tool: String,
        hash: String,
    ) -> Result<ImportedSession> {
        // The first window may have finished the same request while this one waited.
        if let Some(task) = self.requested(&p.request_id, &hash).await? {
            return Ok(ImportedSession {
                task,
                existing: false,
            });
        }
        let importing = adapter::tool(family).importing();
        let folder = self.checked_folder(&p.folder).await?;
        // Before anything is asked: a conversation that Devbox has open is not read behind its back.
        let (of, id) = (tool.clone(), p.conversation.clone());
        let known = self.db.read(move |tx| known_task(tx, &of, &id)).await;
        if let Some(task) = known.internal("read the task of a conversation")? {
            return Ok(ImportedSession {
                task,
                existing: true,
            });
        }
        if importing == (Importing::List { alone: true }) && !p.alone {
            return Err(AgentsError::ConfirmAlone {}.into());
        }
        if let Some(id) = &p.project_id {
            self.linked_project(id).await?;
        }
        let found = if importing == Importing::ById {
            let linked = self.link_claude(&profile, &p.conversation, &folder).await;
            linked.map_err(Into::into)
        } else {
            let ask = PastAsk::One {
                id: p.conversation.clone(),
                folder: folder.clone(),
            };
            self.read_past(&profile, family, ask).await?
        };
        let (talk, items, cut) = match found {
            Ok(PastFound::One { talk, items, cut }) => (talk, items, cut),
            Ok(PastFound::List { .. }) => return Err(refused(ImportRefusal::Failed)),
            Err(reason) => return Err(refused(reason)),
        };
        let taken = taken(&profile, &tool, &folder, p.project_id, talk, (items, cut))?;
        self.store_import(taken, p.request_id, hash).await
    }

    /// Claude Code opens a conversation in any folder, so where it was held is looked up here. Its
    /// history is not read.
    async fn link_claude(
        &self,
        profile: &ToolProfile,
        id: &str,
        folder: &Path,
    ) -> std::result::Result<PastFound, PastRefusal> {
        let talk = PastTalk {
            id: id.to_owned(),
            title: String::new(),
            folder: folder.to_owned(),
            updated_ms: None,
        };
        let (home, command) = (self.paths.home.clone(), profile.command.clone());
        let (id, folder) = (talk.id.clone(), talk.folder.clone());
        let look = move || linked(&id, &place(&folder, &home, &command));
        let looked = call_tool(Instant::now() + LOOK, look).await;
        looked.unwrap_or(Err(PastRefusal::Failed))?;
        Ok(PastFound::One {
            talk,
            items: Vec::new(),
            cut: false,
        })
    }

    async fn store_import(
        &self,
        taken: Taken,
        request_id: String,
        hash: String,
    ) -> Result<ImportedSession> {
        let hub = self.hub.clone();
        let written = self.db.write_checked_with_commit(
            move |tx| {
                // Another window may have been faster, with the same request or without it.
                match same_request(store::requested(tx, &request_id)?, &hash) {
                    Ok(None) => {}
                    Ok(Some(task)) => return Ok(Ok((task, Stored::Requested))),
                    Err(error) => return Ok(Err(error)),
                }
                let record = &taken.chat.record;
                let id = record.conversation.as_ref().map(|of| of.id.as_str());
                if let Some(task) = known_task(tx, &record.tool, id.unwrap_or_default())? {
                    return Ok(Ok((task, Stored::Existing)));
                }
                if let Some(id) = &taken.task.project_id {
                    let there: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM projects_projects WHERE id=?1)",
                        [id],
                        |row| row.get(0),
                    )?;
                    if !there {
                        return Ok(Err(AgentsError::ProjectNotFound { id: id.clone() }));
                    }
                }
                taken.put(tx)?;
                store::set_request(tx, &taken.task.id, &request_id, &hash)?;
                Ok(Ok((taken.task, Stored::New)))
            },
            move |(task, stored), rev| {
                if *stored == Stored::New {
                    changed(&hub, task, rev, false);
                }
            },
        );
        let written = written.await.internal("store an imported conversation")?;
        let ((task, stored), _) = written.map_err(Fail::Domain)?;
        if stored == Stored::New {
            tracing::info!(agent = %task.id, "a conversation is imported");
        }
        Ok(ImportedSession {
            task,
            existing: stored == Stored::Existing,
        })
    }
}

/// Which task the write found.
#[derive(Clone, Copy, PartialEq)]
enum Stored {
    New,
    /// The one that the same request had made.
    Requested,
    Existing,
}

fn taken(
    profile: &ToolProfile,
    tool: &str,
    folder: &Path,
    project_id: Option<String>,
    talk: PastTalk,
    (items, cut): (Vec<PastItem>, bool),
) -> Result<Taken> {
    let now = now_ms();
    let mut title = shown(&talk.title);
    if title.trim().is_empty() {
        let at = talk.updated_ms.and_then(DateTime::from_timestamp_millis);
        let at = at.map_or_else(Local::now, |at| at.with_timezone(&Local));
        title = auto_title("", &profile.label, at.naive_local());
    }
    let items = history(items, cut, now);
    let workdir = folder.to_str().map(str::to_owned);
    let workdir = workdir.ok_or_else(|| Fail::Internal("an imported task has no folder".into()))?;
    let task = AgentTask {
        delegated_by: None,
        id: new_id(),
        project_id,
        title,
        profile: profile.id.clone(),
        base_branch: None,
        branch: None,
        worktree_path: None,
        workdir,
        session_id: None,
        terminal_id: None,
        tool_exited: false,
        state: AgentState::Closed,
        reason: None,
        attention: None,
        port: 0,
        prompt: String::new(),
        follow_ups: vec![],
        tokens: None,
        pr_url: None,
        closed_how: Some(CloseHow::Imported),
        created_ms: now,
        updated_ms: now,
        closed_ms: Some(now),
        closed_commits: None,
        closed_head_oid: None,
        closed_merge_oid: None,
        cleanup_error: None,
        tokens_truncated: false,
        activity_seq: 0,
        starting_since_ms: None,
        first_instruction: None,
        mode: AgentMode::Chat,
        chat: Some(ChatSummary {
            generation: 0,
            process: ChatProcess::Off,
            waiting: 0,
            unknown: false,
        }),
        continues: None,
        was_chat: false,
        imported: true,
        location: TaskLocation::Directory,
    };
    let chat = ChatRow {
        id: task.id.clone(),
        generation: 0,
        applied_seq: 0,
        change: items.len() as u64,
        record: ChatRecord {
            tool: tool.to_owned(),
            process: ChatProcess::Off,
            conversation: Some(Conversation {
                id: talk.id,
                used: true,
            }),
            ..Default::default()
        },
        adapter: None,
    };
    Ok(Taken { task, chat, items })
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
