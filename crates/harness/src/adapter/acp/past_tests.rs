//! What the two tools are asked when a conversation is taken in, and what is made of the replies.

use crate::adapter::*;
use crate::model::{ChatItemBody, ChatOutput, ItemStatus};
use serde_json::{Value, json};
use std::path::Path;

const FOLDER: &str = "/home/user/work";
const OTHER: &str = "/home/user/other";
const ID: &str = "talk-7";
const BOTH: [Family; 2] = [Family::OpenCode, Family::Antigravity];

struct Read {
    family: Family,
    reader: Box<dyn PastReader>,
    /// Every line that was written.
    written: Vec<Value>,
}

impl Read {
    fn new(family: Family, ask: PastAsk) -> Self {
        let (arguments, reader) = tool(family).read_past(ask).expect("a reader");
        assert_eq!(arguments, tool(family).probe("1").0);
        let mut read = Self {
            family,
            reader,
            written: Vec::new(),
        };
        let first = read.reader.step(ProbeInput::Started);
        assert_eq!(read.wrote(first), "initialize");
        read
    }

    fn list(family: Family, cursor: Option<&str>) -> Self {
        let mut read = Self::new(
            family,
            PastAsk::List {
                folder: FOLDER.into(),
                cursor: cursor.map(str::to_owned),
            },
        );
        read.begin();
        read
    }

    fn one(family: Family) -> Self {
        let mut read = Self::new(
            family,
            PastAsk::One {
                id: ID.into(),
                folder: FOLDER.into(),
            },
        );
        read.begin();
        read
    }

    /// The method of the only line of this step.
    fn wrote(&mut self, step: PastStep) -> String {
        let names_folder = matches!(step, PastStep::WriteFolder(_));
        let (PastStep::Write(lines) | PastStep::WriteFolder(lines)) = step else {
            panic!("not a write: {step:?}");
        };
        let [line] = lines.as_slice() else {
            panic!("not one line: {lines:?}");
        };
        let line: Value = serde_json::from_str(line).expect("JSON");
        assert_eq!(names_folder, line["params"].get("cwd").is_some());
        self.written.push(line.clone());
        line["method"].as_str().expect("a method").to_owned()
    }

    fn give(&mut self, line: &Value) -> PastStep {
        let line = line.to_string();
        match self.reader.step(ProbeInput::Line(line.as_bytes())) {
            PastStep::Check(talks, next) => self.reader.checked(talks, next),
            other => other,
        }
    }

    /// Answers the last request.
    fn answer(&mut self, result: Value) -> PastStep {
        let id = self.written.last().expect("a request")["id"].clone();
        self.give(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn refuse(&mut self, code: i64, message: &str) -> PastStep {
        let id = self.written.last().expect("a request")["id"].clone();
        let error = json!({"code": code, "message": message});
        self.give(&json!({"jsonrpc": "2.0", "id": id, "error": error}))
    }

    fn initialized(&mut self, loads: bool) -> PastStep {
        let version = match self.family {
            Family::OpenCode => "2.6.3",
            _ => "1.6.3",
        };
        self.answer(
            json!({"protocolVersion": 1, "agentInfo": {"name": "T", "version": version},
            "agentCapabilities": {"loadSession": loads}}),
        )
    }

    fn begin(&mut self) {
        let step = self.initialized(true);
        assert_eq!(self.wrote(step), "session/list");
    }

    fn params(&self) -> &Value {
        &self.written.last().expect("a request")["params"]
    }

    /// The asked conversation is of the folder and is loaded.
    fn loading(&mut self) {
        let step = self.answer(json!({"sessions": [entry(ID, FOLDER, "제목", 1)]}));
        assert_eq!(self.wrote(step), "session/load");
        let expected = json!({"sessionId": ID, "cwd": FOLDER, "mcpServers": []});
        assert_eq!(*self.params(), expected);
    }

    fn told(&mut self, session: &str, update: Value) {
        let params = json!({"sessionId": session, "update": update});
        let line = json!({"jsonrpc": "2.0", "method": "session/update", "params": params});
        assert_eq!(self.give(&line), PastStep::Write(vec![]));
    }
}

/// Of the minute `at`.
fn entry(id: &str, folder: &str, title: &str, at: u32) -> Value {
    let updated = format!("2026-12-24T06:{at:02}:56.925Z");
    json!({"sessionId": id, "cwd": folder, "title": title, "updatedAt": updated})
}

/// 2026-12-24T06:00:56.925Z
const HOUR: i64 = 1_798_092_056_925;

fn numbered(numbers: std::ops::Range<u32>) -> Vec<Value> {
    let entry = |number: u32| entry(&format!("t{number}"), FOLDER, "같은 제목", 59 - number % 60);
    numbers.map(entry).collect()
}

fn talks(step: PastStep) -> (Vec<PastTalk>, Option<String>) {
    match step {
        PastStep::Done(Ok(PastFound::List { talks, next })) => (talks, next),
        other => panic!("not a list: {other:?}"),
    }
}

fn ids(talks: &[PastTalk]) -> Vec<&str> {
    talks.iter().map(|talk| talk.id.as_str()).collect()
}

fn refusal(step: PastStep) -> PastRefusal {
    match step {
        PastStep::Done(Err(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn the_pages_of_opencode_are_told_in_twenties() {
    let mut read = Read::list(Family::OpenCode, None);
    assert_eq!(*read.params(), json!({"cwd": FOLDER}));
    let mut page = numbered(0..25);
    page.insert(3, entry("elsewhere", OTHER, "다른 폴더", 1));
    page.insert(4, json!({"sessionId": "", "cwd": FOLDER}));
    let reply = json!({"sessions": page, "nextCursor": "p2"});
    let (first, next) = talks(read.answer(reply.clone()));
    assert_eq!(first.len(), 20);
    assert_eq!((&*first[0].id, &*first[19].id), ("t0", "t19"));
    assert_eq!(first[0].title, "같은 제목");
    assert_eq!(first[0].folder, Path::new(FOLDER));
    assert_eq!(first[0].updated_ms, Some(HOUR + 59 * 60_000));

    // The rest of that page, and the start of the next one.
    let mut read = Read::list(Family::OpenCode, next.as_deref());
    assert_eq!(*read.params(), json!({"cwd": FOLDER}));
    let step = read.answer(reply);
    assert_eq!(read.wrote(step), "session/list");
    assert_eq!(*read.params(), json!({"cwd": FOLDER, "cursor": "p2"}));
    let reply = json!({"sessions": numbered(25..41), "nextCursor": "p3"});
    let (second, next) = talks(read.answer(reply.clone()));
    assert_eq!((&*second[0].id, &*second[19].id), ("t20", "t39"));

    // OpenCode names a next page behind every one that has something, so it is looked into.
    let mut read = Read::list(Family::OpenCode, next.as_deref());
    assert_eq!(*read.params(), json!({"cwd": FOLDER, "cursor": "p2"}));
    let step = read.answer(reply);
    assert_eq!(read.wrote(step), "session/list");
    assert_eq!(*read.params(), json!({"cwd": FOLDER, "cursor": "p3"}));
    let (last, next) = talks(read.answer(json!({"sessions": []})));
    assert_eq!((ids(&last), next), (vec!["t40"], None));
}

#[test]
fn a_full_last_page_of_opencode_names_no_other() {
    for (more, next) in [(0..0, false), (20..21, true)] {
        let mut read = Read::list(Family::OpenCode, None);
        let step = read.answer(json!({"sessions": numbered(0..20), "nextCursor": "p2"}));
        assert_eq!(read.wrote(step), "session/list");
        let (page, told) = talks(read.answer(json!({"sessions": numbered(more)})));
        assert_eq!(page.len(), 20);
        assert_eq!(told.is_some(), next, "{told:?}");
    }
}

#[test]
fn the_newest_hundred_of_the_folder_are_shown_of_antigravity() {
    let all: Vec<Value> = (0..150)
        .map(|number| {
            let updated = format!("2026-12-24T06:{:02}:{:02}Z", number / 60, number % 60);
            let folder = if number % 5 == 4 { OTHER } else { FOLDER };
            json!({"sessionId": format!("t{number}"), "cwd": folder, "updatedAt": updated})
        })
        .collect();
    let (mut cursor, mut shown) = (None::<String>, Vec::new());
    for page in 1..=5 {
        let mut read = Read::list(Family::Antigravity, cursor.as_deref());
        // The folder of each one is compared here.
        assert_eq!(*read.params(), json!({}));
        let (talks, next) = talks(read.answer(json!({"sessions": all})));
        assert_eq!(talks.len(), 20, "{page}");
        assert_eq!(next.is_some(), page < 5, "{page}");
        shown.extend(talks);
        cursor = next;
    }
    let newest = (0..150).rev().filter(|number| number % 5 != 4).take(100);
    let newest: Vec<String> = newest.map(|number| format!("t{number}")).collect();
    assert_eq!(ids(&shown), newest);
    assert_eq!(shown[0].title, "");
    assert_eq!(shown[0].updated_ms, Some(HOUR - 56_925 + 148_000));
}

#[test]
fn a_cursor_that_is_none_of_ours_ends_the_list() {
    for family in BOTH {
        let ask = PastAsk::List {
            folder: FOLDER.into(),
            cursor: Some("p2".into()),
        };
        let (_, mut reader) = tool(family).read_past(ask).expect("a reader");
        assert_eq!(
            refusal(reader.step(ProbeInput::Started)),
            PastRefusal::Failed
        );
    }
}

fn words(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn user(text: &str) -> ChatItemBody {
    ChatItemBody::User {
        text: text.into(),
        instruction: None,
        images: vec![],
    }
}

fn answer(text: &str) -> ChatItemBody {
    ChatItemBody::Answer {
        text: text.into(),
        questions: vec![],
    }
}

fn command(line: &str, output: &str, exit_code: Option<i32>, status: ItemStatus) -> ChatItemBody {
    ChatItemBody::Command {
        command: line.into(),
        folder: Some(FOLDER.into()),
        output: ChatOutput {
            text: output.into(),
            left_out: 0,
        },
        exit_code,
        status,
    }
}

fn one(step: PastStep) -> Vec<PastItem> {
    match step {
        PastStep::Done(Ok(PastFound::One { talk, items, cut })) => {
            assert_eq!((&*talk.id, &*talk.title), (ID, "제목"));
            assert!(!cut);
            items
        }
        other => panic!("not read: {other:?}"),
    }
}

/// Nothing is ever written but what reads.
fn assert_reads_only(read: &Read, methods: &[&str]) {
    let written = read.written.iter().map(|line| line["method"].as_str());
    let written: Vec<&str> = written.map(|method| method.expect("a method")).collect();
    assert_eq!(written, methods);
}

#[test]
fn the_replay_of_opencode_is_its_history() {
    let mut read = Read::one(Family::OpenCode);
    assert_eq!(*read.params(), json!({}));
    let step = read.answer(json!({"sessions": numbered(0..3), "nextCursor": "p2"}));
    assert_eq!(read.wrote(step), "session/list");
    assert_eq!(*read.params(), json!({"cursor": "p2"}));
    read.loading();

    let mut told = |update: Value| read.told(ID, update);
    let said = |kind: &str, message: &str, text: &str| json!({"sessionUpdate": kind, "messageId": message, "content": words(text)});
    told(said("user_message_chunk", "m1", "첫째\u{1b}[31m"));
    told(
        json!({"sessionUpdate": "user_message_chunk", "messageId": "m1",
        "content": {"type": "image", "data": "iVBO", "mimeType": "image/png"}}),
    );
    told(said("agent_thought_chunk", "m2:0", "생각"));
    told(said("agent_message_chunk", "m2", "답 하나"));
    told(said("agent_message_chunk", "m2", " 더"));
    // A program that writes there has not told the end of this one.
    let given = json!({"command": "sleep 9", "cwd": FOLDER});
    told(
        json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "name": "shell",
        "title": "sleep 9", "kind": "execute", "status": "pending", "rawInput": given}),
    );
    told(
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "in_progress",
        "title": "sleep 9", "rawInput": given}),
    );
    // Sent into the answer.
    told(said("user_message_chunk", "m3", "둘째"));
    let given = json!({"command": "false", "cwd": FOLDER});
    told(
        json!({"sessionUpdate": "tool_call", "toolCallId": "c2", "name": "shell",
        "title": "false", "kind": "execute", "status": "pending", "rawInput": given}),
    );
    let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "c2",
        "status": "completed", "content": [{"type": "content", "content": words("no\n")}],
        "rawOutput": {"metadata": {"exit": 1, "status": "completed"}}});
    told(done);
    told(json!({"sessionUpdate": "available_commands_update", "availableCommands": []}));
    // Of a subagent, or of anybody else.
    read.told(
        "talk-8",
        json!({"sessionUpdate": "agent_message_chunk", "content": words("X")}),
    );
    // Whatever is asked meanwhile is nobody's to answer here.
    let asked = json!({"jsonrpc": "2.0", "id": 3, "method": "session/request_permission",
        "params": {"sessionId": ID, "options": []}});
    assert_eq!(read.give(&asked), PastStep::Write(vec![]));

    let items = one(read.answer(json!({"configOptions": []})));
    let bodies: Vec<_> = items.iter().map(|item| item.body.clone()).collect();
    let expected = [
        user("첫째\n[그림 생략]"),
        ChatItemBody::Thinking {
            text: "생각".into(),
        },
        answer("답 하나 더"),
        command("sleep 9", "", None, ItemStatus::Stopped),
        user("둘째"),
        command("false", "no\n", Some(1), ItemStatus::Failed),
    ];
    assert_eq!(bodies, expected);
    let turns: Vec<_> = items.iter().map(|item| item.turn.as_deref()).collect();
    assert!(turns[0].is_some());
    assert_eq!(turns[..4], [turns[0]; 4]);
    assert_eq!(turns[4..], [turns[4]; 2]);
    assert_ne!(turns[0], turns[4]);
    // It tells no time of them.
    assert!(items.iter().all(|item| item.at_ms.is_none()));
    let methods = ["initialize", "session/list", "session/list", "session/load"];
    assert_reads_only(&read, &methods);
}

#[test]
fn the_replay_of_antigravity_is_its_history() {
    let mut read = Read::one(Family::Antigravity);
    read.loading();
    // It names no message of the user, and each comes whole.
    let user_said =
        |text: &str| json!({"sessionUpdate": "user_message_chunk", "content": words(text)});
    read.told(ID, user_said("첫째"));
    read.told(ID, user_said("둘째"));
    let given = json!({"CommandLine": "echo hi", "WaitMsBeforeAsync": 10000});
    let ran = json!({"sessionUpdate": "tool_call", "toolCallId": "c", "name": "run_command",
        "title": "echo hi", "kind": "execute", "status": "failed", "rawInput": given,
        "rawOutput": {"output": ""}});
    read.told(ID, ran);
    let said = json!({"sessionUpdate": "agent_message_chunk", "messageId": "step-1",
        "content": words("답")});
    read.told(ID, said);
    let items = one(read.answer(json!({"sessionId": ID})));
    let kinds: Vec<_> = items.iter().map(|item| item.body.kind()).collect();
    assert_eq!(kinds, ["user", "user", "command", "answer"]);
    assert_eq!(items[0].body, user("첫째"));
    assert_eq!(items[1].body, user("둘째"));
    assert_ne!(items[0].turn, items[1].turn);
    assert_eq!(items[3].body, answer("답"));
    assert_reads_only(&read, &["initialize", "session/list", "session/load"]);
}

#[test]
fn another_conversation_is_never_loaded() {
    for family in BOTH {
        let mut read = Read::one(family);
        let sessions = [entry("talk-8", FOLDER, "", 1), entry(ID, OTHER, "", 2)];
        let step = read.answer(json!({"sessions": sessions, "nextCursor": "p2"}));
        assert_eq!(refusal(step), PastRefusal::OtherFolder);
        assert_reads_only(&read, &["initialize", "session/list"]);

        let mut read = Read::one(family);
        let unsaid = json!({"sessionId": ID, "title": "no folder"});
        let step = read.answer(json!({"sessions": [unsaid]}));
        assert_eq!(refusal(step), PastRefusal::OtherFolder);

        let mut read = Read::one(family);
        let step = read.answer(json!({"sessions": [entry("talk-8", FOLDER, "", 1)]}));
        assert_eq!(refusal(step), PastRefusal::NotFound);
        assert_reads_only(&read, &["initialize", "session/list"]);

        // The answer is about another one than was asked for.
        let mut read = Read::one(family);
        read.loading();
        let step = read.answer(json!({"sessionId": "talk-8"}));
        assert_eq!(refusal(step), PastRefusal::NotFound);
    }
}

#[test]
fn what_a_tool_refuses_is_told_apart() {
    for (family, code, said, expected) in [
        (
            Family::OpenCode,
            -32602,
            "Invalid params: session not found: talk-7",
            PastRefusal::NotFound,
        ),
        (
            Family::OpenCode,
            -32603,
            "Internal error",
            PastRefusal::Failed,
        ),
        (
            Family::Antigravity,
            -32002,
            "Session not found: talk-7",
            PastRefusal::NotFound,
        ),
        (
            Family::Antigravity,
            -32000,
            "Authentication required",
            PastRefusal::SignIn,
        ),
        (
            Family::Antigravity,
            -32603,
            "Failed to read session",
            PastRefusal::Failed,
        ),
    ] {
        let mut read = Read::one(family);
        read.loading();
        assert_eq!(refusal(read.refuse(code, said)), expected, "{said}");
    }
    for family in BOTH {
        let mut read = Read::list(family, None);
        let step = read.refuse(-32000, "Authentication required");
        assert_eq!(refusal(step), PastRefusal::SignIn);
        let mut read = Read::list(family, None);
        assert_eq!(refusal(read.answer(json!({}))), PastRefusal::Failed);
        let mut read = Read::one(family);
        let step = read.reader.step(ProbeInput::Ended { stderr: "gone" });
        assert_eq!(refusal(step), PastRefusal::Failed);
        // An empty reply is how some say that it is loaded.
        let mut read = Read::one(family);
        read.loading();
        assert_eq!(one(read.answer(Value::Null)), []);
        let ask = PastAsk::One {
            id: ID.into(),
            folder: FOLDER.into(),
        };
        let mut read = Read::new(family, ask);
        assert_eq!(refusal(read.initialized(false)), PastRefusal::Failed);
    }
}

#[test]
fn the_time_of_a_conversation_is_read() {
    for (told, expected) in [
        ("2026-12-24T06:00:56.925Z", Some(HOUR)),
        ("2026-12-24T06:00:56.925123Z", Some(HOUR)),
        ("2026-12-24T06:00:56Z", Some(HOUR - 925)),
        ("2026-12-24T15:00:56.925+09:00", Some(HOUR)),
        ("2026-12-24T04:30:56.925-01:30", Some(HOUR)),
        ("1970-01-01T00:00:00Z", Some(0)),
        ("2024-02-29T00:00:00Z", Some(1_709_164_800_000)),
        ("2026-02-30T06:00:56Z", None),
        ("2100-02-29T06:00:56Z", None),
        ("2026-12-24T25:00:56Z", None),
        ("2026-12-24T23:60:56Z", None),
        ("2026-12-24T23:00:60Z", None),
        ("2026-12-24T06:00:56+24:00", None),
        ("2026-12-24T06:00:56-01:60", None),
        ("2026-12-24", None),
        ("2026-13-24T06:00:56Z", None),
        ("2026-12-24T06:00:56", None),
        ("+999999-12-24T06:00:56Z", None),
        ("2026-12-24T06:00:5\u{ac00}Z", None),
        ("2026-12-24T06:00:56.1\u{ac00}Z", None),
        ("2026-12-24T06:00:9223372036854775807Z", None),
        ("", None),
    ] {
        let mut read = Read::list(Family::Antigravity, None);
        let entry = json!({"sessionId": "t", "cwd": FOLDER, "updatedAt": told});
        let (talks, _) = talks(read.answer(json!({"sessions": [entry]})));
        assert_eq!(talks[0].updated_ms, expected, "{told}");
    }
}

#[test]
fn only_unreadable_history_counts() {
    let mut read = Read::one(Family::OpenCode);
    read.loading();
    read.told(
        ID,
        json!({"sessionUpdate":"user_message_chunk","content":{"type":"image"}}),
    );
    read.told(ID, json!({"sessionUpdate":"agent_message_chunk"}));
    read.told(
        ID,
        json!({"sessionUpdate":"user_message_chunk","content":{"type":"text"}}),
    );
    read.told(ID, json!({"sessionUpdate":"unknown_item"}));
    read.told("unrelated", json!({"sessionUpdate":"agent_message_chunk"}));
    read.give(&json!({"method":"unrelated","params":{}}));
    read.told(
        ID,
        json!({"sessionUpdate":"agent_message_chunk","content":words("답")}),
    );
    let items = one(read.answer(json!({})));
    assert_eq!(items[0].body, user("[그림 생략]"));
    assert_eq!(items[1].body, answer("답"));
    assert_eq!(items.len(), 3);
    assert!(matches!(&items[2].body,ChatItemBody::Notice{text,..} if text.contains('3')));
}

#[test]
fn only_unapplied_results_in_the_chosen_session_count() {
    for family in BOTH {
        let mut read = Read::one(family);
        read.loading();
        let say = |text| json!({"sessionUpdate":"user_message_chunk","content":words(text)});
        let finish = |id: &str| {
            json!({"sessionUpdate":"tool_call_update","toolCallId":id,
            "status":"completed","content":[{"type":"content","content":words("done")}]})
        };
        read.told(ID, say("첫째"));
        read.told("other", finish("unrelated"));
        read.told(ID, finish("missing"));
        read.told(
            ID,
            json!({"sessionUpdate":"tool_call","toolCallId":"late","name":"shell",
            "kind":"execute","status":"in_progress","rawInput":{"command":"ls"}}),
        );
        read.told(ID, say("둘째"));
        read.told(ID, finish("late"));
        read.told(
            ID,
            json!({"sessionUpdate":"tool_call","toolCallId":"normal","status":"pending"}),
        );
        read.told(ID, finish("normal"));
        let items = one(read.answer(json!({})));
        let notices: Vec<_> = items
            .iter()
            .filter_map(|item| match &item.body {
                ChatItemBody::Notice { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(notices, ["2"], "{family:?}");
        assert_eq!(items[0].body, user("첫째"));
        assert!(items.iter().any(|item| item.body == user("둘째")));
    }
}
