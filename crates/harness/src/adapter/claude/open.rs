//! Opening a conversation. Before `Opened` the version, the sign-in, the conversation, the
//! folder's settings, the model and the rights are looked at, and the chosen values hold.

use super::wire::{self, Settings};
use super::{CLAUDE_MIN_VERSION, MAX_MESSAGE, Pending, Phase, Session, guard, message};
use crate::adapter::{
    ChatCommand, ChatWork, Event, FolderSettings, Open, OpenFailure, Step, WriteKind, older,
};
use crate::model::text::{clean, cut_end, short_id, visible};
use crate::model::{ChatModel, NoticeCode, NoticeLevel, ReportedPermission, ReportedSettings};
use serde_json::{Value, json};
use std::path::PathBuf;

pub(super) struct Choice {
    pub value: &'static str,
    pub label: &'static str,
    pub note: &'static str,
}

/// Narrowest first; the order is also how modes are compared.
pub(super) const CHOICES: [Choice; 4] = [
    Choice {
        value: "plan",
        label: "계획만",
        note: "계획만 세우게 합니다. 그래도 파일을 고치거나 명령을 돌리려 하면 먼저 묻습니다.",
    },
    Choice {
        value: "default",
        label: "실행 전에 묻기",
        note: "파일 수정과 명령 실행을 먼저 묻습니다. 읽기만 하는 명령, Claude Code 설정이나 \
               프로필의 명령에서 허용한 일은 묻지 않습니다.",
    },
    Choice {
        value: "acceptEdits",
        label: "파일 수정 허용",
        note: "작업 폴더 안의 파일 수정과 mkdir·touch·rm·rmdir·mv·cp·sed 명령은 묻지 \
               않습니다. 다른 명령은 먼저 묻습니다.",
    },
    Choice {
        value: "bypassPermissions",
        label: "모두 허용",
        note: "묻지 않고 이 PC의 모든 파일과 네트워크를 씁니다.",
    },
];

/// Commands that would break the conversation, that the app does by itself or that mean
/// something in a terminal only.
const HIDDEN: [&str; 8] = [
    "clear",
    "model",
    "effort",
    "color",
    "focus",
    "heapdump",
    "agents",
    "workflow-launch-exec",
];

/// Where a mode stands among the choices. `None` for a mode that is none of them.
pub(super) fn rank(mode: &str) -> Option<usize> {
    CHOICES.iter().position(|choice| choice.value == mode)
}

/// The model named on the command line. A resumed conversation would otherwise go on with the
/// model of its last turn, not the one last chosen.
fn passed_model(open: &Open) -> Option<&str> {
    let resumed = open.conversation.as_ref().is_some_and(|c| c.used);
    let reported = open.reported.model.as_deref().filter(|_| resumed);
    open.settings.model.as_deref().or(reported)
}

pub(super) fn arguments(open: &Open) -> Vec<String> {
    let mut words: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(String::from)
    .into();
    words.push(match &open.conversation {
        None => format!("--session-id={}", open.fresh),
        Some(c) if c.used => format!("--resume={}", c.id),
        Some(c) => format!("--session-id={}", c.id),
    });
    if open.trust == FolderSettings::Without {
        words.push("--setting-sources=user".into());
    }
    // One word each, so that a value that starts with "-" is never another argument.
    let named = [
        ("--model", passed_model(open)),
        ("--effort", open.settings.effort.as_deref()),
        ("--permission-mode", open.settings.permission.as_deref()),
    ];
    for (name, value) in named {
        words.extend(value.map(|value| format!("{name}={value}")));
    }
    words
}

/// The `initialize` answer alone: too old, not signed in, or neither.
pub(super) fn judge(answer: &wire::Initialized) -> Result<(), OpenFailure> {
    let Some(version) = &answer.claude_code_version else {
        return Err(OpenFailure::TooOld {
            version: String::new(),
        });
    };
    if older(version, CLAUDE_MIN_VERSION) == Some(true) {
        let version = short_id(version);
        return Err(OpenFailure::TooOld { version });
    }
    // With an API key the token source is "none" too, and other providers have no sign-in here.
    let signed_out = answer.account.as_ref().is_some_and(|account| {
        account.token_source.as_deref() == Some("none")
            && account.api_key_source.is_none()
            && account.api_provider.as_deref() == Some("firstParty")
    });
    if signed_out {
        return Err(OpenFailure::SignIn);
    }
    Ok(())
}

/// The models to choose from, as `Event::Models` tells them.
#[expect(dead_code, reason = "Task 7.8 looks at the tool with it")]
pub(super) fn models(answer: &wire::Initialized) -> Vec<ChatModel> {
    listed(answer.models.as_deref().unwrap_or_default())
}

fn listed(models: &[wire::Model]) -> Vec<ChatModel> {
    let is_default = |model: &&wire::Model| model.value.as_deref() == Some("default");
    let usual = models.iter().find(is_default);
    let usual = usual.and_then(|model| model.resolved_model.as_deref());
    models
        .iter()
        .filter(|model| !is_default(model))
        .filter_map(|model| {
            let value = model.value.clone()?;
            let label = model
                .display_name
                .as_deref()
                .filter(|name| !name.is_empty());
            Some(ChatModel {
                label: message(label.unwrap_or(&value)),
                efforts: model.supported_effort_levels.clone().unwrap_or_default(),
                default_effort: None,
                is_default: usual.is_some() && model.resolved_model.as_deref() == usual,
                value,
            })
        })
        .collect()
}

/// What can be typed as a command. A name of a skill or command is made by the folder.
pub(super) fn commands(listed: &[wire::Command]) -> Vec<ChatCommand> {
    listed
        .iter()
        .filter_map(|command| {
            let name = command.name.as_deref()?;
            let odd = |c: char| c.is_whitespace() || c.is_control();
            if name.is_empty()
                || name.starts_with("__")
                || HIDDEN.contains(&name)
                || name.contains(odd)
                || visible(name) != name
            {
                return None;
            }
            let description = command.menu_description.as_deref();
            let description = description.or(command.description.as_deref());
            Some(ChatCommand {
                name: name.to_owned(),
                description: message(description.unwrap_or_default()),
            })
        })
        .collect()
}

/// The schedules of this process. `None` when the tool did not say.
fn crons(work: Option<wire::WorkInFlight>) -> Option<Vec<ChatWork>> {
    let listed = work?.session_cron_list?;
    let work = listed.into_iter().map(|cron| {
        let once = if cron.recurring == Some(false) {
            "한 번 · "
        } else {
            ""
        };
        let schedule = cron.schedule.unwrap_or_default();
        let prompt = cron.prompt.unwrap_or_default();
        let mut command = visible(&format!("{once}{schedule} · {prompt}"));
        cut_end(&mut command, MAX_MESSAGE);
        ChatWork {
            id: format!("cron:{}", short_id(&cron.id.unwrap_or_default())),
            command,
            turn: None,
            process: false,
        }
    });
    Some(work.collect())
}

/// What the user reads when the chosen effort does not hold; `now` is `None` for a model that has
/// none.
pub(super) fn effort_text(chosen: &str, now: Option<&str>) -> String {
    match now {
        Some(now) => format!(
            "고른 추론 수준 {chosen}이(가) 걸리지 않아 {now}(으)로 이어 갑니다. 환경 변수 \
             CLAUDE_CODE_EFFORT_LEVEL이나 Claude Code의 maxEffortLevel 설정이 정하고 있을 수 \
             있습니다."
        ),
        None => format!("이 모델은 추론 수준을 고를 수 없어 {chosen} 없이 이어 갑니다."),
    }
}

/// The settings of the user's own: later ones win.
const OWN: [&str; 3] = ["userSettings", "flagSettings", "policySettings"];

fn of_source<'a>(
    settings: &'a Settings,
    name: &str,
) -> impl Iterator<Item = &'a wire::SourceSettings> {
    let sources = settings.sources.iter().flatten();
    sources
        .filter(move |source| source.source.as_deref() == Some(name))
        .filter_map(|source| source.settings.as_ref())
}

fn default_mode(settings: &wire::SourceSettings) -> Option<&str> {
    settings.permissions.as_ref()?.default_mode.as_deref()
}

/// Whether the user wrote what plan mode does with commands.
fn user_set_plan_checks(settings: &Settings) -> bool {
    OWN.iter()
        .any(|name| of_source(settings, name).any(|s| s.use_auto_mode_during_plan.is_some()))
}

/// The mode to set when no permission was chosen and the folder or the tool decided a wider one
/// than the user did.
fn narrowed<'a>(mode: &str, settings: &'a Settings) -> Option<&'a str> {
    // The tool restores the plan of a conversation that ended in it, and approving the plan goes
    // back to the folder's or the user's mode unless it is entered from "default" again.
    if mode == "plan" {
        return Some("plan");
    }
    // A folder cannot turn on bypass, so the user or the profile did.
    if mode == "bypassPermissions" {
        return None;
    }
    let user = OWN
        .iter()
        .filter_map(|name| of_source(settings, name).find_map(default_mode))
        .next_back();
    let folder = ["projectSettings", "localSettings"]
        .iter()
        .any(|name| of_source(settings, name).any(|s| default_mode(s) == Some(mode)));
    if !folder && !(mode == "auto" && user != Some("auto")) {
        return None;
    }
    if user == Some(mode) {
        return None;
    }
    let wider = |user: &str| match (rank(user), rank(mode)) {
        (Some(user), Some(mode)) => user > mode,
        _ => false,
    };
    let target = user
        .filter(|user| rank(user).is_some() && *user != "bypassPermissions" && !wider(user))
        .unwrap_or("default");
    (target != mode).then_some(target)
}

impl Session {
    pub(super) fn start(&mut self, step: &mut Step) {
        self.initialize(step, Pending::Start);
    }

    /// The first of the two sets the guard.
    fn initialize(&mut self, step: &mut Step, pending: Pending) {
        let first = matches!(pending, Pending::Start);
        let hooks = first.then(guard::hooks);
        let request = json!({"subtype": "initialize", "hooks": hooks});
        self.opening_ask(step, pending, request);
    }

    fn opening_ask(&mut self, step: &mut Step, pending: Pending, request: Value) {
        let kind = WriteKind::Protocol {
            again: String::new(),
        };
        self.ask(step, pending, kind, request);
    }

    /// Makes commands and web reads in plan mode ask, instead of the tool's own safety check.
    fn ask_in_plan(&mut self, step: &mut Step) {
        let request = json!({
            "subtype": "apply_flag_settings",
            "settings": {"useAutoModeDuringPlan": false},
        });
        self.opening_ask(step, Pending::Asks, request);
    }

    pub(super) fn opening(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Option<&str>, String>,
    ) {
        let body = match reply {
            Ok(body) => body.unwrap_or("{}"),
            Err(error) => {
                let failure = match pending {
                    Pending::Model | Pending::Mode(_) => OpenFailure::OtherSettings,
                    _ => OpenFailure::Tool {
                        message: message(&error),
                    },
                };
                return self.fail(step, failure);
            }
        };
        match pending {
            Pending::Start => return self.started(step, read(body)),
            Pending::Check => {
                let answer: wire::Initialized = read(body);
                self.remember(&answer);
                self.0.mode = answer.current_permission_mode;
                self.heard_mode();
                self.0.work = crons(answer.work_in_flight);
            }
            Pending::Settings => {
                self.0.folder_digest = Some(wire::folder_digest(body));
                self.0.settings = Some(read(body));
            }
            Pending::Asks => self.0.asked_plan = true,
            Pending::Model => {
                let answer: wire::ModelSet = read(body);
                if let (Some(sent), Some(resolved)) = (passed_model(&self.0.open), &answer.model) {
                    self.0.named = Some((sent.to_owned(), resolved.clone()));
                }
                self.0.model = answer.model;
            }
            Pending::Mode(sent) => {
                let answer: wire::ModeSet = read(body);
                if answer.mode.as_ref() != Some(&sent) {
                    return self.fail(step, OpenFailure::OtherSettings);
                }
                self.0.mode = answer.mode;
                self.heard_mode();
            }
            // The lines of a `Set` are not answered here.
            _ => {}
        }
        if !self.0.pending.is_empty() {
            return;
        }
        if !self.0.checked {
            self.0.checked = true;
            self.check(step);
            if self.0.phase != Phase::Opening || !self.0.pending.is_empty() {
                return;
            }
        }
        self.opened(step);
    }

    fn started(&mut self, step: &mut Step, answer: wire::Initialized) {
        if let Err(failure) = judge(&answer) {
            return self.fail(step, failure);
        }
        self.0.version = answer.claude_code_version.as_deref().map(short_id);
        self.remember(&answer);
        // The first answer has no conversation id; the first line after the second one has it.
        self.initialize(step, Pending::Check);
        self.opening_ask(step, Pending::Settings, json!({"subtype": "get_settings"}));
        if self.0.open.settings.permission.is_some() {
            self.ask_in_plan(step);
        }
    }

    fn remember(&mut self, answer: &wire::Initialized) {
        if let Some(models) = &answer.models {
            self.0.models = models.clone();
        }
        if let Some(listed) = &answer.commands {
            self.0.commands = commands(listed);
        }
    }

    /// The folder's settings, then the model and the rights; what does not hold is set.
    fn check(&mut self, step: &mut Step) {
        let settings = self.0.settings.clone().unwrap_or_default();
        let unseen = self.unseen(&settings);
        if !unseen.is_empty() {
            return self.fail(step, OpenFailure::FolderFiles { files: unseen });
        }
        let applied = settings.applied.clone().unwrap_or_default();
        self.0.model = applied.model;
        let chosen = self.0.open.settings.permission.clone();
        if chosen.is_none() && !user_set_plan_checks(&settings) {
            self.ask_in_plan(step);
        }
        if let Some(model) = passed_model(&self.0.open).map(str::to_owned) {
            let applied = self.0.model.as_deref();
            let holds =
                applied.is_some_and(|applied| model == applied || self.resolves(&model, applied));
            if !holds {
                let request = json!({"subtype": "set_model", "model": model});
                self.opening_ask(step, Pending::Model, request);
            }
        }
        let mode = self.0.mode.as_deref();
        let wanted = match &chosen {
            Some(chosen) => {
                let narrower = match (mode.and_then(rank), rank(chosen)) {
                    (Some(mode), Some(chosen)) => mode < chosen,
                    _ => false,
                };
                (mode != Some(chosen) && !narrower).then(|| chosen.clone())
            }
            None => mode
                .and_then(|mode| narrowed(mode, &settings))
                .map(str::to_owned),
        };
        let Some(wanted) = wanted else {
            return;
        };
        // The tool goes back to the mode from before the plan when the plan is approved.
        if wanted == "plan" {
            self.set_mode(step, "default".into());
        }
        self.set_mode(step, wanted);
    }

    fn set_mode(&mut self, step: &mut Step, mode: String) {
        let request = json!({"subtype": "set_permission_mode", "mode": mode});
        self.opening_ask(step, Pending::Mode(mode), request);
    }

    /// Settings files of the folder the tool has read and the user was not shown.
    fn unseen(&mut self, settings: &Settings) -> Vec<PathBuf> {
        let open = &self.0.open;
        let shown: &[PathBuf] = match open.trust {
            FolderSettings::Use => &open.shown,
            FolderSettings::Without | FolderSettings::NotAsked => &[],
        };
        let has = |name: &str| {
            let mut sources = settings.sources.iter().flatten();
            sources.any(|source| source.source.as_deref() == Some(name))
        };
        let (project, local) = (has("projectSettings"), has("localSettings"));
        // Where Devbox and the tool may follow a link differently, or a `.git` file is unclear,
        // that is listed in place of the file behind it.
        let folder = open.folder.join(".claude");
        let project_shown = shown
            .iter()
            .any(|file| *file == folder.join("settings.json") || *file == folder);
        let local_shown = shown.iter().any(|file| {
            file.ends_with(".claude/settings.local.json")
                || file.ends_with(".claude")
                || file.ends_with(".git")
        });
        let mut unseen = Vec::new();
        if project && !project_shown {
            unseen.push(folder.join("settings.json"));
        }
        if local && !local_shown {
            unseen.push(folder.join("settings.local.json"));
        }
        self.0.project_settings = project;
        self.0.local_settings = local;
        unseen
    }

    /// Whether the list says that `value` stands for `resolved`.
    fn resolves(&self, value: &str, resolved: &str) -> bool {
        self.0.models.iter().any(|model| {
            model.value.as_deref() == Some(value)
                && model.resolved_model.as_deref() == Some(resolved)
        })
    }

    /// The name the user knows a model by.
    pub(super) fn name_of(&self, resolved: &str) -> String {
        // "default" is our word for "the tool's own", not the name of a model.
        if let Some((sent, named)) = &self.0.named
            && named == resolved
            && sent != "default"
        {
            return sent.clone();
        }
        if let Some(passed) = passed_model(&self.0.open)
            && passed != "default"
            && (passed == resolved || self.resolves(passed, resolved))
        {
            return passed.to_owned();
        }
        let listed = self.0.models.iter().find(|model| {
            model.value.as_deref() != Some("default")
                && model.resolved_model.as_deref() == Some(resolved)
        });
        let value = listed.and_then(|model| model.value.clone());
        value.unwrap_or_else(|| message(resolved))
    }

    fn opened(&mut self, step: &mut Step) {
        self.0.phase = Phase::Opened;
        self.opened_in_plan();
        self.0.stderr = String::new();
        let applied = self.0.settings.take().and_then(|settings| settings.applied);
        let effort = applied.and_then(|applied| applied.effort);
        let mode = self.0.mode.clone().unwrap_or_default();
        step.events.push(Event::Opened {
            conversation: self.conversation().to_owned(),
            version: self.0.version.clone(),
            replaced: false,
        });
        step.events.push(Event::Models(listed(&self.0.models)));
        step.events.push(Event::Commands(self.0.commands.clone()));
        step.events.push(Event::Reported(ReportedSettings {
            model: self.0.model.as_deref().map(|model| self.name_of(model)),
            // An empty text, or the daemon would keep the value of the model before.
            effort: Some(message(effort.as_deref().unwrap_or_default())),
            permission: Some(permission(&mode)),
        }));
        if let Some(chosen) = &self.0.open.settings.effort
            && effort.as_ref() != Some(chosen)
        {
            let text = effort_text(chosen, effort.as_deref());
            self.notice(step, NoticeLevel::Info, NoticeCode::Tool, &text);
        }
        step.events.push(Event::Work(self.0.work.take()));
        for instruction in std::mem::take(&mut self.0.open.unsettled) {
            step.events.push(Event::Accepted { instruction });
        }
    }
}

/// What the tool's word for its permission mode says.
pub(super) fn permission(mode: &str) -> ReportedPermission {
    let mut detail = clean(mode);
    cut_end(&mut detail, 256);
    ReportedPermission {
        value: rank(mode).map(|_| mode.to_owned()),
        detail,
    }
}

fn read<T: Default + serde::de::DeserializeOwned>(body: &str) -> T {
    serde_json::from_str(body).unwrap_or_default()
}
