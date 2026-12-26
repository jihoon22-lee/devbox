//! Opening and reopening a conversation, and what Pi answers to the questions we ask.

use super::{Phase, Session, State, UNASKED};
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs;
use crate::adapter::rpc::lists::{self, Listed, Model};
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::settings::{ToolState, flags, wanted};
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::rpc::{Record, message};
use crate::adapter::{
    Conversation, Event, FolderSettings, Open, OpenFailure, Step, TokenCount, TurnBy,
};
use crate::model::{NoticeCode, NoticeLevel, ReportedPermission};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::path::Path;

const NOT_KEPT: &str =
    "Pi가 대화를 저장하지 않아 다시 열 수 없습니다. 프로필 명령에서 --no-session을 빼세요.";
const TOO_LONG: &str =
    "대화 파일의 경로가 너무 길어 다시 열 수 없습니다. 경로가 더 짧은 폴더에서 시작하세요.";
pub(super) const ASKED: &str =
    "확장이 시작하면서 질문을 해 Pi가 끝났습니다. 그 확장을 끄고 다시 여세요.";
/// Said for every new conversation we name, so it is never why Pi did not open.
const OURS: &[u8] = b"Warning: No project session found with id";
/// `Conversation.id` holds at most this much.
const MAX_RECORD: usize = 1024;

const LOCAL: &str = "Pi의 대화 파일이 작업 폴더 밖에 있는지 확인할 수 없어 열지 않았습니다. 대화 파일의 저장 폴더를 작업 폴더 밖으로 바꾸세요.";

pub(super) fn default_home(place: &crate::adapter::Place<'_>) -> Option<std::path::PathBuf> {
    let home = place.home.canonicalize().ok()?;
    if home != place.home || !home.starts_with(place.folder) {
        return None;
    }
    let line = crate::profile::invocation(place.command, Some(place.home))?;
    let vars = [
        "PI_CODING_AGENT_DIR",
        "PI_CODING_AGENT_SESSION_DIR",
        "PI_SESSION_DIR",
    ];
    if line
        .assignments
        .iter()
        .any(|(key, _)| key == "HOME" || vars.contains(&key.as_str()))
        || vars.iter().any(|key| (place.var)(key).is_some())
        || line
            .words
            .iter()
            .any(|w| w.split('=').next() == Some("--session-dir"))
        || !default_settings(&place.folder.join(".pi/settings.json"))
        || !default_settings(&home.join(".pi/agent/settings.json"))
    {
        return None;
    }
    Some(home)
}

/// Only a missing file or a readable settings object without a directory
/// override can establish the default. Do not follow a link to read settings.
fn default_settings(path: &Path) -> bool {
    use crate::adapter::checkout::{Seen, file_within, seen};
    match seen(path) {
        Ok(Seen::Absent) => return true,
        Ok(Seen::There) if path.canonicalize().is_ok_and(|real| real == path) => {}
        _ => return false,
    }
    let Ok(Some(bytes)) = file_within(path, 1024 * 1024) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
        .is_ok_and(|object| !object.contains_key("sessionDir"))
}

/// Pi stores each work folder in its own directory, with a timestamp and
/// the session ID in the file name.
fn default_file(folder: &Path, home: &Path, path: &Path, id: &str) -> bool {
    let Some(work) = folder.to_str() else {
        return false;
    };
    let project = work
        .strip_prefix(['/', '\\'])
        .unwrap_or(work)
        .replace(['/', '\\', ':'], "-");
    let root = home
        .join(".pi/agent/sessions")
        .join(format!("--{project}--"));
    let Some(file) = path.file_name().and_then(|f| f.to_str()) else {
        return false;
    };
    let Some(stamp) = file.strip_suffix(&format!("_{id}.jsonl")) else {
        return false;
    };
    let pattern = b"0000-00-00T00-00-00-000Z";
    path.is_absolute()
        && path.parent() == Some(root.as_path())
        && stamp.len() == pattern.len()
        && stamp.bytes().zip(pattern).all(|(v, &p)| {
            if p == b'0' {
                v.is_ascii_digit()
            } else {
                v == p
            }
        })
}

/// A session may not exist until the first message. Every component that
/// does exist, from the real home on down, must belong to this user.
fn ordinary(folder: &Path, home: &Path, path: &Path, id: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    if !default_file(folder, home, path, id) {
        return false;
    }
    path.ancestors()
        .take_while(|p| p.starts_with(home))
        .all(|p| match p.symlink_metadata() {
            Ok(meta) => {
                meta.uid() == crate::client::own_uid()
                    && if p == path {
                        meta.is_file()
                    } else {
                        meta.is_dir()
                    }
            }
            Err(err) => p != home && err.kind() == std::io::ErrorKind::NotFound,
        })
}

fn safe(open: &Open, file: &Path, id: &str) -> bool {
    if open.trust == FolderSettings::Use {
        return true;
    }
    let path = open.folder.join(file);
    open.pi_home
        .as_deref()
        .is_some_and(|home| ordinary(&open.folder, home, file, id))
        || !path.starts_with(&open.folder)
            && crate::adapter::rpc::folder::destination(&path)
                .is_ok_and(|real| !real.starts_with(&open.folder))
}

pub(super) fn refusal(open: &Open) -> Option<&'static str> {
    open.conversation.as_ref().filter(|c| c.used)?;
    let record = Record::of(open).ok()??;
    (!safe(open, &record.file, &record.id)).then_some(LOCAL)
}

pub(super) fn arguments(open: &Open) -> Vec<String> {
    // Always said: a saved answer or a global default would load a folder nobody was asked about.
    let approve = match open.trust {
        FolderSettings::Use => "--approve",
        FolderSettings::Without | FolderSettings::NotAsked => "--no-approve",
    };
    let mut arguments: Vec<String> = ["--mode", "rpc", approve].map(Into::into).into();
    let used = open.conversation.as_ref().is_some_and(|c| c.used);
    let (flag, value) = match Record::of(open) {
        Ok(Some(record)) if used && safe(open, &record.file, &record.id) => {
            ("--session", record.file.to_string_lossy().into_owned())
        }
        Ok(Some(record)) => ("--session-id", record.id),
        // Also for one that is not opened: without it `--continue` of the profile would load
        // another conversation.
        Ok(None) | Err(_) => ("--session-id", open.fresh.clone()),
    };
    arguments.extend([flag.to_owned(), value]);
    arguments.extend(flags(open));
    if let Some(file) = open.delegate.as_ref().and_then(|d| d.file.as_ref()) {
        arguments.extend(["-e".into(), file.to_string_lossy().into_owned()]);
    }
    arguments
}

/// Pi's reasoning levels of a model.
pub(in crate::adapter) fn efforts(model: &Model) -> Vec<String> {
    if !model.reasoning {
        return vec!["off".into()];
    }
    if let Some(levels) = &model.thinking_levels {
        return levels.clone();
    }
    let map = &model.thinking_level_map;
    let usual = ["off", "minimal", "low", "medium", "high"];
    let hidden = |level: &&str| map.get(*level).is_some_and(Option::is_none);
    let given = |level: &&str| map.get(*level).is_some_and(Option::is_some);
    usual
        .into_iter()
        .filter(|level| !hidden(level))
        .chain(["xhigh", "max"].into_iter().filter(given))
        .map(Into::into)
        .collect()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    success: bool,
    #[serde(deserialize_with = "odd")]
    error: String,
}

#[derive(Default, Deserialize)]
#[serde(default, bound = "T: DeserializeOwned + Default")]
struct Data<T> {
    #[serde(deserialize_with = "odd")]
    data: T,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Models {
    #[serde(deserialize_with = "odd")]
    models: Vec<Model>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Commands {
    #[serde(deserialize_with = "odd")]
    commands: Vec<Listed>,
}

fn data<T: DeserializeOwned + Default>(line: &Line<'_>) -> T {
    line.read::<Data<T>>().data
}

impl Session {
    pub(super) fn start(&mut self, step: &mut Step) {
        if let Some(message) = refusal(&self.0.open) {
            return self.fail(
                step,
                OpenFailure::Tool {
                    message: message.into(),
                },
            );
        }
        if let Err(failure) = Record::of(&self.0.open) {
            return self.fail(step, failure);
        }
        let after = After::Open;
        self.0
            .pipe
            .ask(step, Why::State { after }, "get_state", json!({}));
    }

    pub(super) fn complained(&mut self, line: &[u8]) {
        if self.0.phase == Phase::Opening && !line.starts_with(OURS) {
            self.0.complaint.push(line);
        }
    }

    pub(super) fn ended(&mut self, step: &mut Step) {
        let mut text = self.0.complaint.text();
        if text.is_empty() && self.0.asked_while_opening {
            text = ASKED.into();
        }
        self.fail(step, OpenFailure::Tool { message: text });
    }

    pub(super) fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.0.phase == Phase::Failed {
            return;
        }
        let Some(line) = Line::parse(bytes) else {
            // It may have been an answer, or a change that nobody saw.
            if bytes.iter().any(|byte| !byte.is_ascii_whitespace()) {
                self.unread(step, bytes);
            }
            return;
        };
        if line.kind == "extension_error" && self.0.open.delegate.is_some() {
            #[derive(Default, Deserialize)]
            struct Extension {
                event: String,
            }
            if line.read::<Extension>().event == "register_mcp_server" {
                step.events.push(Event::Delegates(false));
            }
        }
        let opening = self.0.phase == Phase::Opening;
        match line.kind.as_str() {
            "response" => self.response(step, &line),
            "extension_ui_request" if opening => self.asked_early(step, &Asked::of(&line)),
            "extension_ui_request" => {
                let State {
                    dialogs,
                    pipe,
                    talk,
                    ..
                } = &mut self.0;
                let asked = Asked::of(&line);
                dialogs.asked(step, pipe, talk, &asked, |asked, _| dialogs::card(asked));
            }
            "thinking_level_changed" if !opening => {
                self.0.settings.changed(step, &mut self.0.pipe);
            }
            _ => self.talked(step, &line, opening),
        }
    }

    /// What an extension asks while Pi opens. No answer is written: Pi does not hear one then.
    fn asked_early(&mut self, step: &mut Step, asked: &Asked) {
        let level = match asked.method.as_str() {
            "select" | "confirm" | "input" | "editor" => NoticeLevel::Warning,
            "notify" => {
                let State {
                    dialogs,
                    pipe,
                    talk,
                    ..
                } = &mut self.0;
                return dialogs.asked(step, pipe, talk, asked, |_, _| None);
            }
            _ => return,
        };
        self.0.asked_while_opening = true;
        let title = &asked.title;
        let text = format!("확장이 시작하면서 물은 것에 답하지 못했습니다: {title}");
        self.0.talk.notice(step, level, NoticeCode::Tool, &text);
    }

    fn response(&mut self, step: &mut Step, line: &Line<'_>) {
        let head: Head = line.read();
        let Some((number, why)) = self.0.pipe.answered(&head.id) else {
            return;
        };
        let error = (!head.success).then_some(head.error.as_str());
        let of_the_conversation = matches!(why, Why::Stats)
            || matches!(why, Why::State { after } if after != After::Open);
        let expected = if why == Why::Stats {
            "get_session_stats"
        } else {
            "get_state"
        };
        if of_the_conversation && self.moved(step, line, head.success, expected) {
            return;
        }
        match why {
            Why::State { after } => {
                let state = head.success.then(|| data::<ToolState>(line));
                if after == After::Open {
                    self.opened(step, state.ok_or(head.error));
                } else {
                    let (settings, pipe) = (&mut self.0.settings, &mut self.0.pipe);
                    settings.told(step, pipe, after, state.as_ref());
                    if let Some(state) = state
                        && after == After::Lost
                    {
                        self.found(step, &state);
                    }
                }
            }
            Why::Model { .. } | Why::Effort { .. } => {
                self.0
                    .settings
                    .answered(step, &mut self.0.pipe, &why, error);
            }
            Why::Models if head.success => {
                let listed = data::<Models>(line).models;
                let models = lists::models(&listed, self.0.standing.as_deref(), efforts);
                step.events.push(Event::Models(models));
            }
            Why::Commands if head.success => {
                lists::commands(step, data::<Commands>(line).commands);
            }
            Why::Stats if head.success => lists::totals(step, line),
            Why::Prompt { instruction, .. } => {
                self.prompted(step, number, instruction, line, error);
            }
            Why::Steer { instruction, .. } => self.steered(step, instruction, line, error),
            Why::Queue if head.success => self.given_back(step, line),
            Why::Compact => self.compacted(step, error),
            Why::Stop { turn } => self.stopped(step, turn, error),
            Why::LastText => self.last_said(step, line, head.success),
            _ => {}
        }
    }

    /// The first `get_state` was answered: the conversation is the one we asked for, or none.
    fn opened(&mut self, step: &mut Step, state: Result<ToolState, String>) {
        if self.0.phase != Phase::Opening {
            return;
        }
        let (conversation, replaced, state) = match self.check(state) {
            Ok(checked) => checked,
            Err(failure) => return self.fail(step, failure),
        };
        self.0.phase = Phase::Opened;
        self.0.complaint = Default::default();
        self.0.session = state.session_id.clone();
        step.events.push(Event::Opened {
            conversation,
            version: None,
            replaced,
        });
        let mut reported = self.0.settings.begin(&state);
        reported.permission = Some(ReportedPermission {
            value: Some(UNASKED.into()),
            detail: "Pi에 승인 기능 없음".into(),
        });
        step.events.push(Event::Reported(reported));
        // An extension started a run while Pi was opening.
        if state.is_streaming {
            self.0.talk.start(step, TurnBy::Tool, false, None);
        }
        if wanted(&self.0.open).0.is_none() {
            self.0.standing = state.model();
        }
        for (why, name) in [
            (Why::Models, "get_available_models"),
            (Why::Commands, "get_commands"),
            (Why::Stats, "get_session_stats"),
        ] {
            self.0.pipe.ask(step, why, name, json!({}));
        }
    }

    /// Gives what `Opened` says of the conversation: its text and whether it is a new one.
    fn check(
        &self,
        state: Result<ToolState, String>,
    ) -> Result<(String, bool, ToolState), OpenFailure> {
        let tool = |text: &str| OpenFailure::Tool {
            message: message(text),
        };
        let open = &self.0.open;
        let state = state.map_err(|error| tool(&error))?;
        let Some(file) = state.session_file.as_deref().filter(|f| !f.is_empty()) else {
            return Err(tool(NOT_KEPT));
        };
        if !safe(open, Path::new(file), &state.session_id) {
            return Err(tool(LOCAL));
        }
        let stored: Option<&Conversation> = open.conversation.as_ref();
        let used = stored.is_some_and(|conversation| conversation.used);
        // Pi makes an empty conversation where the file is gone, and says nothing.
        let empty = used && state.message_count == 0;
        // It writes the file with the first message, so one of commands alone has none. Without a
        // token no answer of a model can be lost.
        let counted = open
            .tokens
            .is_some_and(|tokens| tokens != TokenCount::default());
        if empty && counted {
            return Err(OpenFailure::Gone);
        }
        let asked = match Record::of(open)? {
            Some(record) => record.id,
            None => open.fresh.clone(),
        };
        if !empty && state.session_id != asked {
            return Err(OpenFailure::OtherConversation);
        }
        let Some(model) = state.model() else {
            return Err(OpenFailure::SignIn);
        };
        // A name without a provider is left to Pi to resolve.
        let other = |wanted: &str| wanted.contains('/') && wanted != model;
        if wanted(open).0.is_some_and(other) {
            return Err(OpenFailure::OtherSettings);
        }
        // Kept letter for letter: another text reads as a conversation that was never used.
        if let Some(conversation) = stored.filter(|conversation| conversation.used && !empty) {
            return Ok((conversation.id.clone(), false, state));
        }
        let record = Record {
            id: state.session_id.clone(),
            file: open.folder.join(file),
            folder: open.folder.clone(),
        };
        serde_json::to_string(&record)
            .ok()
            .filter(|text| text.len() <= MAX_RECORD)
            .map(|text| (text, empty, state))
            .ok_or_else(|| tool(TOO_LONG))
    }
}
