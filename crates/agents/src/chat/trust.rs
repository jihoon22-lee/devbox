//! Whether a tool may be opened with the settings files of its folder. They can run commands and
//! widen its rights, and nothing else asks. No question is remembered: an answer names the files
//! it was given for by their digest, and counts only while the same ones are found.

use super::{
    apply::{alert, apply},
    launch::{LaunchError, call_tool, place},
    model::*,
    queue::stop,
    settings,
    store::{self as chats, ChatRow, FolderAnswer},
    wire::{TrustAnswer, TrustChoice},
    write::ChatWrite,
};
use crate::{
    model::{AgentTask, AgentsError, TaskLocation},
    reserve::{is_registered, tool_name},
    service::{AgentsService, Result},
};
use devbox_harness::{
    adapter::{self, Family, FolderSettings, Open, OpenFailure, Tool, TrustFiles},
    model::{SettingKey, text::visible},
};
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

const QUESTION: &str = "폴더의 도구 설정을 확인해야 이어 갑니다";
/// The same of a tool the user registered: nobody knows what it reads in a folder.
const WHETHER: &str = "이 폴더에서 이 도구를 쓸지 확인해야 이어 갑니다";
/// How many files a question names.
const NAMED: usize = 50;

#[derive(Debug)]
pub(crate) enum Trust {
    Ready {
        settings: FolderSettings,
        shown: Vec<PathBuf>,
        once: Option<TrustAnswer>,
    },
    Ask(AskTrust),
    /// Opened like this, the tool would not keep the chosen permission.
    NotKept,
}

/// The question, as the user reads it.
#[derive(Debug)]
pub(crate) struct AskTrust {
    pub folder: String,
    pub files: Vec<String>,
    pub more: u32,
    pub digest: String,
    pub without: bool,
    pub note: Option<String>,
    /// The normalized words hashed by answered_for, only for the app confirmation.
    pub acp: Option<Box<[String]>>,
}

impl Trust {
    /// How the tool may be opened, or what a request that would open it is refused with.
    pub(crate) fn used(self) -> std::result::Result<(UsedTrust, Option<TrustAnswer>), AgentsError> {
        match self {
            Trust::Ready {
                settings,
                shown,
                once,
            } => Ok((UsedTrust { settings, shown }, once)),
            Trust::Ask(ask) => Err(AgentsError::FolderTrust {
                folder: ask.folder,
                files: ask.files,
                more: ask.more,
                digest: ask.digest,
                without: ask.without,
                note: ask.note,
                acp: ask.acp,
            }),
            Trust::NotKept => Err(AgentsError::SettingUnknown {
                key: SettingKey::Permission,
            }),
        }
    }
}

/// The only thing that says that a folder is still the same one. The number of a removed folder is
/// given to the next one, and the number of its device may change with a restart.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FolderId {
    pub inode: u64,
    pub created: Option<SystemTime>,
}

impl FolderId {
    pub(super) fn of(folder: &Path) -> io::Result<Self> {
        let meta = fs::metadata(folder)?;
        Ok(Self {
            inode: meta.ino(),
            created: meta.created().ok(),
        })
    }
}

impl fmt::Display for FolderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.inode)?;
        let created = self
            .created
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        match created {
            Some(at) => write!(f, "-{}.{:09}", at.as_secs(), at.subsec_nanos()),
            None => Ok(()),
        }
    }
}

/// `work` is where the tool is opened and `owner` the folder the answer is stored for; `command`
/// is the profile's, and `permission` the one the tool would be opened with.
pub(crate) struct ToOpen<'a> {
    pub family: Family,
    /// The id of the profile, and what it starts in place of `command`.
    pub profile: &'a str,
    pub acp: Option<&'a [String]>,
    pub work: &'a Path,
    pub owner: &'a Path,
    pub command: &'a str,
    pub permission: Option<&'a str>,
}

impl ToOpen<'_> {
    /// Which tool an answer is stored for. One the user registered is the program its profile
    /// starts: written anew it is another tool, which nobody has answered for. A digest, because
    /// the texts are the user's.
    fn answered_for(&self) -> Result<String> {
        let name = tool_name(self.family, self.profile);
        let Some(acp) = self.acp else {
            return Ok(name);
        };
        let texts = serde_json::to_vec(acp).internal("encode a tool's command")?;
        Ok(format!("{name}:{:x}", Sha256::digest(texts)))
    }
}

pub(super) struct ReadSettings {
    pub variables: Vec<(&'static str, String)>,
    pub recheck: bool,
}

/// What is in the folders right now.
struct Found {
    /// The real path of the folder the answer is stored for, and which folder it is.
    owner: String,
    id: String,
    files: TrustFiles,
    /// The same files as they are compared, stored and shown.
    names: BTreeSet<String>,
    links: std::collections::BTreeMap<PathBuf, Vec<u8>>,
}

/// The folder that could not be read, and why.
struct Unread {
    folder: PathBuf,
    kind: io::ErrorKind,
}

impl Found {
    fn look(
        tool: &dyn Tool,
        work: &Path,
        owner: &Path,
        home: &Path,
        command: &str,
    ) -> std::result::Result<Self, Unread> {
        let of = |folder: &Path| {
            let folder = folder.to_owned();
            move |error: io::Error| Unread {
                folder,
                kind: error.kind(),
            }
        };
        // What is not UTF-8 could be neither stored nor passed on.
        let odd = || io::Error::from(io::ErrorKind::InvalidData);
        let real = fs::canonicalize(work).map_err(of(work))?;
        let kept = fs::canonicalize(owner).map_err(of(owner))?;
        let id = FolderId::of(&kept).map_err(of(owner))?.to_string();
        let path = kept.to_str().ok_or_else(odd).map_err(of(owner))?.to_owned();
        let looked = tool.trust_files(&place(&real, home, command));
        let files = looked.map_err(of(work))?;
        // The name of a dangling link stays the same when its target changes.
        let mut links = std::collections::BTreeMap::new();
        if files.ask_each_time {
            for path in files.files.iter().flat_map(|p| p.ancestors()) {
                if let Ok(target) = fs::read_link(path) {
                    links.insert(
                        path.to_owned(),
                        target.as_os_str().as_encoded_bytes().to_vec(),
                    );
                }
            }
        }
        let named = files.files.iter().map(|file| name(file, &real, &kept));
        let names = named.collect::<Option<_>>().ok_or_else(odd);
        Ok(Self {
            owner: path,
            links,
            id,
            names: names.map_err(of(work))?,
            files,
        })
    }

    fn digest(&self, tool: &str) -> Result<String> {
        let folder = (tool, &self.owner, &self.id, &self.names);
        // Unresolved words have their own identity, independent of the prospective work folder.
        let shown = if !self.links.is_empty() {
            serde_json::to_vec(&(folder, &self.files.unresolved, &self.links))
        } else if self.files.unresolved.is_empty() {
            serde_json::to_vec(&folder)
        } else {
            serde_json::to_vec(&(folder, &self.files.unresolved))
        }
        .internal("encode settings files")?;
        Ok(format!("{:x}", Sha256::digest(shown)))
    }

    /// What a stored answer says about these files. `None`: the user has to be asked.
    fn stored(&self, answer: FolderAnswer) -> Option<TrustChoice> {
        let fits = match answer.answer {
            TrustChoice::Use => self.names.iter().all(|name| answer.files.contains(name)),
            // What came since is not read either.
            TrustChoice::Without => self.files.without,
        };
        (fits && answer.inode == self.id).then_some(answer.answer)
    }

    fn question(self, digest: String) -> AskTrust {
        let count = self.files.unresolved.len() + self.names.len();
        let listed = self.files.unresolved.iter().chain(&self.names);
        AskTrust {
            folder: visible(&self.owner),
            more: u32::try_from(count.saturating_sub(NAMED)).unwrap_or(u32::MAX),
            files: listed.take(NAMED).map(|n| visible(n)).collect(),
            digest,
            without: self.files.without,
            note: self.files.note,
            acp: None,
        }
    }
}

#[path = "terminal_files.rs"]
mod terminal_files;
pub(super) use terminal_files::terminal_files;

/// `file` as seen from the folder it is in, so that a work folder's file has the name of the
/// project's. A folder within the owner keeps its own name in front: what one task was allowed
/// does not count for the next one.
fn name(file: &Path, work: &Path, owner: &Path) -> Option<String> {
    let from = if work.starts_with(owner) { owner } else { work };
    let inside = file.strip_prefix(from).or(file.strip_prefix(owner));
    file.to_str()?;
    inside.unwrap_or(file).to_str().map(str::to_owned)
}

/// The daemon would open the tool by itself for an instruction and nobody has answered for its
/// folder: the queue stops, also with nothing in it, until the user goes on. Told once. A stop with
/// an earlier reason stays as it is and is not told of: what waits there did not go on anyway.
/// The tool is off, so nothing in the same write changes the task's state and takes the alert away.
pub(super) fn stop_for_trust(chat: &mut ChatRow, task: &mut AgentTask, at_ms: i64) {
    let before = chat.record.paused;
    stop(&mut chat.record, PauseReason::Trust);
    if chat.record.paused != before {
        tell_question(chat, task, at_ms);
    }
}

/// The same for a changed setting, which goes on also while the queue is stopped: it has a mark of
/// its own instead (`PendingRow.asks_trust`), is told of whatever stopped the queue, and leaves
/// that reason alone. The mark keeps it from being tried again. Where the tool was to be opened
/// again for the files themselves, the queue stops as above.
pub(super) fn hold_for_trust(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    at_ms: i64,
) -> Result<()> {
    settings::ask_trust(&mut chat.record);
    if std::mem::take(&mut chat.record.folder_changed) {
        stop(&mut chat.record, PauseReason::Trust);
    }
    // The end of the turn is told first: the notice left is the one that needs the user.
    apply(tx, chat, task, Vec::new())?;
    tell_question(chat, task, at_ms);
    Ok(())
}

pub(super) fn tell_question(chat: &ChatRow, task: &mut AgentTask, at_ms: i64) {
    let words = if is_registered(&chat.record.tool) {
        WHETHER
    } else {
        QUESTION
    };
    alert(task, "idle", words, at_ms);
}

/// The user has answered, or nothing waits for the answer any more. Another alert stays.
pub(super) fn end_question(task: &mut AgentTask) {
    let asks = |message: &str| message == QUESTION || message == WHETHER;
    task.attention.take_if(|told| asks(&told.message));
}

impl AgentsService {
    /// Whether the tool can be opened as `open` says. An `answer` counts when its digest is that
    /// of what is found now, and is stored only when the tool can be opened with it. `ask_again`
    /// passes over the stored one, and takes it back where the tool is only used or not.
    pub(crate) async fn folder_trust(
        &self,
        open: ToOpen<'_>,
        answer: Option<TrustAnswer>,
        ask_again: bool,
    ) -> Result<Trust> {
        let found = self
            .settings_files(adapter::tool(open.family), &open)
            .await?;
        self.decide_trust(open, found, answer, ask_again).await
    }

    async fn decide_trust(
        &self,
        open: ToOpen<'_>,
        found: Found,
        answer: Option<TrustAnswer>,
        ask_again: bool,
    ) -> Result<Trust> {
        let tool = adapter::tool(open.family);
        let name = open.answered_for()?;
        let mut given = None;
        let mut once = None;
        let settings = if found.names.is_empty()
            && !found.files.asks
            && found.files.unresolved.is_empty()
        {
            FolderSettings::NotAsked
        } else {
            let digest = found.digest(&name)?;
            let choice = match answer {
                Some(answer) if answer.digest != digest => None,
                Some(answer) => {
                    if answer.answer == TrustChoice::Without && !found.files.without {
                        return Err(AgentsError::InvalidInput.into());
                    }
                    let choice = answer.answer;
                    if found.files.ask_each_time {
                        once = Some(answer);
                    } else {
                        given = Some(choice);
                    }
                    Some(choice)
                }
                None if found.files.ask_each_time => None,
                None if ask_again => {
                    // A still-open conversation may have used an earlier command of this profile.
                    if open.family == Family::Registered {
                        let profile = tool_name(open.family, open.profile);
                        let owner = found.owner.clone();
                        self.db
                            .write(move |tx| chats::drop_registered_answers(tx, &profile, &owner))
                            .await
                            .internal("take a folder's answer back")?;
                    }
                    None
                }
                None => self
                    .stored_answer(&name, &found)
                    .await?
                    .and_then(|answer| found.stored(answer)),
            };
            match choice {
                Some(TrustChoice::Use) => FolderSettings::Use,
                Some(TrustChoice::Without) => FolderSettings::Without,
                None => {
                    let mut question = found.question(digest);
                    question.acp = open.acp.map(Box::from);
                    if let Some([program, ..]) = open.acp
                        && Path::new(program)
                            .file_name()
                            .is_some_and(|name| name == "npx")
                    {
                        question.note.get_or_insert_default().push_str(
                            " npx로 시작합니다. 작업 폴더에 같은 이름의 프로그램이 있으면 그것이 실행됩니다.",
                        );
                    }
                    return Ok(Trust::Ask(question));
                }
            }
        };
        let shown = found.files.files;
        // The folder's settings or the command can override a permission. Looked at here alone:
        // of its many callers one would forget it.
        if let Some(chosen) = open.permission {
            let offered = tool.permissions(settings, &shown, open.command);
            if open.family == Family::OpenCode
                && found.files.note.as_deref() == Some(adapter::opencode::MOVED)
                || !offered.iter().any(|choice| choice.value == chosen)
            {
                return Ok(Trust::NotKept);
            }
        }
        if let Some(given) = given {
            let answer = FolderAnswer {
                inode: found.id,
                answer: given,
                files: found.names,
            };
            self.db
                .write(move |tx| chats::put_folder_answer(tx, &name, &found.owner, answer))
                .await
                .internal("store a folder's answer")?;
        }
        Ok(Trust::Ready {
            settings,
            shown,
            once,
        })
    }

    async fn stored_answer(&self, name: &str, found: &Found) -> Result<Option<FolderAnswer>> {
        let (name, owner) = (name.to_owned(), found.owner.clone());
        self.db
            .read(move |tx| chats::folder_answer(tx, &name, &owner))
            .await
            .internal("read a folder's answer")
    }

    /// Use the same coverage check as a chat start. A removed file needs no new approval.
    /// A reader never asks for or saves a new answer.
    async fn approved_read(
        &self,
        open: &ToOpen<'_>,
        found: &Found,
    ) -> Result<Option<FolderSettings>> {
        if found.files.ask_each_time || !found.files.unresolved.is_empty() {
            return Ok(None);
        }
        if found.names.is_empty() && !found.files.asks {
            return Ok(Some(FolderSettings::NotAsked));
        }
        let name = open.answered_for()?;
        let answer = self.stored_answer(&name, found).await?;
        let approved = answer.and_then(|answer| found.stored(answer)) == Some(TrustChoice::Use);
        Ok(approved.then_some(FolderSettings::Use))
    }

    /// A running reader that started without suppression cannot acquire it later.
    pub(super) async fn recheck_read(&self, open: &ToOpen<'_>) -> Result<bool> {
        let found = self
            .settings_files(adapter::tool(open.family), open)
            .await?;
        Ok(self.approved_read(open, &found).await?.is_some())
    }

    /// Prefer suppression. Otherwise check the stored answer again before naming the folder.
    pub(super) async fn read_settings(&self, open: &ToOpen<'_>) -> Result<Option<ReadSettings>> {
        let tool = adapter::tool(open.family);
        let found = self.settings_files(tool, open).await?;
        let recheck = !found.files.without;
        let trust = if recheck {
            let Some(settings) = self.approved_read(open, &found).await? else {
                return Ok(None);
            };
            settings
        } else {
            FolderSettings::Without
        };
        let shown = found.files.files;
        let (work, home) = (open.work.to_owned(), self.paths.home.clone());
        let command = open.command.to_owned();
        let make = move || {
            let open = Open {
                folder: work.clone(),
                shown,
                trust,
                ..Open::default()
            };
            tool.environment(&place(&work, &home, &command), &open)
        };
        let kind = match call_tool(Instant::now() + self.opening_limit(), make).await {
            Ok(Ok(variables)) => return Ok(Some(ReadSettings { variables, recheck })),
            Ok(Err(error)) => format!("{:?}", error.kind()),
            Err(error) => format!("{error:?}"),
        };
        tracing::warn!(kind, "no variables for a tool that is only read");
        Ok(None)
    }

    async fn settings_files(&self, tool: &'static dyn Tool, open: &ToOpen<'_>) -> Result<Found> {
        let (work, owner) = (open.work.to_owned(), open.owner.to_owned());
        let (home, command) = (self.paths.home.clone(), open.command.to_owned());
        let until = Instant::now() + self.opening_limit();
        let look = move || Found::look(tool, &work, &owner, &home, &command);
        let (folder, kind) = match call_tool(until, look).await {
            Ok(Ok(found)) => return Ok(found),
            Ok(Err(unread))
                if open.family == Family::OpenCode
                    && unread.kind == io::ErrorKind::InvalidInput =>
            {
                return Err(AgentsError::ChatSettingsPath {}.into());
            }
            Ok(Err(unread)) => (unread.folder, format!("{:?}", unread.kind)),
            Err(error) => (open.work.to_owned(), format!("{error:?}")),
        };
        tracing::warn!(kind, "the settings files of a folder were not read");
        Err(AgentsError::FolderInvalid {
            path: folder.display().to_string(),
        }
        .into())
    }

    /// The same for the tool of a stored task that would be opened in `work`.
    pub(super) async fn task_trust(
        &self,
        (task, original): (&AgentTask, &str),
        work: &Path,
        permission: Option<&str>,
        answer: Option<TrustAnswer>,
        ask_again: bool,
        last: bool,
    ) -> Result<Trust> {
        let (profile, family) = self.chat_profile(task, original)?;
        // A changed profile must not cost the user a running conversation.
        if super::launch::unusable(family, &profile.command).is_some() {
            return Err(AgentsError::ChatUnsupported {
                tool: profile.label,
            }
            .into());
        }
        let owner = match task.location {
            TaskLocation::Managed => self.work_root().await?,
            TaskLocation::Worktree => {
                let id = task.owner_project()?;
                let project = self.projects.get(id).await;
                let project =
                    project.map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?;
                let project =
                    project.ok_or_else(|| AgentsError::ProjectNotFound { id: id.into() })?;
                PathBuf::from(project.path)
            }
            TaskLocation::Project | TaskLocation::Directory => work.to_owned(),
        };
        let open = ToOpen {
            family,
            profile: &profile.id,
            acp: profile.acp.as_deref(),
            work,
            owner: &owner,
            command: &profile.command,
            permission,
        };
        let found = self.settings_files(adapter::tool(family), &open).await?;
        // A durable answer may have changed since admission. Only replay a one-time answer.
        let answer = answer.filter(|_| !last || found.files.ask_each_time);
        self.decide_trust(open, found, answer, ask_again).await
    }

    /// The last look, right before the tool is started: a branch, or the time since the question,
    /// may have brought other files. Nothing tells of hooks and rules after this one. Answers the
    /// conversation with how it is opened stored in it.
    pub(super) async fn last_look(
        &self,
        chat: &ChatRow,
        task: &AgentTask,
        once: Option<TrustAnswer>,
    ) -> std::result::Result<ChatRow, LaunchError> {
        let work = Path::new(&chat.record.folder);
        let identity = FolderId::of(work)
            .map_err(|_| LaunchError::refused())?
            .to_string();
        let permission = chat.record.opening.permission.as_deref();
        let failed = |error: Fail<AgentsError>| {
            // The text of either can name a folder.
            let kind = match &error {
                Fail::Domain(code) => code.to_string(),
                Fail::Internal(_) => "internal".to_owned(),
            };
            let generation = chat.generation;
            tracing::error!(agent = %task.id, generation, kind, "the last look at a folder failed");
            LaunchError::refused()
        };
        let trust = self
            .task_trust(
                (task, &chat.record.tool),
                work,
                permission,
                once,
                false,
                true,
            )
            .await;
        let why = match trust.map_err(failed)? {
            Trust::Ready {
                settings,
                shown,
                once,
            } => {
                let stored = self
                    .chat_write(&task.id, chat.generation, move |_, chat, _| {
                        chat.record.generation_trust = once;
                        chat.record.folder_identity = Some(identity);
                        chat.record.trust = Some(UsedTrust { settings, shown });
                        Ok(chat.clone())
                    })
                    .await;
                return match stored {
                    Ok(ChatWrite::Done(chat)) => Ok(chat),
                    Ok(_) => Err(LaunchError::refused()),
                    Err(error) => Err(failed(error)),
                };
            }
            Trust::Ask(ask) => OpenFailure::FolderFiles {
                files: ask.files.into_iter().map(PathBuf::from).collect(),
            },
            Trust::NotKept => OpenFailure::OtherSettings,
        };
        Err(LaunchError::Open { why })
    }
}
