mod saved;

use super::Pi;
use crate::adapter::rpc::Record;
use crate::adapter::rpc::replay::{Play, Replay, default_open, replay};
use crate::adapter::tests::check_contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) const FRESH: &str = "a1111111-2222-4333-8444-555555555555";
const STORED: &str = "b1111111-2222-4333-8444-555555555555";

pub(super) fn open() -> Open {
    Open {
        generation: 1,
        folder: PathBuf::from("/w"),
        fresh: FRESH.into(),
        client: "0.0.0".into(),
        ..Open::default()
    }
}

fn stored(open: &mut Open, file: &str, folder: &str, used: bool) -> String {
    let record = Record {
        id: STORED.into(),
        file: file.into(),
        folder: folder.into(),
    };
    let id = serde_json::to_string(&record).expect("a record");
    open.conversation = Some(Conversation {
        id: id.clone(),
        used,
    });
    id
}

/// An adapter fed by hand, its trace checked when asked.
pub(super) struct Drive {
    pub(super) delay_check: bool,
    pub(super) adapter: Box<dyn Adapter>,
    pub(super) trace: Vec<(Input<'static>, Step)>,
}

impl Drive {
    pub(super) fn new(open: Open) -> Self {
        let mut drive = Self {
            adapter: Pi.open(open),
            trace: Vec::new(),
            delay_check: false,
        };
        drive.step(Input::Started);
        drive
    }

    pub(super) fn step(&mut self, input: Input<'static>) -> Step {
        let step = self.adapter.step(input.clone());
        self.trace.push((input, step.clone()));
        if self.delay_check {
            step
        } else {
            crate::adapter::rpc::replay::checked(self.adapter.as_mut(), &mut self.trace, step)
        }
    }

    pub(super) fn line(&mut self, stream: Stream, line: impl ToString) -> Step {
        let bytes = line.to_string().into_bytes().leak();
        self.step(Input::Line { stream, bytes })
    }

    pub(super) fn told(&mut self, data: Value) -> Step {
        let line = json!({"type": "response", "id": "d1", "command": "get_state",
            "success": true, "data": data});
        self.line(Stream::Out, line)
    }

    /// The rules of what is still owed, which a tool that ended is let off.
    pub(super) fn owes_nothing(&self) {
        check_contract(&self.trace).expect("nothing owed");
    }

    pub(super) fn end(&mut self) -> Step {
        let step = self.step(Input::Ended {
            code: Some(0),
            signal: None,
        });
        check_contract(&self.trace).expect("a contract");
        step
    }
}

pub(super) fn state(id: &str, file: &str, messages: u64) -> Value {
    json!({
        "model": {"provider": "mock", "id": "mock-a"}, "thinkingLevel": "medium",
        "sessionId": id, "sessionFile": file, "messageCount": messages,
    })
}

fn failed(step: &Step) -> &OpenFailure {
    match step.events.as_slice() {
        [Event::OpenFailed(failure)] => failure,
        other => panic!("{other:?}"),
    }
}

fn opened(step: &Step) -> &str {
    match step.events.first() {
        Some(Event::Opened { conversation, .. }) => conversation,
        other => panic!("{other:?}"),
    }
}

fn tool_said(message: &str) -> OpenFailure {
    OpenFailure::Tool {
        message: message.into(),
    }
}

/// The events this task is about; later tasks add turns around them.
fn chosen(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                Event::Opened { .. }
                    | Event::OpenFailed(_)
                    | Event::Reported(_)
                    | Event::SettingRefused { .. }
                    | Event::Models(_)
                    | Event::Commands(_)
                    | Event::Tokens(_)
                    | Event::Context { .. }
            )
        })
        .cloned()
        .collect()
}

fn run(name: &str, from: usize, change: impl FnOnce(&mut Open)) -> Replay {
    let mut open = default_open(Family::Pi, name, from);
    change(&mut open);
    let play = Play {
        from,
        open: Some(open),
        ..Play::default()
    };
    replay(Family::Pi, name, &play)
}

fn settings(model: &str, effort: &str, unasked: bool) -> Event {
    Event::Reported(ReportedSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: unasked.then(|| ReportedPermission {
            value: Some("unasked".into()),
            detail: "Pi에 승인 기능 없음".into(),
        }),
    })
}

fn opened_record(replay: &Replay, line: usize) -> Record {
    match replay.at(line).first() {
        Some(Event::Opened {
            conversation,
            version: None,
            replaced: false,
        }) => serde_json::from_str(conversation).expect("a record"),
        other => panic!("line {line}: {other:?}"),
    }
}

fn refusal(key: SettingKey, message: &str) -> Event {
    Event::SettingRefused {
        key,
        message: message.into(),
    }
}

/// The id the recorded conversation had, for a test to store it.
fn recorded_id(open: &Open) -> String {
    match &open.conversation {
        Some(conversation) => {
            serde_json::from_str::<Record>(&conversation.id)
                .expect("a record")
                .id
        }
        None => open.fresh.clone(),
    }
}

fn models_run() {
    let replay = run("model", 1, |_| {});
    let efforts: Vec<String> = ["off", "minimal", "low", "medium", "high"]
        .map(Into::into)
        .into();
    let model = |name: &str, is_default| ChatModel {
        value: format!("mock/{name}"),
        label: name.into(),
        efforts: efforts.clone(),
        default_effort: None,
        is_default,
    };
    let bad = "이 모델에서 쓸 수 없는 추론 수준입니다: bogus";
    let expected = [
        (
            5,
            vec![Event::Models(vec![
                model("mock-a", true),
                model("mock-b", false),
            ])],
        ),
        (25, vec![settings("mock/mock-b", "medium", false)]),
        (27, vec![settings("mock/mock-b", "low", false)]),
        (
            46,
            vec![refusal(SettingKey::Model, "Model not found: mock/nope")],
        ),
        (
            48,
            vec![refusal(SettingKey::Model, "Model not found: nope/mock-a")],
        ),
        (51, vec![refusal(SettingKey::Effort, bad)]),
        (53, vec![settings("mock/mock-b", "off", false)]),
        (82, vec![settings("mock/mock-a", "off", false)]),
        (84, vec![settings("mock/mock-a", "high", false)]),
    ];
    // The first row is all there is of these events.
    let told: Vec<(usize, Vec<Event>)> = replay
        .events
        .iter()
        .map(|(line, events)| (*line, chosen(events)))
        .filter(|(line, events)| *line != 3 && !events.is_empty())
        .collect();
    assert_eq!(told, expected);
    opened_record(&replay, 3);
    assert_eq!(
        chosen(replay.at(3))[1..],
        [settings("mock/mock-a", "medium", true)]
    );
    // The earlier value is put back.
    assert!(replay.writes.iter().any(|(at, line)| {
        *at == 51 && line["type"] == "set_thinking_level" && line["level"] == "low"
    }));
}

#[test]
fn each_run_opens_as_recorded() {
    models_run();

    let first = opened_record(&run("named", 1, |_| {}), 3);
    let second = opened_record(&run("named", 6, |_| {}), 8);
    assert_eq!(first.id, second.id);
    assert_ne!(first.file, second.file);
    let third = run("named", 29, |_| {});
    assert_eq!(
        chosen(third.at(31))[1],
        settings("mock/mock-b", "low", true)
    );

    let unused = run("named", 34, |open| {
        let id = recorded_id(open);
        stored(open, "/fixture/1/gone.jsonl", "/fixture/1/a/b/work", false);
        let record = open.conversation.as_mut().expect("stored");
        record.id = record.id.replace(STORED, &id);
    });
    assert_eq!(opened_record(&unused, 36).id, FRESH);

    let flags = run("named_flags", 22, |_| {});
    let said = "Error: --session-id cannot be combined with --continue";
    assert_eq!(flags.at(24), [Event::OpenFailed(tool_said(said))]);
    let unkept = run("named_flags", 32, |_| {});
    let said =
        "Pi가 대화를 저장하지 않아 다시 열 수 없습니다. 프로필 명령에서 --no-session을 빼세요.";
    assert_eq!(unkept.at(34), [Event::OpenFailed(tool_said(said))]);

    let noted = run("start_note", 1, |open| {
        open.fresh = recorded_id(open);
        open.conversation = None;
    });
    opened_record(&noted, 5);

    // Pi answers with a new id where the file is gone, so the emptiness has to be seen first.
    let gone = run("sess_create", 77, |open| {
        stored(open, "/fixture/1/nope.jsonl", "/fixture/1/a/b/work", true);
        open.tokens = Some(TokenCount {
            output: 1,
            ..TokenCount::default()
        });
    });
    assert_eq!(gone.at(79), [Event::OpenFailed(OpenFailure::Gone)]);

    let other = run("sess_restore", 38, |open| {
        open.reported.model = Some("mock/mock-b".into());
    });
    assert_eq!(
        other.at(40),
        [Event::OpenFailed(OpenFailure::OtherSettings)]
    );
    let chosen_again = run("sess_restore", 38, |open| {
        open.reported.model = Some("mock/mock-b".into());
        open.settings.model = Some("mock/mock-a".into());
    });
    assert!(matches!(
        chosen_again.at(40).first(),
        Some(Event::Opened { .. })
    ));

    let nologin = run("nologin", 1, |_| {});
    assert_eq!(nologin.at(3), [Event::OpenFailed(OpenFailure::SignIn)]);

    let unknown = run("nomodel", 6, |open| {
        open.settings.model = Some("nope/x".into())
    });
    let said = "Error: Model \"nope/x\" not found. Use --list-models to see available models.";
    assert_eq!(unknown.at(8), [Event::OpenFailed(tool_said(said))]);
    let short = run("nomodel", 11, |open| {
        open.settings.model = Some("mock-b".into())
    });
    opened_record(&short, 13);
    assert_eq!(
        chosen(short.at(13))[1],
        settings("mock/mock-b", "medium", true)
    );
    let lowered = run("nomodel", 21, |open| {
        open.settings.model = Some("mock/mock-b".into());
        open.settings.effort = Some("xhigh".into());
    });
    opened_record(&lowered, 23);
    assert_eq!(
        chosen(lowered.at(23))[1],
        settings("mock/mock-b", "high", true)
    );

    let asked = run("ext_start", 1, |_| {});
    let said = "확장이 시작하면서 질문을 해 Pi가 끝났습니다. 그 확장을 끄고 다시 여세요.";
    assert_eq!(chosen(asked.at(5)), [Event::OpenFailed(tool_said(said))]);
    let written: Vec<&Value> = asked.writes.iter().map(|(_, line)| &line["type"]).collect();
    assert_eq!(written, ["get_state"]);

    let planted = run("trust_default", 1, |_| {});
    assert!(matches!(
        chosen(planted.at(4)).as_slice(),
        [Event::OpenFailed(OpenFailure::Tool { .. })]
    ));

    let commands = run("commands", 1, |_| {});
    let [Event::Commands(told)] = &chosen(commands.at(5))[..] else {
        panic!("{:?}", commands.at(5));
    };
    let names: Vec<&str> = told.iter().map(|command| command.name.as_str()).collect();
    assert_eq!(
        names,
        ["late", "llama", "mcp", "my-prompt", "skill:first-skill"]
    );

    let stats = run("stats", 56, |_| {});
    opened_record(&stats, 58);
    assert_eq!(
        chosen(stats.at(60)),
        [
            Event::Tokens(TokenCount {
                input: 3000,
                output: 120,
                cache_read: 0,
                cache_write: 0
            }),
            Event::Context {
                used: Some(1040),
                size: Some(32000)
            }
        ]
    );
}

#[test]
fn the_arguments_name_the_conversation() {
    let new = ["--mode", "rpc", "--no-approve", "--session-id", FRESH];
    let mut given = open();
    assert_eq!(Pi.arguments(&given), new);
    given.trust = FolderSettings::Use;
    assert_eq!(Pi.arguments(&given)[2], "--approve");

    let mut given = open();
    stored(&mut given, "/sessions/s.jsonl", "/w", false);
    assert_eq!(Pi.arguments(&given)[3..], ["--session-id", STORED]);

    stored(&mut given, "/sessions/s.jsonl", "/w", true);
    given.reported.model = Some("mock/mock-b".into());
    given.reported.effort = Some("low".into());
    assert_eq!(
        Pi.arguments(&given),
        [
            "--mode",
            "rpc",
            "--no-approve",
            "--session",
            "/sessions/s.jsonl",
            "--model",
            "mock/mock-b",
            "--thinking",
            "low"
        ]
    );

    let mut given = open();
    given.conversation = Some(Conversation {
        id: "unreadable".into(),
        used: true,
    });
    assert_eq!(Pi.arguments(&given), new);
    let mut drive = Drive::new(given);
    let (_, step) = &drive.trace[0];
    assert_eq!(*failed(step), OpenFailure::Gone);
    assert!(step.writes.is_empty());
    assert!(drive.end().events.is_empty());
}

#[test]
fn a_conversation_of_another_folder_is_not_opened() {
    for used in [true, false] {
        let mut given = open();
        stored(&mut given, "/old/s.jsonl", "/old\u{202e}", used);
        let arguments = Pi.arguments(&given);
        assert_eq!(arguments[3..], ["--session-id", FRESH]);
        assert!(!arguments.iter().any(|a| a == STORED || a.contains("/old")));
        let drive = Drive::new(given);
        let (_, step) = &drive.trace[0];
        assert!(step.writes.is_empty());
        let said = "이 대화는 다른 폴더(/old\\u{202e})에서 시작해 여기서 다시 열 수 없습니다. 그 폴더에서 터미널을 열어 이어 가세요.";
        assert_eq!(*failed(step), tool_said(said));
    }
}

#[test]
fn another_conversation_is_not_taken() {
    let step = Drive::new(open()).told(state(STORED, "/sessions/s.jsonl", 0));
    assert_eq!(*failed(&step), OpenFailure::OtherConversation);
    let mut given = open();
    stored(&mut given, "/sessions/s.jsonl", "/w", true);
    let step = Drive::new(given).told(state(FRESH, "/sessions/s.jsonl", 2));
    assert_eq!(*failed(&step), OpenFailure::OtherConversation);
}

#[test]
fn what_is_stored_can_be_opened_again() {
    let mut given = open();
    let id = stored(&mut given, "/sessions/s.jsonl", "/w", true);
    let step = Drive::new(given).told(state(STORED, "/sessions/moved.jsonl", 2));
    assert_eq!(opened(&step), id);

    let record = |file: &str| {
        let record = Record {
            id: FRESH.into(),
            file: file.into(),
            folder: "/w".into(),
        };
        serde_json::to_string(&record).expect("a record")
    };
    let long = |bytes: usize| {
        let n = bytes - record("/").len();
        format!(
            "/{}{}",
            "a".repeat(n % 101),
            format!("/{}", "a".repeat(100)).repeat(n / 101)
        )
    };
    assert_eq!(record(&long(1024)).len(), 1024);
    let step = Drive::new(open()).told(state(FRESH, &long(1024), 0));
    assert_eq!(opened(&step), record(&long(1024)));
    let step = Drive::new(open()).told(state(FRESH, &long(1025), 0));
    let said =
        "대화 파일의 경로가 너무 길어 다시 열 수 없습니다. 경로가 더 짧은 폴더에서 시작하세요.";
    assert_eq!(*failed(&step), tool_said(said));
}

#[test]
fn a_warning_of_ours_is_not_the_reason() {
    let mut drive = Drive::new(open());
    drive.line(
        Stream::Err,
        format!("Warning: No project session found with id '{FRESH}'; creating a new session with that id."),
    );
    drive.line(Stream::Err, "Error: x");
    let step = drive.end();
    assert_eq!(*failed(&step), tool_said("Error: x"));
}

#[test]
fn a_dialog_with_a_time_does_not_stop_the_opening() {
    let mut drive = Drive::new(open());
    let asked = drive.line(
        Stream::Out,
        json!({"type": "extension_ui_request", "id": "u1", "method": "confirm",
            "title": "Start?", "timeout": 3000}),
    );
    // Nothing is written: only the user is told that it went unanswered.
    assert_eq!(asked.writes, []);
    assert!(matches!(asked.events[..], [Event::Item(_)]), "{asked:?}");
    let step = drive.told(state(FRESH, "/sessions/s.jsonl", 0));
    opened(&step);
    let lines = step
        .writes
        .iter()
        .map(|write| serde_json::from_slice::<Value>(&write.bytes).expect("JSON")["type"].clone());
    assert_eq!(
        lines.collect::<Vec<_>>(),
        ["get_available_models", "get_commands", "get_session_stats"]
    );
}

#[test]
fn pi_tells_what_it_can_do() {
    use Support::{No, Unknown, Yes};
    use SupportItem::*;
    assert_eq!(
        Pi.support(),
        [
            (Approval, No),
            (Question, Yes),
            (Interrupt, Yes),
            (Steer, Yes),
            (Resume, Yes),
            (History, No),
            (Commands, Yes),
            (Context, Yes),
            (Compact, Yes),
            (Work, No),
            (Delegation, Unknown),
        ]
    );
    let features = Pi.features();
    assert!(features.steer && features.compact && features.slash_text && !features.work);
    assert_eq!(Pi.resume_proven(), None);
    assert_eq!(super::PI_MIN_VERSION, "1.10.0");
    assert_eq!(serde_json::to_value(Family::Pi).expect("JSON"), "pi");
    let only = [PermissionChoice {
        value: "unasked".into(),
        label: "묻지 않고 실행".into(),
        note: "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다."
            .into(),
    }];
    for trust in [
        FolderSettings::Use,
        FolderSettings::Without,
        FolderSettings::NotAsked,
    ] {
        assert_eq!(Pi.permissions(trust, &[], "pi --approve"), only);
    }
    assert_eq!(Pi.applies(SettingKey::Model, None), Applies::ByItself);
    assert_eq!(Pi.applies(SettingKey::Effort, None), Applies::ByItself);
    assert_eq!(Pi.applies(SettingKey::Permission, None), Applies::Reopen);
}

#[test]
fn an_instruction_that_was_not_confirmed_stays_so() {
    let mut given = open();
    given.unsettled = vec!["i1".into()];
    let expected = Open {
        unsettled: Vec::new(),
        ..given.clone()
    };
    let var = |_: &str| None;
    let place = Place {
        folder: Path::new("/w"),
        home: Path::new("/home"),
        var: &var,
        command: "pi",
    };
    let mut recalled = given.clone();
    Pi.recall(&mut recalled, &place).expect("recalled");
    assert_eq!(recalled, expected);

    // Also when it was not emptied: Pi cannot be asked about it.
    let step = Drive::new(given).told(state(FRESH, "/sessions/s.jsonl", 0));
    opened(&step);
    let accepted = |event: &Event| matches!(event, Event::Accepted { .. });
    assert!(!step.events.iter().any(accepted));
}

#[test]
fn review_declining_settings_rejects_a_session_inside_the_checkout() {
    let mut given = open();
    given.trust = FolderSettings::Without;
    assert!(Pi.arguments(&given).contains(&"--no-approve".into()));
    let mut drive = Drive::new(given);
    let step = drive.told(state(FRESH, "planted-sessions/chat.jsonl", 0));
    assert!(matches!(failed(&step), OpenFailure::Tool { .. }));
}
