//! What Codex is asked when a conversation is taken in, and what is made of the replies.

use crate::adapter::*;
use crate::model::{ChatItemBody, ItemStatus};
use serde_json::{Value, json};
use std::path::PathBuf;

const FOLDER: &str = "/home/user/work";
const ID: &str = "thread-7";

struct Read {
    reader: Box<dyn PastReader>,
    /// Every line that was written.
    written: Vec<Value>,
}

impl Read {
    fn new(ask: PastAsk) -> Self {
        let (arguments, reader) = tool(Family::Codex).read_past(ask).expect("a reader");
        assert_eq!(arguments, ["app-server"]);
        let mut read = Self {
            reader,
            written: Vec::new(),
        };
        let first = read.reader.step(ProbeInput::Started);
        assert_eq!(read.wrote(first), ["initialize"]);
        read
    }

    fn list(cursor: Option<&str>) -> Self {
        Self::new(PastAsk::List {
            folder: FOLDER.into(),
            cursor: cursor.map(str::to_owned),
        })
    }

    fn one() -> Self {
        Self::new(PastAsk::One {
            id: ID.into(),
            folder: FOLDER.into(),
        })
    }

    /// The methods of the lines of this step.
    fn wrote(&mut self, step: PastStep) -> Vec<String> {
        let PastStep::Write(lines) = step else {
            panic!("not a write: {step:?}");
        };
        let lines = lines
            .iter()
            .map(|line| serde_json::from_str(line).expect("JSON"));
        let lines: Vec<Value> = lines.collect();
        self.written.extend(lines.clone());
        let method = |line: &Value| line["method"].as_str().expect("a method").to_owned();
        lines.iter().map(method).collect()
    }

    fn give(&mut self, line: &Value) -> PastStep {
        match self
            .reader
            .step(ProbeInput::Line(line.to_string().as_bytes()))
        {
            PastStep::Check(talks, next) => self.reader.checked(talks, next),
            other => other,
        }
    }

    /// Answers the last request.
    fn answer(&mut self, result: Value) -> PastStep {
        let id = self.written.last().expect("a request")["id"].clone();
        self.give(&json!({"id": id, "result": result}))
    }

    fn refuse(&mut self, message: &str) -> PastStep {
        let id = self.written.last().expect("a request")["id"].clone();
        self.give(&json!({"id": id, "error": {"code": -32600, "message": message}}))
    }

    /// Past the handshake: the methods that come after it.
    fn begun(&mut self) -> Vec<String> {
        let step = self.answer(json!({"userAgent": "devbox/0.180.0 (linux)"}));
        self.wrote(step)
    }

    fn params(&self) -> &Value {
        &self.written.last().expect("a request")["params"]
    }
}

fn thread(id: &str, folder: &str, name: Value, preview: &str) -> Value {
    json!({"id": id, "cwd": folder, "name": name, "preview": preview, "updatedAt": 1_798_094_745,
        "status": {"type": "notLoaded"}, "turns": []})
}

fn talks(step: PastStep) -> (Vec<PastTalk>, Option<String>) {
    match step {
        PastStep::Done(Ok(PastFound::List { talks, next })) => (talks, next),
        other => panic!("not a list: {other:?}"),
    }
}

fn refusal(step: PastStep) -> PastRefusal {
    match step {
        PastStep::Done(Err(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    }
}

fn entry(turn: &str, at: i64, item: Value) -> Value {
    json!({"turnId": turn, "item": item, "startedAtMs": at, "completedAtMs": at + 1})
}

fn said(id: &str, text: &str) -> Value {
    json!({"type": "agentMessage", "id": id, "text": text})
}

#[test]
fn the_list_is_of_the_folder_and_newest_first() {
    let mut read = Read::list(Some("page-2"));
    assert_eq!(read.begun(), ["initialized", "thread/list"]);
    let asked = json!({"cwd": FOLDER, "limit": 20, "cursor": "page-2", "sortDirection": "desc"});
    assert_eq!(*read.params(), asked);
    // What comes between is no answer.
    let notice = json!({"method": "deprecationNotice", "params": {"summary": "old"}});
    assert_eq!(read.give(&notice), PastStep::Write(vec![]));
    let long = format!("{}\nsecond line", "낱말 ".repeat(60));
    let data = [
        thread("a", FOLDER, json!("이름\u{1b}[31m\n둘"), "preview"),
        thread("b", FOLDER, Value::Null, &long),
        thread("c", FOLDER, json!(""), "\n  first   line \nsecond"),
        thread("d", FOLDER, Value::Null, &format!("see {}", "x".repeat(90))),
        thread("e", FOLDER, Value::Null, &"y".repeat(90)),
        thread("elsewhere", "/home/user/other", json!("other"), ""),
        thread("", FOLDER, json!("no ID"), ""),
    ];
    let (talks, next) = talks(read.answer(json!({"data": data, "nextCursor": "page-3"})));
    assert_eq!(next.as_deref(), Some("page-3"));
    let ids: Vec<&str> = talks.iter().map(|talk| talk.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c", "d", "e"]);
    assert_eq!(talks[0].title, "이름 둘");
    assert_eq!(talks[0].folder, PathBuf::from(FOLDER));
    assert_eq!(talks[0].updated_ms, Some(1_798_094_745_000));
    // At most 80 characters, and no word in two: a part of a token would not be seen as one.
    assert_eq!(talks[1].title, ["낱말"; 27].join(" "));
    assert_eq!(talks[2].title, "first line");
    assert_eq!(talks[3].title, "see");
    assert!(talks[4].title.is_empty());
}

#[test]
fn the_first_page_names_no_cursor_and_the_last_no_other() {
    let mut read = Read::list(None);
    read.begun();
    assert_eq!(read.params().get("cursor"), None);
    let step = read.answer(json!({"data": [], "nextCursor": null}));
    assert_eq!(talks(step), (vec![], None));
}

#[test]
fn a_thread_is_read_from_its_end_and_told_from_its_start() {
    let mut read = Read::one();
    assert_eq!(read.begun(), ["initialized", "thread/read"]);
    assert_eq!(*read.params(), json!({"threadId": ID}));
    let step = read.answer(json!({"thread": thread(ID, FOLDER, json!("제목"), "p")}));
    assert_eq!(read.wrote(step), ["thread/items/list"]);
    let mut asked = json!({"threadId": ID, "limit": 100, "sortDirection": "desc",
        "deferImages": true});
    assert_eq!(*read.params(), asked);

    let ours = json!({"type": "userMessage", "id": "u2", "clientId": "by-devbox",
        "content": [{"type": "text", "text": "둘째"}]});
    let running = json!({"type": "commandExecution", "id": "c", "command": "sleep 9",
        "cwd": FOLDER, "status": "inProgress", "aggregatedOutput": "ab\u{1b}[2J"});
    let page = json!({"data": [entry("t2", 40, running), entry("t2", 30, ours)],
        "nextCursor": "more"});
    let step = read.answer(page);
    assert_eq!(read.wrote(step), ["thread/items/list"]);
    asked["cursor"] = json!("more");
    assert_eq!(*read.params(), asked);

    let first = json!({"type": "userMessage", "id": "u1", "clientId": null,
        "content": [{"type": "text", "text": "첫째"}, {"type": "localImage", "path": "/a.png"}]});
    let failed = json!({"type": "commandExecution", "id": "c", "command": "false",
        "status": "failed", "exitCode": 1, "aggregatedOutput": ""});
    let mut late = entry("t1", 20, said("a1", "답"));
    late["startedAtMs"] = Value::Null;
    let page = json!({"data": [late, entry("t1", 15, failed), entry("t1", 10, first)],
        "nextCursor": null});
    let PastStep::Done(Ok(PastFound::One { talk, items, cut })) = read.answer(page) else {
        panic!("not read");
    };
    assert!(!cut);
    assert_eq!(talk.id, ID);
    assert_eq!(talk.title, "제목");
    let places: Vec<_> = items
        .iter()
        .map(|item| (item.turn.as_deref(), item.at_ms))
        .collect();
    let (one, two) = (Some("t1"), Some("t2"));
    let expected = [
        (one, Some(10)),
        (one, Some(15)),
        (one, Some(21)),
        (two, Some(30)),
        (two, Some(40)),
    ];
    assert_eq!(places, expected);
    let user = |text: &str| ChatItemBody::User {
        text: text.into(),
        instruction: None,
        images: vec![],
    };
    assert_eq!(items[0].body, user("첫째\n[그림 생략]"));
    assert_eq!(items[3].body, user("둘째"));
    let status = |at: usize| match &items[at].body {
        ChatItemBody::Command { status, .. } => *status,
        other => panic!("no command: {other:?}"),
    };
    assert_eq!(status(1), ItemStatus::Failed);
    assert_eq!(status(4), ItemStatus::Stopped);
    let ChatItemBody::Command { output, .. } = &items[4].body else {
        panic!("no command");
    };
    assert_eq!(output.text, "ab");
    assert_reads_only(&read);
}

/// Nothing else of Codex's methods is ever used.
fn assert_reads_only(read: &Read) {
    let methods = read
        .written
        .iter()
        .filter_map(|line| line["method"].as_str());
    let reads = [
        "initialize",
        "initialized",
        "thread/list",
        "thread/read",
        "thread/items/list",
    ];
    for method in methods {
        assert!(reads.contains(&method), "{method}");
    }
}

#[test]
fn only_ten_pages_are_read() {
    let mut read = Read::one();
    read.begun();
    let mut step = read.answer(json!({"thread": thread(ID, FOLDER, Value::Null, "")}));
    for page in (1..=10).rev() {
        assert_eq!(read.wrote(step), ["thread/items/list"], "{page}");
        let data = [entry("t", page, said("a", &page.to_string()))];
        step = read.answer(json!({"data": data, "nextCursor": page.to_string()}));
    }
    let PastStep::Done(Ok(PastFound::One { items, cut, .. })) = step else {
        panic!("not read: {step:?}");
    };
    assert!(cut);
    let times: Vec<_> = items.iter().filter_map(|item| item.at_ms).collect();
    assert_eq!(times, (1..=10).collect::<Vec<i64>>());
}

#[test]
fn another_thread_is_never_read() {
    let of = |id: &str, folder: &str| {
        let mut read = Read::one();
        read.begun();
        let step = read.answer(json!({"thread": thread(id, folder, Value::Null, "")}));
        assert_reads_only(&read);
        let refusal = refusal(step);
        let items = |line: &&Value| line["method"] == "thread/items/list";
        assert_eq!(read.written.iter().filter(items).count(), 0);
        refusal
    };
    assert_eq!(of(ID, "/home/user/other"), PastRefusal::OtherFolder);
    assert_eq!(of("thread-8", FOLDER), PastRefusal::NotFound);
}

#[test]
fn what_codex_refuses_or_leaves_out_is_told_apart() {
    for (said, expected) in [
        ("thread not loaded: thread-7", PastRefusal::NotFound),
        (
            "no rollout found for thread id thread-7",
            PastRefusal::NotFound,
        ),
        ("thread not found: thread-7", PastRefusal::NotFound),
        (
            "invalid thread id: invalid character",
            PastRefusal::NotFound,
        ),
        ("the disk is full", PastRefusal::Failed),
    ] {
        let mut read = Read::one();
        read.begun();
        assert_eq!(refusal(read.refuse(said)), expected, "{said}");
    }
    let mut read = Read::one();
    let old = read.answer(json!({"userAgent": "devbox/0.100.0 (linux)"}));
    assert_eq!(refusal(old), PastRefusal::Failed);
    let mut read = Read::one();
    assert_eq!(refusal(read.answer(json!("?"))), PastRefusal::Failed);
    let mut read = Read::list(None);
    read.begun();
    let step = read.reader.step(ProbeInput::Ended { stderr: "gone" });
    assert_eq!(refusal(step), PastRefusal::Failed);
}

#[test]
fn a_preview_never_ends_in_part_of_a_token() {
    let url = format!(
        "https://example.org/{}?key=ghp_{}",
        "x".repeat(48),
        "a1B2".repeat(9)
    );
    let t = thread(ID, FOLDER, Value::Null, &url);
    let mut list = Read::list(None);
    list.begun();
    let (talks, _) = talks(list.answer(json!({"data":[t]})));
    assert!(talks[0].title.is_empty());
    let mut read = Read::one();
    read.begun();
    let step = read.answer(json!({"thread":t}));
    read.wrote(step);
    let PastStep::Done(Ok(PastFound::One { talk, .. })) = read.answer(json!({"data":[]})) else {
        panic!()
    };
    assert!(talk.title.is_empty());
}

fn history(data: Vec<Value>) -> Vec<PastItem> {
    let mut read = Read::one();
    read.begun();
    let step = read.answer(json!({"thread":thread(ID,FOLDER,Value::Null,"")}));
    read.wrote(step);
    let PastStep::Done(Ok(PastFound::One { items, cut, .. })) = read.answer(json!({"data":data}))
    else {
        panic!()
    };
    assert!(!cut);
    items
}

#[test]
fn missing_entries_and_an_image_alone_are_visible() {
    let picture =
        json!({"type":"userMessage","id":"u","content":[{"type":"image","url":"hidden"}]});
    let items = history(vec![
        entry("t", 3, said("a", "답")),
        json!({}),
        entry("t", 2, json!({})),
        entry("t", 1, picture),
    ]);
    assert!(matches!(&items[0].body, ChatItemBody::User{text,..} if text=="[그림 생략]"));
    assert_eq!(items.len(), 3);
    assert!(matches!(&items[2].body,ChatItemBody::Notice{text,..} if text.contains('2')));
}

#[test]
fn a_command_needs_an_end_and_an_answer_keeps_no_questions() {
    let mut data = vec![entry(
        "t",
        4,
        json!({"type":"agentMessage","id":"a","text":"답","questions":[{"title":"why"}]}),
    )];
    for state in [json!("completed"), json!("future"), Value::Null] {
        data.push(entry(
            "t",
            1,
            json!({"type":"commandExecution","id":"c","command":"ls","status":state}),
        ));
    }
    let items = history(data);
    for (i, want) in [ItemStatus::Stopped, ItemStatus::Stopped, ItemStatus::Done]
        .into_iter()
        .enumerate()
    {
        assert!(
            matches!(&items[i].body,ChatItemBody::Command{status,..} if *status==want),
            "{:?}",
            items[i]
        );
    }
    assert!(
        matches!(&items[3].body,ChatItemBody::Answer{text,questions} if text=="답" && questions.is_empty())
    );
}
