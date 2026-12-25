//! The pieces without a tool: tables, no traces.

mod dialogs;
mod grown;
mod handed;
mod lists;
mod pipe;
mod probe;
mod settings;

use super::fail::{self, reason};
use super::grown::Grown;
use super::handed::Handed;
use super::pipe::{After, Pipe, Why};
use super::settings::Settings;
use super::wire::{self, Line};
use super::{Complaint, Record};
use crate::adapter::{Conversation, FailReason, Family, Kept, Place, Step, tool};
use crate::model::SettingKey;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[test]
fn only_an_object_with_a_type_is_a_line() {
    for read in [r#"{"type":"agent_start"}"#, r#"  {"type":"agent_start"}"#] {
        let line = Line::parse(read.as_bytes()).expect(read);
        assert_eq!(line.kind, "agent_start");
    }
    for dropped in [
        "",
        "null",
        "[]",
        r#"["agent_settled"]"#,
        "7",
        r#""agent_start""#,
        r#"{"type":"agent_st"#,
        "{}",
        r#"{"type":7}"#,
    ] {
        assert!(Line::parse(dropped.as_bytes()).is_none(), "{dropped}");
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Response {
    #[serde(deserialize_with = "wire::odd")]
    success: bool,
    #[serde(deserialize_with = "wire::odd")]
    error: Option<String>,
    #[serde(deserialize_with = "wire::odd")]
    count: Option<u64>,
}

#[test]
fn a_field_of_another_type_is_left_out_and_the_rest_is_read() {
    let line = br#"{"type":"response","success":true,"error":{"a":1},"count":"x"}"#;
    let read: Response = Line::parse(line).expect("a line").read();
    assert!(read.success);
    assert_eq!((read.error, read.count), (None, None));
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    #[serde(deserialize_with = "wire::said")]
    content: String,
}

#[test]
fn content_is_read_as_text() {
    let parts = json!([
        {"type": "text", "text": "a"},
        {"type": "image", "data": "x", "text": "no"},
        7,
        ["text", "no"],
        {"type": "text", "text": "b"},
    ]);
    for (content, text) in [
        (json!("one"), "one"),
        (parts, "a\nb"),
        (json!({"type": "text", "text": "a"}), ""),
        (Value::Null, ""),
    ] {
        let line = json!({"type": "message_end", "content": content}).to_string();
        let read: Message = Line::parse(line.as_bytes()).expect("a line").read();
        assert_eq!(read.content, text, "{line}");
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Named {
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Titled {
    #[serde(deserialize_with = "wire::odd")]
    title: String,
    #[serde(deserialize_with = "wire::odd")]
    named: Named,
    #[serde(deserialize_with = "wire::said")]
    content: String,
}

#[test]
fn half_a_surrogate_pair_does_not_empty_a_text() {
    let read = |line: &str| -> Titled { Line::parse(line.as_bytes()).expect("a line").read() };
    let cut = read(
        r#"{"type":"x","title":"cut \ud83d","named":{"name":"\ude00 end"},"content":"a\ud83d\ud83d\ude00"}"#,
    );
    assert_eq!(cut.title, "cut \u{fffd}");
    assert_eq!(cut.named.name, "\u{fffd} end");
    assert_eq!(cut.content, "a\u{fffd}\u{1f600}");

    let whole = read(
        r#"{"type":"x","title":"\ud83d\ude00 \\ud83d","content":[{"type":"text","text":"one"},{"type":"text","text":"two \ud83d"}]}"#,
    );
    // A backslash that is text, not an escape, stays.
    assert_eq!(whole.title, "\u{1f600} \\ud83d");
    assert_eq!(whole.content, "one\ntwo \u{fffd}");
}

#[test]
fn the_end_of_a_complaint_is_kept() {
    let mut complaint = Complaint::default();
    complaint.push("first".as_bytes());
    // 5,002 bytes, so that the cut falls inside a character.
    complaint.push(format!("{}끝 ", "가".repeat(1665) + "abc").as_bytes());
    let text = complaint.text();
    assert!(text.len() <= 4096, "{}", text.len());
    assert!(text.len() > 4000);
    assert!(text.starts_with('가') && text.ends_with("abc끝"));
}

#[test]
fn a_message_is_cleaned_and_bounded() {
    assert_eq!(super::message("\u{1b}[31mred\u{1b}[0m"), "red");
    assert_eq!(super::message(&"x".repeat(5000)).len(), 4096);
}

#[test]
fn a_failure_is_named_by_its_status_and_then_by_its_words() {
    use FailReason::{ContextFull, Network, Other, Server, SignIn, UsageLimit};
    let status = |status: u16| (Some(status), "");
    let said = |text: &'static str| (None, text);
    for ((status, text), why) in [
        (status(401), SignIn),
        (status(403), SignIn),
        (status(413), ContextFull),
        (status(402), UsageLimit),
        (status(429), UsageLimit),
        (status(500), Server),
        (status(599), Server),
        (said("429: slow down"), UsageLimit),
        (said("503 Service Unavailable"), Server),
        (said("Maximum context length is 32000 tokens"), ContextFull),
        (said("over the context window"), ContextFull),
        (said("this model's maximum context"), ContextFull),
        (said("too many tokens"), ContextFull),
        (said("prompt is too long"), ContextFull),
        (said("No API key found. Use /login"), SignIn),
        (said("run /login first"), SignIn),
        (said("invalid API key"), SignIn),
        (said("Unauthorized"), SignIn),
        (said("quota exceeded"), UsageLimit),
        (said("Rate limit reached"), UsageLimit),
        (said("usage limit reached"), UsageLimit),
        (said("Connection error."), Network),
        (said("Stream ended without finish_reason"), Network),
        (said("the stream closed before a reply"), Network),
        (said("socket hang up"), Network),
        (said("fetch failed"), Network),
        (said("network error"), Network),
        (said("Request timed out."), Network),
        (said("read ECONNRESET"), Network),
        ((Some(500), "maximum context length"), Server),
        ((Some(400), "maximum context length"), ContextFull),
        (said("400: {…}"), Other),
        (said("100 files changed"), Other),
        (said("4290 lines"), Other),
        (said(""), Other),
    ] {
        assert_eq!(reason(status, text), why, "{status:?} {text}");
    }
}

#[test]
fn the_name_of_a_request_file_of_omp_is_not_shown() {
    let said = "500 boom\nraw-http-request=/home/u/.omp/logs/request.json\nretry later";
    assert_eq!(fail::text(said), "500 boom\nretry later");
}

/// Every object of the saved form loads with any one field left out, except what [`Writes`]
/// keeps about a write, which is its own.
fn loads_without_any_field<T: Serialize + DeserializeOwned>(piece: &T) {
    fn objects(value: &Value, at: String, found: &mut Vec<(String, String)>) {
        let children: Vec<(String, &Value)> = match value {
            Value::Object(object) => {
                found.extend(object.keys().map(|key| (at.clone(), key.clone())));
                object
                    .iter()
                    .map(|(key, value)| (key.clone(), value))
                    .collect()
            }
            Value::Array(all) => all
                .iter()
                .enumerate()
                .map(|(n, value)| (n.to_string(), value))
                .collect(),
            _ => Vec::new(),
        };
        for (key, value) in children {
            if key != "kind" {
                objects(value, format!("{at}/{key}"), found);
            }
        }
    }
    let saved = serde_json::to_value(piece).expect("save");
    let mut fields = Vec::new();
    objects(&saved, String::new(), &mut fields);
    for (at, key) in fields {
        if key == "type" {
            continue;
        }
        let mut without = saved.clone();
        let object = without.pointer_mut(&at).expect("there");
        object.as_object_mut().expect("an object").remove(&key);
        assert!(serde_json::from_value::<T>(without).is_ok(), "{at}/{key}");
    }
}

#[test]
fn a_saved_piece_without_a_later_field_still_loads() {
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    pipe.ask(
        &mut step,
        Why::State { after: After::Open },
        "get_state",
        json!({}),
    );
    loads_without_any_field(&pipe);

    let text = || String::from("x");
    for why in [
        Why::State { after: After::Lost },
        Why::Models,
        Why::Commands,
        Why::Stats,
        Why::LastText,
        Why::Filter,
        Why::Prompt {
            instruction: text(),
            command: Some(text()),
        },
        Why::Steer {
            instruction: text(),
            command: Some(text()),
        },
        Why::Model { back: true },
        Why::Effort { back: true },
        Why::Queue,
        Why::Stop { turn: text() },
        Why::Compact,
        Why::EndWork { work: text() },
        Why::Other,
    ] {
        loads_without_any_field(&why);
    }

    let mut grown = Grown::default();
    grown.step("one\ntwo");
    loads_without_any_field(&grown);

    let mut handed = Handed::default();
    handed.sent("i", "a");
    handed.queue(&["a".into()]);
    loads_without_any_field(&handed);

    let mut settings = Settings::default();
    settings.begin(&settings::state("mock/mock-a", Some("medium")));
    settings.set(
        &mut step,
        &mut pipe,
        SettingKey::Effort,
        Some("high".into()),
    );
    loads_without_any_field(&settings);
}

#[test]
fn the_file_of_a_record_says_whether_it_is_kept() {
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("session.jsonl");
    let record = Record {
        id: "s".into(),
        file: file.clone(),
        folder: "/w".into(),
    };
    let named = serde_json::to_string(&record).expect("a record");
    let place = Place {
        folder: folder.path(),
        home: folder.path(),
        var: &|_| None,
        command: "",
    };
    let kept = |family, id: &str| {
        let conversation = Conversation {
            id: id.into(),
            used: true,
        };
        tool(family).kept(&conversation, &place)
    };
    for family in [Family::Pi, Family::Omp] {
        assert_eq!(kept(family, &named), Kept::Gone, "{family:?}");
        // Not JSON: nothing of it is read.
        std::fs::write(&file, "{").expect("owned file");
        assert_eq!(kept(family, &named), Kept::Yes(Some(file.clone())));
        std::fs::remove_file(&file).expect("owned file");
        assert_eq!(kept(family, "s"), Kept::Unknown, "{family:?}");
        // A link that leads nowhere from here may lead somewhere for the tool.
        std::os::unix::fs::symlink("nowhere", &file).expect("link");
        assert_eq!(kept(family, &named), Kept::Unknown, "{family:?}");
        std::fs::remove_file(&file).expect("owned link");
    }
}
