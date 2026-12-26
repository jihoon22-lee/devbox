//! Opening and reopening a conversation, and what omp says until it is open.

use super::launch::{overridden, reopened};
use super::{Phase, Session, State};
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::lists::{self, Listed, Model};
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::settings::{ToolState, wanted};
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::rpc::{Record, message};
use crate::adapter::{Event, FolderSettings, Open, OpenFailure, Step, TurnBy};
use crate::model::text::visible;
use crate::model::{NoticeCode, NoticeLevel, ReportedPermission};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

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

/// What omp's reasoning levels of a model are.
pub(super) fn efforts(model: &Model) -> Vec<String> {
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

/// Whether this `ready` offers the protocol we speak; else what the user is told.
pub(super) fn speaks(ready: &Line<'_>) -> Result<(), &'static str> {
    let offered = ready.read::<Ready>().supported_protocol_versions;
    if offered.contains(&PROTOCOL) {
        Ok(())
    } else {
        Err(OTHER_PROTOCOL)
    }
}

pub(super) fn signed_out(stderr: &str) -> bool {
    stderr.contains("No default model selected")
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
        self.0.signed_out |= signed_out(&text);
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
            // It may have been an answer, or a change that nobody saw.
            if bytes.iter().any(|byte| !byte.is_ascii_whitespace()) {
                self.unread(step, bytes);
            }
            return;
        };
        let opening = self.0.phase == Phase::Opening;
        match line.kind.as_str() {
            "ready" => {
                if opening && !self.0.ready {
                    self.ready(step, &line);
                }
                if self.0.phase != Phase::Failed {
                    self.register(step);
                }
            }
            "host_tool_call" => self.host_call(step, &line),
            "host_tool_cancel" => self.0.host.cancel(step, &line),
            "response" => self.response(step, &line),
            "session_settled" if !opening => self.settled(step),
            "available_commands_update" => self.commands(step, line.read::<Commands>().commands),
            "extension_ui_request" if opening => self.asked_early(step, &Asked::of(&line)),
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
            _ if !opening => {
                self.before(step, &line);
                self.talked(step, &line);
            }
            _ => {}
        }
    }

    fn ready(&mut self, step: &mut Step, line: &Line<'_>) {
        self.0.ready = true;
        if let Err(other) = speaks(line) {
            return self.fail(step, tool_said(other));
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
            // Nothing is open that it could take back.
            "cancel" => {}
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
            Why::HostTools => self.0.host.registered(step, head.success, line),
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
            Why::Stats if head.success => lists::totals(step, line),
            Why::Prompt { instruction, .. } => {
                self.prompted(step, number, instruction, line, error);
            }
            Why::Steer { instruction, .. } => {
                self.steered(step, number, instruction, line, error);
            }
            Why::Compact => self.compacted(step, error),
            Why::LastText => self.last_said(step, line, head.success),
            Why::Stop { turn } => self.stopped(step, turn, line, error),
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
        self.0.session = state.session_id.clone();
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
