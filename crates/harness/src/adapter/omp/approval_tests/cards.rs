//! What a card shows of a call, what may be answered and what is kept, fed by hand.

mod kept;
mod paths;
mod review;
mod said;
mod shortened;

use super::{KEEP_ANY, KEEP_BEYOND, KEEP_COMMAND, KEEP_FILES, KEEP_TOOL};
use crate::adapter::omp::open_tests::{Drive, FRESH, open, state, written};
use crate::adapter::omp::turn_tests::read::{chat, command, fed};
use crate::adapter::rpc::items::{Call, ToolLine, ToolResult};
use crate::adapter::rpc::talk::Talk;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// A conversation in which omp runs: a call comes only within a run.
fn running() -> Drive {
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    drive
}

fn begin(drive: &mut Drive, id: &str, tool: &str, args: Value) -> Step {
    let line = json!({"type": "tool_execution_start", "toolCallId": id, "toolName": tool,
        "args": args});
    fed(drive, line)
}

fn end(drive: &mut Drive, id: &str, failed: bool, details: Value) -> Step {
    let line = json!({"type": "tool_execution_end", "toolCallId": id, "toolName": "x",
        "result": {"content": [{"type": "text", "text": "said"}], "details": details},
        "isError": failed});
    fed(drive, line)
}

fn options(tool: &str) -> Vec<String> {
    vec![
        "Approve".into(),
        format!("Approve {tool} for this session"),
        "Deny".into(),
    ]
}

fn select(id: &str, call: &str, title: &str, options: &[String]) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "select", "title": title,
        "options": options, "approval": true, "toolCallId": call})
}

fn request(step: &Step) -> (&ItemUpdate, &ChatRequest) {
    let found = step.events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some((update, request.as_ref())),
            _ => None,
        },
        _ => None,
    });
    found.expect("a request")
}

/// The card for a call of `tool` with these arguments.
fn card_of(tool: &str, args: Value) -> ChatRequest {
    let mut drive = running();
    begin(&mut drive, "c", tool, args);
    let title = format!("Allow tool: {tool}");
    let step = fed(&mut drive, select("u", "c", &title, &options(tool)));
    request(&step).1.clone()
}

type Shown<'a> = (PermissionAction, &'a str, &'a [ChatFile], &'a str);

fn shown(card: &ChatRequest) -> Shown<'_> {
    match &card.ask {
        ChatAsk::Permission {
            action,
            subject,
            files,
            reason,
            ..
        } => (
            *action,
            subject,
            files,
            reason.as_deref().unwrap_or_default(),
        ),
        other => panic!("{other:?}"),
    }
}

use ChatChoice::{AllowChat, AllowOnce, Refuse};

const ALL: [ChatChoice; 3] = [AllowOnce, AllowChat, Refuse];
const SETTINGS: &str = "omp의 설정 폴더(.omp)가 들어 있습니다. 설정이 바뀌면 그 뒤로 omp가 묻지 않고 실행할 수 있습니다.";
const UNTOLD: &str = "omp가 이 요청의 입력을 모두 알려 주지 않습니다.";

#[test]
fn a_card_shows_everything_it_allows() {
    let card = card_of("bash", json!({"command": "echo a\rls"}));
    assert_eq!(shown(&card).1, "echo a\\u{d}ls");
    let ChatAsk::Permission { folder, .. } = &card.ask else {
        panic!();
    };
    assert_eq!(folder.as_deref(), Some("/w"));

    let long = "x".repeat(3000);
    let mut drive = running();
    begin(&mut drive, "c", "bash", json!({"command": long}));
    let title = "Allow tool: bash\nCommand: xxx[…1000ch elided…]";
    let step = fed(&mut drive, select("u", "c", title, &options("bash")));
    let card = request(&step).1;
    assert_eq!(shown(card).1, long);
    assert_eq!((card.complete, &card.answers[..]), (true, &ALL[..]));

    let args = json!({"command": "npm run dev", "name": "dev", "ready": {"port": 4},
        "timeout": 10, "x y": true});
    let reason =
        "답이 끝난 뒤에도 계속 실행되는 서비스로 띄웁니다: dev\nready: {\"port\":4}\n\"x y\": true";
    assert_eq!(
        shown(&card_of("bash", args)).3,
        format!("{reason}\n{KEEP_COMMAND}")
    );

    let card = card_of("write", json!({"path": "a.txt", "content": ""}));
    let (action, subject, files, reason) = shown(&card);
    assert_eq!((action, subject), (PermissionAction::Files, ""));
    let file = ChatFile {
        path: "/w/a.txt".into(),
        change: ChatFileChange::Write,
        diff: String::new(),
        left_out: 0,
    };
    assert_eq!(files, [file]);
    assert_eq!(
        reason,
        format!("이 파일을 빈 파일로 만듭니다.\n{KEEP_FILES}")
    );

    let card = card_of("write", json!({"path": ".omp/config.yml", "content": "x"}));
    assert!(shown(&card).3.contains(SETTINGS));
    let card = card_of("bash", json!({"command": "cp a .omp/b"}));
    assert!(shown(&card).3.contains(SETTINGS));
    assert!(
        !shown(&card_of("bash", json!({"command": "ls"})))
            .3
            .contains(SETTINGS)
    );

    let card = card_of("write", json!({"path": "proc://dev/kill", "content": ""}));
    let (action, subject, ..) = shown(&card);
    assert_eq!(action, PermissionAction::Tool);
    assert_eq!(
        subject,
        "write\n{\n  \"content\": \"\",\n  \"path\": \"proc://dev/kill\"\n}"
    );

    let card = card_of("write", json!({"path": "proc://dev", "content": "ls"}));
    assert!(shown(&card).3.ends_with(KEEP_BEYOND));
    let mut drive = running();
    let title = "Allow tool: write\nPath: proc://dev\nContent:\nls";
    let mut inner = select("u", "c:cmd:0", title, &options("write"));
    inner["parentToolCallId"] = "c".into();
    let step = fed(&mut drive, inner);
    assert!(shown(request(&step).1).3.ends_with(KEEP_BEYOND));

    let input = "@@:open a\n@@:find\nq\n@@:rep\nr";
    let mut drive = running();
    begin(&mut drive, "c", "edit", json!({"input": input}));
    let step = fed(
        &mut drive,
        select("u", "c", "Allow tool: edit\nFile: a", &options("edit")),
    );
    let card = request(&step).1;
    assert_eq!(shown(card).1, input);
    assert!(shown(card).2.is_empty());

    let huge = card_of(
        "write",
        json!({"path": "a", "content": "y".repeat(300 * 1024)}),
    );
    let elided = card_of(
        "bash",
        json!({"command": "a\n…[900 chars elided for RPC frame]\nb"}),
    );
    let mut drive = running();
    let title = "Allow tool: bash\nCommand: ls";
    let step = fed(&mut drive, select("u", "lost", title, &options("bash")));
    let lost = request(&step).1.clone();
    assert_eq!(shown(&lost).0, PermissionAction::Tool);
    assert_eq!(shown(&lost).1, "bash\nCommand: ls");
    let odd = card_of("bash", json!(["ls"]));
    for card in [huge, elided, lost, odd] {
        assert_eq!((card.complete, &card.answers[..]), (false, &[Refuse][..]));
        assert!(shown(&card).3.contains(UNTOLD), "{}", shown(&card).3);
    }

    let card = card_of("mcp__x", json!({"text": "a\u{202e}b"}));
    assert_eq!(shown(&card).1, "mcp__x\n{\n  \"text\": \"a\\u{202e}b\"\n}");
    assert_eq!(shown(&card).3, KEEP_TOOL);
}

#[test]
fn a_nested_call_can_be_allowed_only_when_it_is_shown_whole() {
    let titles = [
        // Without arguments omp sends the one line.
        ("mcp__x", "Allow tool: mcp__x", true),
        (
            "mcp__x",
            "Allow tool: mcp__x\nArguments:\n{\n  \"text\": \"hi\"\n}",
            true,
        ),
        ("bash", "Allow tool: bash", false),
        ("write", "Allow tool: write", false),
        ("edit", "Allow tool: edit", false),
        ("eval", "Allow tool: eval", false),
        ("task", "Allow tool: task", false),
        ("read", "Allow tool: read", false),
        ("glob", "Allow tool: glob", false),
        ("grep", "Allow tool: grep", false),
        ("find", "Allow tool: find", false),
        ("lsp", "Allow tool: lsp", false),
        ("debug", "Allow tool: debug", false),
        ("ast_grep", "Allow tool: ast_grep", false),
        ("ast_edit", "Allow tool: ast_edit", false),
        ("web_search", "Allow tool: web_search", false),
        // What omp says of the call is not its input, and nothing else follows.
        (
            "mcp__x",
            "Allow tool: mcp__x\nOrigin: MCP server tool\nReason: it writes",
            true,
        ),
        ("bash", "Allow tool: bash\nReason: it writes", false),
        // A generic tool of omp.
        ("todo", "Allow tool: todo", true),
        // A tool of an extension may have a title of its own, so one line may not be all.
        ("echo97", "Allow tool: echo97", false),
        ("echo97", "Allow tool: echo97\nReason: it writes", false),
        (
            "echo97",
            "Allow tool: echo97\nArguments:\n{\n  \"text\": \"hi\"\n}",
            true,
        ),
        ("write", "Allow tool: write\nPath: a\nContent:\nx", true),
        ("bash", "Allow tool: bash\nCommand: ls", false),
        ("edit", "Allow tool: edit\nFile: a", false),
    ];
    for moved in [false, true] {
        let mut drive = running();
        let outer = begin(&mut drive, "c", "bash", json!({"command": "run"}));
        let [Event::Item(outer)] = &outer.events[..] else {
            panic!("{:?}", outer.events);
        };
        if moved {
            let running = json!({"async": {"state": "running", "jobId": "j"}});
            end(&mut drive, "c", false, running);
        }
        let mut asked = 0;
        for (tool, title, whole) in titles {
            let elided = format!("{title}[…3000ch elided…]");
            for (title, whole) in [(title.to_owned(), whole), (elided, false)] {
                asked += 1;
                let id = format!("u{asked}");
                let mut line = select(&id, &format!("c:cmd:{asked}"), &title, &options(tool));
                line["parentToolCallId"] = "c".into();
                let step = fed(&mut drive, line);
                let (update, card) = request(&step);
                assert_eq!(update.turn, None, "{title}");
                assert_eq!(card.about.as_ref(), Some(&outer.key), "{title}");
                let answers = if whole { &ALL[..] } else { &[Refuse][..] };
                assert_eq!(
                    (card.complete, &card.answers[..]),
                    (whole, answers),
                    "{title}"
                );
                assert_eq!(shown(card).1, title.trim_start_matches("Allow tool: "));
            }
        }
    }
}

fn answer(drive: &mut Drive, id: &str, choice: ChatChoice) -> Step {
    command(
        drive,
        Command::Answer {
            request: format!("g1-{id}"),
            answer: ChatAnswer::Choice { choice },
        },
    )
}

#[test]
fn only_what_omp_offers_is_offered() {
    let asked = |listed: &[&str]| {
        let mut drive = running();
        begin(&mut drive, "c", "bash", json!({"command": "ls"}));
        let listed: Vec<String> = listed.iter().map(|&o| o.into()).collect();
        let step = fed(&mut drive, select("u", "c", "Allow tool: bash", &listed));
        let answers = request(&step).1.answers.clone();
        (drive, answers)
    };
    let value = |drive: &mut Drive, choice| written(&answer(drive, "u", choice))[0].clone();

    let (mut drive, answers) = asked(&["Approve", "Deny"]);
    assert_eq!(answers, [AllowOnce, Refuse]);
    assert_eq!(value(&mut drive, AllowOnce)["value"], "Approve");

    let (mut drive, answers) = asked(&["Approve Directory: /w", "Approve", "Approve Once", "Deny"]);
    assert_eq!(answers, [AllowOnce, Refuse]);
    assert_eq!(value(&mut drive, AllowOnce)["value"], "Approve Once");

    let (mut drive, answers) = asked(&["Approve write for this session", "Deny"]);
    assert_eq!(answers, [Refuse]);
    // What was not offered refuses.
    assert_eq!(value(&mut drive, AllowChat)["value"], "Deny");

    let (mut drive, _) = asked(&["Approve"]);
    assert_eq!(value(&mut drive, Refuse)["cancelled"], true);

    // A card that lost something on the way to the screen cannot be allowed either.
    let mut drive = running();
    let long = "x".repeat(100 * 1024);
    begin(&mut drive, "c", "edit", json!({"input": long}));
    let step = fed(
        &mut drive,
        select("u", "c", "Allow tool: edit", &options("edit")),
    );
    assert_eq!(request(&step).1.answers, [Refuse]);
    assert_eq!(value(&mut drive, AllowOnce)["value"], "Deny");
}

#[test]
fn a_refusal_wins_over_a_stop() {
    let mut talk = Talk::default();
    let mut step = Step::default();
    talk.start(&mut step, TurnBy::User, false, None);
    let line: ToolLine = serde_json::from_value(
        json!({"toolCallId": "c", "toolName": "bash", "args": {"command": "ls"}}),
    )
    .expect("a line");
    talk.begin(&mut step, &line, |_, _| None);
    talk.turn.as_mut().expect("a turn").stopping = true;
    talk.calls
        .get_mut("c")
        .map(|call: &mut Call| call.denied = true)
        .expect("a call");
    let mut step = Step::default();
    let result = ToolResult {
        text: "Tool call denied by user: bash".into(),
        ..ToolResult::default()
    };
    talk.done(&mut step, "c", &result, true, |_, _| panic!("not filled"));
    let [Event::Item(update)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    let ChatItemBody::Command { output, status, .. } = &update.body else {
        panic!("{:?}", update.body);
    };
    assert_eq!((output.text.as_str(), *status), ("", ItemStatus::Refused));
}

/// A conversation opened with this mode.
fn opened(mode: Option<&str>) -> Drive {
    let mut open = open();
    open.settings.permission = mode.map(Into::into);
    let mut drive = Drive::ready(open);
    drive.told(state(FRESH));
    fed(&mut drive, json!({"type":"agent_start"}));
    drive
}

fn notices(steps: &[Step]) -> Vec<String> {
    let events = steps.iter().flat_map(|step| &step.events);
    events
        .filter_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Notice { text, .. } => Some(text.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn unasked(tool: &str) -> String {
    format!("omp가 {tool} 도구를 묻지 않고 썼습니다. omp의 설정에서 허용한 것인지 확인하세요.")
}

/// One call with no question, to its end.
fn call(drive: &mut Drive, tool: &str, failed: bool, details: Value) -> Vec<Step> {
    let args = match tool {
        "write" => json!({"path": "a", "content": "b"}),
        "edit" => json!({"path": "a"}),
        _ => json!({"command": "ls"}),
    };
    vec![
        begin(drive, "c", tool, args),
        end(drive, "c", failed, details),
    ]
}

#[test]
fn what_ran_unasked_is_said_once() {
    let mut drive = opened(Some("always-ask"));
    let mut steps = call(&mut drive, "bash", false, json!({}));
    steps.extend(call(&mut drive, "bash", false, json!({})));
    let moved = json!({"async": {"state": "running", "jobId": "j"}});
    steps.extend(call(&mut drive, "task", false, moved.clone()));
    assert_eq!(notices(&steps), [unasked("bash")]);

    let mut drive = opened(Some("always-ask"));
    assert_eq!(
        notices(&call(&mut drive, "task", false, moved)),
        [unasked("task")]
    );
    for (mode, tool) in [("always-ask", "write"), ("write", "eval")] {
        let mut drive = opened(Some(mode));
        assert_eq!(
            notices(&call(&mut drive, tool, false, json!({}))),
            [unasked(tool)],
            "{mode}"
        );
    }

    let cases = [
        (Some("write"), "write", false, json!({})),
        (Some("yolo"), "bash", false, json!({})),
        (None, "bash", false, json!({})),
        (Some("always-ask"), "bash", true, json!({})),
        (Some("always-ask"), "read", false, json!({})),
        (
            Some("always-ask"),
            "bash",
            false,
            json!({"toolCommands": []}),
        ),
    ];
    for (mode, tool, failed, details) in cases {
        let mut drive = opened(mode);
        let steps = call(&mut drive, tool, failed, details);
        assert!(notices(&steps).is_empty(), "{mode:?} {tool} {failed}");
    }

    let mut drive = opened(Some("always-ask"));
    begin(&mut drive, "first", "bash", json!({"command": "ls"}));
    let asked = fed(
        &mut drive,
        select("u", "first", "Allow tool: bash", &options("bash")),
    );
    let answered = answer(&mut drive, "u", AllowChat);
    drive.step(Input::Wrote(answered.writes[0].id));
    let ended = end(&mut drive, "first", false, json!({}));
    let mut steps = vec![asked, answered, ended];
    steps.extend(call(&mut drive, "bash", false, json!({})));
    assert!(notices(&steps).is_empty(), "allowed for the conversation");
}

#[test]
fn an_extension_cannot_pass_for_an_approval() {
    for (mut drive, tool) in [
        (running(), "bash"),
        (
            crate::adapter::omp::delegate_tests::running(true),
            "devbox_start_child",
        ),
    ] {
        let line = json!({"type": "extension_ui_request", "id": "u", "method": "select",
            "title": format!("Allow tool: {tool}"), "options": ["Approve", "Deny"], "approval": true});
        let step = fed(&mut drive, line);
        assert!(step.writes.is_empty());
        let card = request(&step).1;
        assert!(matches!(card.ask, ChatAsk::Question { .. }));
        assert_eq!(card.answers, [Refuse]);
    }
}

#[test]
fn half_a_character_leaves_only_refusing() {
    let half = |line: Value| -> &'static [u8] {
        let line = line.to_string().replace('#', "\\ud83d");
        line.into_bytes().leak()
    };
    let given = |drive: &mut Drive, line: Value| {
        drive.step(Input::Line {
            stream: Stream::Out,
            bytes: half(line),
        })
    };
    let ls = json!({"type": "tool_execution_start", "toolCallId": "c", "toolName": "bash",
        "args": {"command": "ls"}});
    let mut odd = ls.clone();
    odd["args"]["command"] = json!("ls #");
    let asked = select("u", "c", "Allow tool: bash", &options("bash"));
    let mut titled = asked.clone();
    titled["title"] = json!("Allow tool: bash #");
    // In the call the card is drawn from, and in the request.
    for (call, asked) in [(odd, asked), (ls, titled)] {
        let mut drive = running();
        given(&mut drive, call);
        let step = given(&mut drive, asked);
        let card = request(&step).1;
        assert_eq!((card.complete, &card.answers[..]), (false, &[Refuse][..]));
        assert!(shown(card).3.contains(UNTOLD), "{}", shown(card).3);
    }
}

#[test]
fn a_dialog_taken_back_is_closed_once() {
    let asked = || {
        let mut drive = running();
        begin(&mut drive, "c", "bash", json!({"command": "ls"}));
        fed(
            &mut drive,
            select("u", "c", "Allow tool: bash", &options("bash")),
        );
        drive
    };
    let cancel = json!({"type": "extension_ui_request", "id": "v", "method": "cancel",
        "targetId": "u"});
    let closed = [Event::RequestClosed {
        request: "g1-u".into(),
    }];

    let mut drive = asked();
    let step = fed(&mut drive, cancel.clone());
    assert_eq!((&step.events[..], step.writes.len()), (&closed[..], 0));
    assert_eq!(fed(&mut drive, cancel.clone()), Step::default());
    assert_eq!(answer(&mut drive, "u", AllowOnce), Step::default());

    // Also one whose answer is on its way, which then ends without another word.
    for written in [true, false] {
        let mut drive = asked();
        let sent = answer(&mut drive, "u", AllowOnce).writes[0].id;
        assert_eq!(fed(&mut drive, cancel.clone()).events, closed);
        let input = if written {
            Input::Wrote(sent)
        } else {
            Input::NotWritten(sent)
        };
        assert_eq!(drive.step(input), Step::default(), "{written}");
    }
}

#[test]
fn the_state_holds_no_answer() {
    let mut drive = running();
    let line = json!({"type": "extension_ui_request", "id": "u", "method": "input",
        "title": "Key?"});
    fed(&mut drive, line);
    let fields = vec![FieldAnswer {
        name: "value".into(),
        values: vec!["typed-by-the-user".into()],
    }];
    let step = command(
        &mut drive,
        Command::Answer {
            request: "g1-u".into(),
            answer: ChatAnswer::Fields { fields },
        },
    );
    assert_eq!(written(&step)[0]["value"], "typed-by-the-user");
    assert!(!drive.adapter.save().state.contains("typed-by-the-user"));
}
