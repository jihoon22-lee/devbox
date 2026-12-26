mod early;
mod recorded;
mod saved;

use super::Omp;
use crate::adapter::rpc::Record;
use crate::adapter::tests::check_contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

pub(super) const FRESH: &str = "a1111111-2222-4333-8444-555555555555";
pub(super) const STORED: &str = "b1111111-2222-4333-8444-555555555555";

pub(super) fn open() -> Open {
    Open {
        generation: 1,
        folder: "/w".into(),
        fresh: FRESH.into(),
        client: "0.0.0".into(),
        // No files in the folder.
        trust: FolderSettings::NotAsked,
        ..Open::default()
    }
}

pub(super) fn stored(open: &mut Open, id: &str, folder: &str, used: bool) -> String {
    let record = Record {
        id: id.into(),
        file: "/w/s.jsonl".into(),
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
            adapter: Omp.open(open),
            trace: Vec::new(),
            delay_check: false,
        };
        drive.step(Input::Started);
        drive
    }

    /// Past `ready`, so that `get_state` is asked.
    pub(super) fn ready(open: Open) -> Self {
        let mut drive = Self::new(open);
        drive.line(
            Stream::Out,
            json!({"type": "ready", "supportedProtocolVersions": [1, 2]}),
        );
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
        let line = json!({"type": "response", "id": "d2", "command": "get_state",
            "success": true, "data": data});
        self.line(Stream::Out, line)
    }

    pub(super) fn end(&mut self) -> Step {
        let step = self.step(Input::Ended {
            code: Some(1),
            signal: None,
        });
        check_contract(&self.trace).expect("a contract");
        step
    }
}

pub(super) fn state(id: &str) -> Value {
    json!({
        "model": {"provider": "mock", "id": "mock-a"}, "thinkingLevel": "medium",
        "sessionId": id, "sessionFile": "/w/s.jsonl", "messageCount": 0,
    })
}

pub(super) fn written(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
        .collect()
}

pub(super) fn failed(step: &Step) -> &OpenFailure {
    match step.events.as_slice() {
        [Event::OpenFailed(failure)] => failure,
        other => panic!("{other:?}"),
    }
}

pub(super) fn tool_said(message: &str) -> OpenFailure {
    OpenFailure::Tool {
        message: message.into(),
    }
}

#[test]
fn the_arguments_name_the_conversation_and_the_folder() {
    let head = ["--mode", "rpc-ui", "--allow-home", "--cwd=/w"];
    let ask = ["--approval-mode", "always-ask"];
    let session = ["--session-id", FRESH];
    let new = |flags: &[&'static str]| [&head[..], flags, &session, &ask].concat();
    let mut given = open();
    assert_eq!(Omp.arguments(&given), new(&["--no-lsp"]));
    given.trust = FolderSettings::Use;
    assert_eq!(Omp.arguments(&given), new(&[]));
    given.trust = FolderSettings::Without;
    let mut got = Omp.arguments(&given);
    assert!(got.remove(8).starts_with("--only-mcp=devbox-"));
    assert_eq!(
        got,
        new(&["--no-lsp", "--no-extensions", "--no-skills", "--no-rules"])
    );

    let mut unused = open();
    stored(&mut unused, STORED, "/w", false);
    let mut unreadable = open();
    unreadable.conversation = Some(Conversation {
        id: STORED.into(),
        used: true,
    });
    for given in [unused, unreadable] {
        let arguments = Omp.arguments(&given);
        assert_eq!(arguments, new(&["--no-lsp"]));
        assert!(!arguments.iter().any(|word| word.contains(STORED)));
    }

    let mut given = open();
    stored(&mut given, STORED, "/w", true);
    given.settings = ChosenSettings {
        model: Some("mock/mock-b".into()),
        effort: Some("low".into()),
        permission: Some("write".into()),
    };
    let rest = [
        "--no-lsp",
        "--resume",
        "/w/s.jsonl",
        "--approval-mode",
        "write",
        "--model",
        "mock/mock-b",
        "--thinking",
        "low",
    ];
    assert_eq!(Omp.arguments(&given), [&head[..], &rest].concat());
}

#[test]
fn a_conversation_of_another_folder_is_not_opened() {
    let mut given = open();
    stored(&mut given, STORED, "/old\u{202e}", true);
    let arguments = Omp.arguments(&given);
    assert!(
        !arguments
            .iter()
            .any(|a| a.contains(STORED) || a.contains("s.jsonl"))
    );
    let mut drive = Drive::new(given);
    let (_, step) = &drive.trace[0];
    assert!(step.writes.is_empty());
    let said = "이 대화는 다른 폴더(/old\\u{202e})에서 시작해 여기서 다시 열 수 없습니다. 그 폴더에서 터미널을 열어 이어 가세요.";
    assert_eq!(*failed(step), tool_said(said));
    // Nothing is asked of a tool that is not opened.
    let ready = json!({"type": "ready", "supportedProtocolVersions": [1]});
    assert_eq!(drive.line(Stream::Out, ready), Step::default());
}

#[test]
fn the_tool_starts_apart_unless_the_folder_counts() {
    assert!(Omp.start_apart(FolderSettings::NotAsked));
    assert!(Omp.start_apart(FolderSettings::Without));
    assert!(!Omp.start_apart(FolderSettings::Use));
}

/// It follows the two settings files that appear while it runs, whatever it was told as it was
/// opened: also with every flag that leaves something out.
#[test]
fn the_folder_is_read_again_in_every_conversation() {
    use FolderSettings::{NotAsked, Use, Without};
    for trust in [NotAsked, Without, Use] {
        let open = Open { trust, ..open() };
        assert!(Omp.reads_folder_again(&open), "{trust:?}");
    }
}

#[test]
fn a_choice_that_cannot_be_kept_is_not_offered() {
    use FolderSettings::{NotAsked, Use, Without};
    let offered = |trust, shown: &[&str], command: &str| {
        let shown: Vec<_> = shown.iter().map(Into::into).collect();
        let choices = Omp.permissions(trust, &shown, command);
        choices.into_iter().map(|c| c.value).collect::<Vec<_>>()
    };
    let all = ["always-ask", "write", "yolo"];
    for (trust, shown) in [
        (NotAsked, vec![]),
        (Without, vec!["/w/.mcp.json"]),
        (Without, vec!["/w/.omp/config.yml"]),
        (Use, vec!["/w/.omp/extensions/a.ts"]),
    ] {
        assert_eq!(offered(trust, &shown, "omp"), all, "{shown:?}");
    }
    assert_eq!(offered(NotAsked, &[], "omp --yolo-x"), all);
    assert_eq!(
        offered(
            NotAsked,
            &[],
            "omp --append-system-prompt 'never use --yolo here'"
        ),
        all
    );
    assert_eq!(offered(NotAsked, &[], "omp --auto-'approve'"), ["yolo"]);
    // omp still asks with it.
    assert_eq!(offered(NotAsked, &[], "omp --plan-yolo"), all);
    for (trust, shown, command) in [
        (Use, vec!["/w/.omp/config.yml"], "omp"),
        (Use, vec!["/w/.omp/settings.json"], "omp"),
        (Use, vec!["/w/.env", "/w/.mcp.json"], "omp"),
        (NotAsked, vec![], "omp --yolo"),
        (NotAsked, vec![], "omp '--auto-approve'"),
        (NotAsked, vec![], "omp --yolo=true"),
    ] {
        assert_eq!(
            offered(trust, &shown, command),
            ["yolo"],
            "{command} {shown:?}"
        );
    }
}

#[test]
fn omp_tells_what_it_can_do() {
    use Support::{No, Unknown, Yes};
    use SupportItem::*;
    assert_eq!(
        Omp.support(),
        [
            (Approval, Yes),
            (Question, Yes),
            (Interrupt, Yes),
            (Steer, Yes),
            (Resume, Yes),
            (History, No),
            (Commands, Yes),
            (Context, Yes),
            (Compact, Yes),
            (Work, Yes),
            (Delegation, Unknown),
        ]
    );
    let features = Omp.features();
    assert!(features.steer && features.compact && features.slash_text && features.work);
    assert_eq!(Omp.resume_proven(), None);
    assert_eq!(super::OMP_MIN_VERSION, "19.8.0");
    assert_eq!(serde_json::to_value(Family::Omp).expect("JSON"), "omp");
    let helper = Helper {
        name: "omp daemon",
        children: true,
        work: Some("omp"),
    };
    assert_eq!(Omp.helpers(), [helper]);
    let choices = Omp.permissions(FolderSettings::NotAsked, &[], "omp");
    let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["실행 전에 묻기", "명령만 묻기", "묻지 않고 실행"]);
    assert_eq!(Omp.applies(SettingKey::Model, None), Applies::ByItself);
    assert_eq!(Omp.applies(SettingKey::Effort, None), Applies::ByItself);
    for value in [Some("yolo"), None] {
        assert_eq!(Omp.applies(SettingKey::Permission, value), Applies::Reopen);
    }
}

#[test]
fn review_without_settings_never_selects_the_planted_server() {
    let mut given = open();
    given.trust = FolderSettings::Without;
    let selector = || {
        Omp.arguments(&given)
            .into_iter()
            .find(|arg| arg.starts_with("--only-mcp="))
            .expect("selector")
    };
    let first = selector();
    assert_ne!(first, "--only-mcp=devbox-none");
    assert_ne!(first, selector());
}
