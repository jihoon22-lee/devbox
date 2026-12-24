//! Opening and reopening a conversation, and what omp says until it is open.

use super::own;
use super::trust::SETTINGS;
use super::{Phase, Session, State};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::rpc::dialogs::Asked;
use crate::adapter::rpc::lists::{self, Listed, Model};
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::settings::{ToolState, flags, wanted};
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::rpc::{Record, message};
use crate::adapter::{Event, FolderSettings, Open, OpenFailure, Place, Step, TurnBy};
use crate::model::text::visible;
use crate::model::{NoticeCode, NoticeLevel, PermissionChoice, ReportedPermission};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::path::PathBuf;

const NOT_KEPT: &str =
    "omp가 대화를 저장하지 않아 다시 열 수 없습니다. 프로필 명령에서 --no-session을 빼세요.";
const TOO_LONG: &str =
    "대화 파일의 경로가 너무 길어 다시 열 수 없습니다. 경로가 더 짧은 폴더에서 시작하세요.";
const OTHER_PROTOCOL: &str = "이 omp가 쓰는 대화 방식을 Devbox가 아직 모릅니다.";
const ASKED: &str = "확장이 시작하면서 물은 것에 취소로 답했습니다";
const WITHOUT: &str = "폴더의 설정 없이 시작했습니다. omp에서는 내가 만든 확장, 스킬, 규칙, MCP 서버도 함께 꺼집니다.";
/// What omp writes of a session file that another of its processes holds.
const HELD: &str = "is open for writing in another omp process";
/// The version of the protocol the adapter speaks.
const PROTOCOL: u64 = 1;
/// `Conversation.id` holds at most this much.
const MAX_RECORD: usize = 1024;
/// The builtin commands that answer with text and are done. The others open a screen of the
/// terminal, have a button here or move the conversation.
const BUILTIN: [&str; 7] = [
    "context",
    "usage",
    "tools",
    "todo",
    "jobs",
    "dirs",
    "changelog",
];

/// The record whose file the conversation is reopened from. `None` where it is made anew.
fn reopened(open: &Open) -> Option<Record> {
    open.conversation.as_ref().filter(|c| c.used)?;
    Record::of(open).ok().flatten()
}

pub(super) fn arguments(open: &Open) -> Vec<String> {
    let cwd = format!("--cwd={}", open.folder.to_string_lossy());
    let mut arguments: Vec<String> = ["--mode", "rpc-ui", "--allow-home", &cwd]
        .map(Into::into)
        .into();
    let mut add = |words: &[&str]| arguments.extend(words.iter().map(|&w| w.to_owned()));
    // Else it starts the language servers that lie in the folder, asking nobody.
    if open.trust != FolderSettings::Use {
        add(&["--no-lsp"]);
    }
    if open.trust == FolderSettings::Without {
        // Only a server nobody has is left, so none is started.
        add(&[
            "--no-extensions",
            "--no-skills",
            "--no-rules",
            "--only-mcp=devbox-none",
        ]);
    }
    match reopened(open) {
        // Never by the id: omp would open the folder the record names and run its files.
        Some(record) => add(&["--resume", &record.file.to_string_lossy()]),
        None => add(&["--session-id", &open.fresh]),
    }
    let mode = open.settings.permission.as_deref();
    let mode = mode.filter(|mode| !mode.is_empty());
    add(&["--approval-mode", mode.unwrap_or("always-ask")]);
    arguments.extend(flags(open));
    arguments
}

/// The folder's settings win over the mode we ask for.
fn overridden(trust: FolderSettings, shown: &[PathBuf]) -> bool {
    let wins =
        |path: &PathBuf| SETTINGS.iter().any(|name| path.ends_with(name)) || path.ends_with(".env");
    trust == FolderSettings::Use && shown.iter().any(wins)
}

pub(super) fn permissions(
    trust: FolderSettings,
    shown: &[PathBuf],
    command: &str,
) -> Vec<PermissionChoice> {
    let choice = |value: &str, label: &str, note: &str| PermissionChoice {
        value: value.into(),
        label: label.into(),
        note: note.into(),
    };
    let mut choices = vec![
        choice(
            "always-ask",
            "실행 전에 묻기",
            "파일 수정과 명령 실행을 먼저 묻습니다. 파일과 웹을 읽고 찾는 것, omp 설정에서 허용한 도구, 허용한 하위 작업이 하는 일은 묻지 않습니다.",
        ),
        choice(
            "write",
            "명령만 묻기",
            "명령 실행을 먼저 묻습니다. 파일 수정과 MCP 도구는 묻지 않습니다. omp가 이 폴더의 omp 설정을 고치면 명령도 묻지 않게 될 수 있습니다.",
        ),
        choice(
            "yolo",
            "묻지 않고 실행",
            "모든 일을 묻지 않고 합니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다.",
        ),
    ];
    if own::unasked(command) || overridden(trust, shown) {
        choices.retain(|choice| choice.value == "yolo");
    }
    choices
}

/// See `Tool::recall`. What cannot be read leaves the narrower side.
pub(super) fn recall(open: &mut Open, place: &Place<'_>) {
    open.unsettled.clear();
    open.program = own::program(place.command);
    // A conversation without an instruction has no file, so one that may be there was used.
    if open.conversation.as_ref().is_some_and(|c| !c.used)
        && let Ok(Some(record)) = Record::of(open)
        && !matches!(seen(&record.file), Ok(Seen::Absent))
        && let Some(conversation) = &mut open.conversation
    {
        conversation.used = true;
    }
    open.unsure = own::rewritten(place.command);
    // A word of the command that ends approvals wins over whatever is chosen. Among rewritten
    // words it may only be text, and a real one wins in omp anyway.
    let mode = if !open.unsure && own::unasked(place.command) {
        "yolo".to_owned()
    } else {
        let chosen = open.settings.permission.take();
        chosen.filter(|mode| !mode.is_empty()).unwrap_or_else(|| {
            let said = || own::said(place.command).or_else(|| own::written(place));
            let kept = (!open.unsure).then(said).flatten();
            let kept = kept.or_else(|| own::narrowest(place));
            kept.unwrap_or("always-ask").to_owned()
        })
    };
    open.settings.permission = Some(mode);
}

/// What omp's reasoning levels of a model are.
fn efforts(model: &Model) -> Vec<String> {
    if !model.reasoning {
        return vec!["off".into()];
    }
    let of_model = model.thinking.iter().flat_map(|t| t.efforts.clone());
    ["off", "auto"]
        .into_iter()
        .map(Into::into)
        .chain(of_model)
        .collect()
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ready {
    #[serde(deserialize_with = "odd")]
    supported_protocol_versions: Vec<u64>,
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

/// `notice`, `extension_error` and a message of an extension.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Told {
    #[serde(deserialize_with = "odd")]
    level: String,
    #[serde(deserialize_with = "odd")]
    message: String,
    #[serde(deserialize_with = "odd")]
    error: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Custom,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Custom {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "said")]
    content: String,
    #[serde(deserialize_with = "odd")]
    display: bool,
}

fn data<T: DeserializeOwned + Default>(line: &Line<'_>) -> T {
    line.read::<Data<T>>().data
}

fn tool_said(text: &str) -> OpenFailure {
    OpenFailure::Tool {
        message: message(text),
    }
}

impl Session {
    pub(super) fn start(&mut self, step: &mut Step) {
        let used = self.0.open.conversation.as_ref().is_some_and(|c| c.used);
        if used && let Err(failure) = Record::of(&self.0.open) {
            self.fail(step, failure);
        }
    }

    /// Only the first outcome of the opening counts.
    fn fail(&mut self, step: &mut Step, failure: OpenFailure) {
        if self.0.phase == Phase::Opening {
            self.0.phase = Phase::Failed;
            self.0.complaint = Default::default();
            step.events.push(Event::OpenFailed(failure));
        }
    }

    pub(super) fn complained(&mut self, line: &[u8]) {
        if self.0.phase != Phase::Opening {
            return;
        }
        // Looked for in every line: only the end of a long text is kept.
        let text = String::from_utf8_lossy(line);
        self.0.signed_out |= text.contains("No default model selected");
        self.0.gone |= text.starts_with("Error: Session \"") && text.contains("\" not found");
        self.0.complaint.push(line);
    }

    pub(super) fn ended(&mut self, step: &mut Step) {
        // The standard error of a reason omp has said holds only lines of its code.
        let failure = if let Some(reason) = self.0.reason.take() {
            OpenFailure::Tool { message: reason }
        } else if self.0.signed_out {
            OpenFailure::SignIn
        } else if self.0.gone {
            OpenFailure::Gone
        } else {
            let message = self.0.complaint.text();
            OpenFailure::Tool { message }
        };
        self.fail(step, failure);
    }

    pub(super) fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.0.phase == Phase::Failed {
            return;
        }
        let Some(line) = Line::parse(bytes) else {
            return;
        };
        let opening = self.0.phase == Phase::Opening;
        match line.kind.as_str() {
            "ready" if opening && !self.0.ready => self.ready(step, &line.read()),
            "response" => self.response(step, &line),
            "available_commands_update" => self.commands(step, line.read::<Commands>().commands),
            "extension_ui_request" if opening => self.asked_early(step, &line.read()),
            "notice" if opening => self.noticed_early(step, line.read()),
            "extension_error" if opening => {
                let told: Told = line.read();
                self.notice(step, &told.level, &told.error);
            }
            "message_start" if opening => {
                let Custom {
                    role,
                    content,
                    display,
                } = line.read::<Messaged>().message;
                if role == "custom" && display {
                    self.notice(step, "", &content);
                }
            }
            "thinking_level_changed" | "model_changed" | "retry_fallback_applied" if !opening => {
                self.0.settings.changed(step, &mut self.0.pipe);
            }
            // omp's queue is followed from the start.
            "queue_update" if opening => self.talked(step, &line),
            "notice" => {
                let told: Told = line.read();
                self.notice(step, &told.level, &told.message);
            }
            _ if !opening => self.talked(step, &line),
            _ => {}
        }
    }

    fn ready(&mut self, step: &mut Step, ready: &Ready) {
        self.0.ready = true;
        if !ready.supported_protocol_versions.contains(&PROTOCOL) {
            return self.fail(step, tool_said(OTHER_PROTOCOL));
        }
        let filter = json!({"events": null, "messageUpdates": "delta"});
        self.0
            .pipe
            .ask(step, Why::Filter, "set_event_filter", filter);
        let after = After::Open;
        self.0
            .pipe
            .ask(step, Why::State { after }, "get_state", json!({}));
    }

    fn notice(&mut self, step: &mut Step, level: &str, text: &str) {
        let level = match level {
            "warning" => NoticeLevel::Warning,
            "error" => NoticeLevel::Error,
            _ => NoticeLevel::Info,
        };
        self.0.talk.notice(step, level, NoticeCode::Tool, text);
    }

    fn noticed_early(&mut self, step: &mut Step, told: Told) {
        if told.message.contains(HELD) {
            // Said as the failure in a moment.
            self.0.in_use = true;
        } else if !self.0.ready && told.level == "error" {
            self.0.reason.get_or_insert_with(|| message(&told.message));
        } else {
            self.notice(step, &told.level, &told.message);
        }
    }

    /// What is asked while omp opens. It holds our commands until it is answered.
    fn asked_early(&mut self, step: &mut Step, asked: &Asked) {
        let State {
            dialogs,
            pipe,
            talk,
            ..
        } = &mut self.0;
        match asked.method.as_str() {
            "select" | "confirm" | "input" | "editor" | "form" => {
                if asked.id.is_empty() {
                    return;
                }
                pipe.reply(step, None, &asked.id, json!({"cancelled": true}));
                let text = format!("{ASKED}: {}", visible(&asked.title));
                talk.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &text);
            }
            // A notice, a place of a terminal, or a method we do not know.
            _ => dialogs.asked(step, pipe, talk, asked, |_, _| None),
        }
    }

    fn commands(&mut self, step: &mut Step, listed: Vec<Listed>) {
        let builtin = |c: &Listed| c.source == "builtin";
        self.0.builtin_jobs = listed.iter().any(|c| builtin(c) && c.name == "jobs");
        let shown = listed.into_iter().filter(|c| match c.source.as_str() {
            "builtin" => BUILTIN.contains(&c.name.as_str()),
            "skill" | "extension" | "custom" | "file" => true,
            _ => false,
        });
        lists::commands(step, shown.collect());
    }

    fn response(&mut self, step: &mut Step, line: &Line<'_>) {
        let head: Head = line.read();
        let Some((number, why)) = self.0.pipe.answered(&head.id) else {
            return;
        };
        let error = (!head.success).then_some(head.error.as_str());
        match why {
            Why::State { after } => {
                let state = head.success.then(|| data::<ToolState>(line));
                if after == After::Open {
                    self.opened(step, state.ok_or(head.error));
                } else {
                    let (settings, pipe) = (&mut self.0.settings, &mut self.0.pipe);
                    settings.told(step, pipe, after, state.as_ref());
                }
            }
            Why::Model { .. } | Why::Effort { .. } => {
                self.0
                    .settings
                    .answered(step, &mut self.0.pipe, &why, error);
            }
            Why::Models if head.success => {
                let listed = data::<Models>(line).models;
                lists::models(step, &listed, self.0.standing.as_deref(), efforts);
            }
            Why::Stats if head.success => lists::totals(step, line),
            Why::Prompt { instruction, .. } => {
                self.prompted(step, number, instruction, line, error);
            }
            Why::Steer { instruction, .. } => {
                self.steered(step, number, instruction, line, error);
            }
            Why::Compact => self.compacted(step, error),
            Why::EndWork { .. } => {
                if let Some(error) = error {
                    self.warn(step, error);
                }
            }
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
        step.events.push(Event::Opened {
            conversation,
            version: None,
            replaced,
        });
        let mut reported = self.0.settings.begin(&state);
        reported.permission = Some(permission(&self.0.open));
        step.events.push(Event::Reported(reported));
        // An error said before `ready`, which did not keep the conversation from opening.
        if let Some(reason) = self.0.reason.take() {
            self.notice(step, "error", &reason);
        }
        // An extension started a run while omp was opening.
        if state.is_streaming {
            self.0.runs.running = true;
            self.0.talk.start(step, TurnBy::Tool, false, None);
        }
        let open = &self.0.open;
        if open.trust == FolderSettings::Without && open.conversation.is_none() {
            self.notice(step, "", WITHOUT);
        }
        if wanted(&self.0.open).0.is_none() {
            self.0.standing = state.model();
        }
        for (why, name) in [
            (Why::Models, "get_available_models"),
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
        let open = &self.0.open;
        let state = state.map_err(|error| tool_said(&error))?;
        let Some(file) = state.session_file.as_deref().filter(|f| !f.is_empty()) else {
            return Err(tool_said(NOT_KEPT));
        };
        let stored = open.conversation.as_ref();
        let used = stored.is_some_and(|conversation| conversation.used);
        let asked = reopened(open).map_or_else(|| open.fresh.clone(), |record| record.id);
        if state.session_id != asked {
            return Err(if self.0.in_use {
                OpenFailure::InUse
            } else if used {
                let id = visible(&state.session_id);
                let program = match open.program.as_str() {
                    "" => "omp",
                    program => program,
                };
                tool_said(&format!(
                    "omp가 이 대화 대신 {id}를 열었습니다. 다른 omp에서 이어 간 대화면 터미널에서 {program} --resume {id}로 여세요."
                ))
            } else {
                OpenFailure::OtherConversation
            });
        }
        if state.model().is_none() {
            return Err(OpenFailure::SignIn);
        }
        // Kept letter for letter: another text reads as a conversation that was never used.
        if let Some(conversation) = stored.filter(|_| used) {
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
            .map(|text| (text, stored.is_some(), state))
            .ok_or_else(|| tool_said(TOO_LONG))
    }
}

/// The mode the tool was opened with, unless the folder's settings or the command may have won
/// over it.
fn permission(open: &Open) -> ReportedPermission {
    let mode = open.settings.permission.as_deref().unwrap_or_default();
    let kept = mode == "yolo" || !(open.unsure || overridden(open.trust, &open.shown));
    let value = (!mode.is_empty() && kept).then(|| mode.to_owned());
    ReportedPermission {
        detail: value.clone().unwrap_or_default(),
        value,
    }
}
