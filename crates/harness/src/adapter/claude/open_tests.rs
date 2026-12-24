//! How a conversation is opened, on recorded traces and on lines made by hand.

use super::open::effort_text;
use super::replay::{Play, Replay, out, replay, trace, traces_folder, written};
use super::{CLAUDE_MIN_VERSION, Claude};
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;

mod rights;
mod saved;

pub(super) const ID: &str = "11111111-2222-4333-8444-555555555555";

/// An adapter driven by hand. Its writes are confirmed at once.
pub(super) struct Drive {
    pub adapter: Box<dyn Adapter>,
    contract: Contract,
    /// Everything written, in order.
    pub sent: Vec<Value>,
    pub events: Vec<Event>,
    /// Requests already answered.
    answered: Vec<String>,
}

pub(super) fn open_of(folder: &str) -> Open {
    Open {
        generation: 1,
        folder: PathBuf::from(folder),
        fresh: ID.into(),
        trust: FolderSettings::NotAsked,
        client: "1.2.3".into(),
        ..Open::default()
    }
}

/// An `initialize` answer with `default`, `opus` and `sonnet`.
pub(super) fn initialized() -> Value {
    json!({
        "claude_code_version": "2.1.357",
        "current_permission_mode": "default",
        "account": {"tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY",
            "apiProvider": "firstParty"},
        "models": [
            {"value": "default", "resolvedModel": "claude-opus-5-6"},
            {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus"},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6"},
        ],
        "commands": [{"name": "compact", "description": "d"}],
        "work_in_flight": {"session_cron_list": []},
    })
}

pub(super) fn settings() -> Value {
    json!({
        "applied": {"model": "claude-opus-5-6", "effort": "medium"},
        "effective": {},
        "sources": [],
    })
}

impl Drive {
    pub fn new(open: Open) -> Self {
        let mut drive = Self {
            adapter: Claude.open(open),
            contract: Contract::default(),
            sent: Vec::new(),
            events: Vec::new(),
            answered: Vec::new(),
        };
        drive.input(Input::Started);
        drive
    }

    /// One step, held to the contract and the shape of its lines; its writes are confirmed.
    pub fn input(&mut self, input: Input<'_>) -> Step {
        let step = self.unconfirmed(input.clone());
        if !matches!(input, Input::Wrote(_) | Input::NotWritten(_)) {
            let mut unconfirmed: VecDeque<u64> = step.writes.iter().map(|w| w.id).collect();
            while let Some(id) = unconfirmed.pop_front() {
                self.unconfirmed(Input::Wrote(id));
            }
        }
        step
    }

    pub fn unconfirmed(&mut self, input: Input<'_>) -> Step {
        let step = self.adapter.step(input.clone());
        self.contract.see(&input, &step).expect("the contract");
        self.sent.extend(written(&step));
        self.events.extend(step.events.clone());
        step
    }

    pub fn line(&mut self, line: &Value) -> Step {
        self.input(out(line.to_string().as_bytes()))
    }

    pub fn command(&mut self, command: Command) -> Step {
        self.input(Input::Do(command))
    }

    /// The oldest request of `subtype` without an answer.
    fn open_request(&mut self, subtype: &str) -> String {
        let id = self
            .sent
            .iter()
            .filter(|line| line["request"]["subtype"] == subtype)
            .filter_map(|line| line["request_id"].as_str())
            .find(|id| !self.answered.iter().any(|done| done == id));
        let id = id.unwrap_or_else(|| panic!("no open {subtype} in {:?}", self.sent));
        self.answered.push(id.into());
        id.into()
    }

    pub fn reply(&mut self, subtype: &str, body: Value) -> Step {
        let id = self.open_request(subtype);
        self.line(&json!({"type": "control_response",
            "response": {"subtype": "success", "request_id": id, "response": body}}))
    }

    pub fn error(&mut self, subtype: &str, error: &str) -> Step {
        let id = self.open_request(subtype);
        self.line(&json!({"type": "control_response",
            "response": {"subtype": "error", "request_id": id, "error": error}}))
    }

    /// Answers the first three questions.
    pub fn questions(&mut self, first: Value, settings: Value) -> Step {
        self.reply("initialize", first.clone());
        self.reply("initialize", first);
        self.reply("get_settings", settings)
    }

    /// Answers until the tool is open; `default` for what is asked beyond the defaults.
    pub fn opened(open: Open) -> Self {
        Self::opened_with(open, initialized(), settings())
    }

    pub fn opened_with(open: Open, first: Value, settings: Value) -> Self {
        let chosen = open.settings.permission.is_some();
        let mut drive = Self::new(open);
        drive.questions(first, settings);
        if chosen || drive.asked_in_plan() {
            drive.reply("apply_flag_settings", json!({}));
        }
        assert!(drive.is_open(), "{:?}", drive.events);
        drive
    }

    fn asked_in_plan(&self) -> bool {
        let asks = |line: &Value| !line["request"]["settings"]["useAutoModeDuringPlan"].is_null();
        self.sent.iter().any(asks)
    }

    /// The requests written so far, without their envelopes.
    pub fn requests(&self) -> Vec<Value> {
        self.sent
            .iter()
            .map(|line| line["request"].clone())
            .collect()
    }

    pub fn is_open(&self) -> bool {
        (self.events.iter()).any(|event| matches!(event, Event::Opened { .. }))
    }

    pub fn failure(&self) -> Option<&OpenFailure> {
        self.events.iter().find_map(|event| match event {
            Event::OpenFailed(failure) => Some(failure),
            _ => None,
        })
    }

    pub fn reported(&self) -> &ReportedSettings {
        let mut said = self.events.iter().rev().filter_map(|event| match event {
            Event::Reported(said) => Some(said),
            _ => None,
        });
        said.next().expect("a Reported")
    }
}

pub(super) fn reported(model: &str, effort: &str, mode: &str) -> Event {
    Event::Reported(ReportedSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: Some(ReportedPermission {
            value: Some(mode.into()),
            detail: mode.into(),
        }),
    })
}

fn opened_event(version: &str) -> Event {
    Event::Opened {
        conversation: ID.into(),
        version: Some(version.into()),
        replaced: false,
    }
}

fn model_values(event: &Event) -> Vec<&str> {
    match event {
        Event::Models(models) => models.iter().map(|m| m.value.as_str()).collect(),
        other => panic!("not Models: {other:?}"),
    }
}

fn command_names(event: &Event) -> Vec<&str> {
    match event {
        Event::Commands(commands) => commands.iter().map(|c| c.name.as_str()).collect(),
        other => panic!("not Commands: {other:?}"),
    }
}

/// The events of an opening with one model and the command `compact`.
fn assert_opened(replay: &Replay, line: usize, mode: &str) {
    let events = replay.at(line);
    assert_eq!(events.len(), 5, "{events:?}");
    assert_eq!(events[0], opened_event("2.1.357"));
    assert_eq!(model_values(&events[1]), ["opus"]);
    assert_eq!(command_names(&events[2]), ["compact"]);
    assert_eq!(events[3], reported("opus", "medium", mode));
    assert_eq!(events[4], Event::Work(Some(Vec::new())));
}

#[test]
fn the_recorded_openings() {
    let play = Play::default();
    assert_opened(&replay("e36_order", None, &play), 8, "default");
    assert_opened(&replay("e1_ids", Some("again"), &play), 39, "default");
    assert_opened(&replay("e69_plan_asks", None, &play), 10, "plan");

    let no_login = replay("e12_no_login", None, &play);
    assert_eq!(no_login.at(3), [Event::OpenFailed(OpenFailure::SignIn)]);
    assert_eq!(no_login.writes.len(), 1);

    for (run, line) in [("used", 30), ("used_results", 35)] {
        let message = format!("Error: Session ID {ID} is already in use.");
        let failed = Event::OpenFailed(OpenFailure::Tool { message });
        let replayed = replay("e1_same_id_twice", Some(run), &play);
        assert_eq!(replayed.all().collect::<Vec<_>>(), [&failed], "{run}");
        assert_eq!(replayed.at(line), [failed]);
    }
    let gone = replay("e1_same_id_twice", Some("gone"), &play);
    assert_eq!(gone.all().count(), 1);
    assert_eq!(gone.at(38), [Event::OpenFailed(OpenFailure::Gone)]);

    let list = replay("cmd_list", None, &play);
    let events = list.at(0);
    assert_eq!(
        model_values(&events[1]),
        ["opus", "fable", "sonnet", "haiku"]
    );
    let Event::Models(models) = &events[1] else {
        panic!("not Models");
    };
    let defaults: Vec<bool> = models.iter().map(|m| m.is_default).collect();
    assert_eq!(defaults, [true, false, false, false]);
    assert_eq!(command_names(&events[2]).len(), 37);

    let first = replay("e49_tool_default", Some("plain"), &play);
    assert_eq!(first.at(5)[0], opened_event("2.1.357"));
    assert_eq!(first.at(5)[3], reported("sonnet", "medium", "default"));
}

fn runs() -> Vec<(String, Option<String>)> {
    let mut names: Vec<String> = std::fs::read_dir(traces_folder())
        .expect("the traces")
        .filter_map(|entry| {
            let name = entry.expect("an entry").file_name().into_string().ok()?;
            name.strip_suffix(".jsonl").map(str::to_owned)
        })
        .collect();
    names.sort();
    let mut runs = Vec::new();
    for name in names {
        for line in trace(&name) {
            if !line["msg"]["spawn"].is_null() {
                runs.push((name.clone(), line["proc"].as_str().map(str::to_owned)));
            }
        }
    }
    runs
}

#[test]
fn every_trace_keeps_the_contract_and_reloads_the_same() {
    let noise: Vec<Vec<u8>> = [
        "null",
        "[]",
        "",
        "{\"type\":",
        "{\"type\":\"new\"}",
        "{\"type\":\"system\",\"subtype\":\"new\"}",
        "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"x\"}}",
    ]
    .map(|line| line.as_bytes().to_vec())
    .into();
    let runs = runs();
    assert_eq!(runs.len(), 90);
    for (name, run) in &runs {
        let run = run.as_deref();
        let plain = replay(name, run, &Play::default());
        for play in [
            Play {
                reload: true,
                ..Play::default()
            },
            Play {
                noise: &noise,
                ..Play::default()
            },
        ] {
            let other = replay(name, run, &play);
            assert_eq!(other.events, plain.events, "{name} {run:?}");
            assert_eq!(other.writes, plain.writes, "{name} {run:?}");
        }
    }
}

#[test]
fn a_conversation_is_opened_with_these_arguments() {
    const COMMON: [&str; 9] = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ];
    use FolderSettings::{NotAsked, Use, Without};
    let conversation = |used| {
        Some(Conversation {
            id: "c-1".into(),
            used,
        })
    };
    for (stored, last) in [
        (None, format!("--session-id={ID}")),
        (conversation(false), "--session-id=c-1".into()),
        (conversation(true), "--resume=c-1".into()),
    ] {
        for trust in [Use, Without, NotAsked] {
            let mut open = open_of("/w");
            open.conversation = stored.clone();
            open.trust = trust;
            let mut wanted: Vec<String> = COMMON.map(String::from).into();
            wanted.push(last.clone());
            if trust == Without {
                wanted.push("--setting-sources=user".into());
            }
            assert_eq!(Claude.arguments(&open), wanted);

            open.reported.model = Some("opus".into());
            let resumed = stored.as_ref().is_some_and(|c| c.used);
            let mut again = wanted.clone();
            if resumed {
                again.push("--model=opus".into());
            }
            assert_eq!(Claude.arguments(&open), again);

            open.settings = ChosenSettings {
                model: Some("-x".into()),
                effort: Some("high".into()),
                permission: Some("plan".into()),
            };
            wanted.extend(
                ["--model=-x", "--effort=high", "--permission-mode=plan"].map(String::from),
            );
            assert_eq!(Claude.arguments(&open), wanted);
        }
    }
}

fn command(id: &str) -> Command {
    Command::Instruct {
        id: id.into(),
        content: ChatContent::Text { text: "hi".into() },
        settings: ChosenSettings::default(),
    }
}

#[test]
fn nothing_is_sent_before_the_checks() {
    for chosen in [None, Some("default")] {
        let mut open = open_of("/w");
        open.settings.permission = chosen.map(str::to_owned);
        let mut drive = Drive::new(open.clone());
        assert_eq!(drive.command(command("early")), Step::default());
        drive.reply("initialize", initialized());
        let ids = |drive: &Drive| -> Vec<String> {
            let ids = drive.sent.iter().map(|line| line["request_id"].as_str());
            ids.map(|id| id.expect("an id").to_owned()).collect()
        };
        let sent = |drive: &Drive| -> Vec<String> {
            let requests = drive.requests();
            requests
                .iter()
                .map(|r| r["subtype"].as_str().expect("a subtype").to_owned())
                .collect()
        };
        drive.reply("initialize", initialized());
        drive.reply("get_settings", settings());
        assert_eq!(
            sent(&drive),
            [
                "initialize",
                "initialize",
                "get_settings",
                "apply_flag_settings"
            ]
        );
        assert_eq!(ids(&drive), ["g1-r1", "g1-r2", "g1-r3", "g1-r4"]);
        assert!(!drive.is_open());
        let step = drive.reply("apply_flag_settings", json!({}));
        assert!(matches!(step.events[0], Event::Opened { .. }));
        assert_eq!(drive.sent.len(), 4);

        // The answers of the second step the other way round.
        let mut other = Drive::new(open);
        other.reply("initialize", initialized());
        if chosen.is_some() {
            other.reply("apply_flag_settings", json!({}));
        }
        other.reply("get_settings", settings());
        other.reply("initialize", initialized());
        if chosen.is_none() {
            other.reply("apply_flag_settings", json!({}));
        }
        assert_eq!(other.sent, drive.sent);
        assert_eq!(other.events, drive.events);
    }

    let mut drive = Drive::new(open_of("/w"));
    drive.error("initialize", "no");
    let message = "no".into();
    assert_eq!(drive.failure(), Some(&OpenFailure::Tool { message }));
    assert_eq!(drive.command(command("late")), Step::default());
}

#[test]
fn a_version_without_the_answer_we_need_is_too_old() {
    assert_eq!(CLAUDE_MIN_VERSION, "2.1.357");
    for (version, too_old) in [
        (Some("2.1.356"), Some("2.1.356")),
        (None, Some("")),
        (Some("2.2.0-beta.1"), None),
        (Some("next"), None),
    ] {
        let mut answer = initialized();
        answer["claude_code_version"] = json!(version);
        let mut drive = Drive::new(open_of("/w"));
        drive.reply("initialize", answer);
        let failure = too_old.map(|version| OpenFailure::TooOld {
            version: version.into(),
        });
        assert_eq!(drive.failure(), failure.as_ref(), "{version:?}");
        let written = if too_old.is_some() { 1 } else { 3 };
        assert_eq!(drive.sent.len(), written, "{version:?}");
    }
}

#[test]
fn an_api_key_or_another_provider_counts_as_signed_in() {
    let account = |key: Option<&str>, provider: &str| json!({"tokenSource": "none", "apiKeySource": key, "apiProvider": provider});
    for (account, signed_out) in [
        (account(None, "firstParty"), true),
        (account(Some("ANTHROPIC_API_KEY"), "firstParty"), false),
        (account(None, "bedrock"), false),
        (Value::Null, false),
    ] {
        let mut answer = initialized();
        answer["account"] = account.clone();
        let mut drive = Drive::new(open_of("/w"));
        drive.reply("initialize", answer);
        let failure = signed_out.then_some(&OpenFailure::SignIn);
        assert_eq!(drive.failure(), failure, "{account}");
    }
}

#[test]
fn another_conversation_is_never_opened() {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", initialized());
    drive.reply("initialize", initialized());
    drive.line(
        &json!({"type": "system", "subtype": "background_tasks_changed",
        "tasks": [], "session_id": "other"}),
    );
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherConversation));
    let written = drive.sent.len();
    drive.reply("get_settings", settings());
    drive.line(&json!({"type": "result", "startup_failure_reason": "resume_target_not_found"}));
    assert_eq!(drive.command(command("i")), Step::default());
    assert_eq!(drive.sent.len(), written);
    assert_eq!(drive.events.len(), 1);
}

#[test]
fn the_end_of_the_standard_error_says_why_it_could_not_open() {
    let mut drive = Drive::new(open_of("/w"));
    for text in ["a".repeat(5000), "the reason".into()] {
        drive.input(Input::Line {
            stream: Stream::Err,
            bytes: text.as_bytes(),
        });
    }
    drive.input(Input::Ended {
        code: Some(1),
        signal: None,
    });
    let Some(OpenFailure::Tool { message }) = drive.failure() else {
        panic!("{:?}", drive.events);
    };
    assert!(message.len() <= 4 * 1024 && message.ends_with("the reason"));
}

#[test]
fn a_chosen_effort_is_told_in_these_words() {
    assert_eq!(
        effort_text("high", Some("low")),
        "고른 추론 수준 high이(가) 걸리지 않아 low(으)로 이어 갑니다. 환경 변수 \
         CLAUDE_CODE_EFFORT_LEVEL이나 Claude Code의 maxEffortLevel 설정이 정하고 있을 수 있습니다."
    );
    assert_eq!(
        effort_text("high", None),
        "이 모델은 추론 수준을 고를 수 없어 high 없이 이어 갑니다."
    );
}

#[test]
fn what_the_daemon_knows_of_claude_before_it_runs() {
    assert_eq!(
        serde_json::to_value(Family::Claude).expect("JSON"),
        "claude"
    );
    let claude = tool(Family::Claude);
    assert_eq!(
        claude.features(),
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
        }
    );
    let choices = claude.permissions(FolderSettings::Without, &[], "claude");
    let values: Vec<&str> = choices.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(
        values,
        ["plan", "default", "acceptEdits", "bypassPermissions"]
    );
    let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        ["계획만", "실행 전에 묻기", "파일 수정 허용", "모두 허용"]
    );
    use SettingKey::{Effort, Model, Permission};
    for (key, value, applies) in [
        (Model, None, Applies::ByItself),
        (Effort, Some("high"), Applies::ByItself),
        (Permission, Some("acceptEdits"), Applies::ByItself),
        (Permission, Some("bypassPermissions"), Applies::Reopen),
        (Permission, None, Applies::Reopen),
    ] {
        assert_eq!(claude.applies(key, value), applies, "{key:?} {value:?}");
    }
}
