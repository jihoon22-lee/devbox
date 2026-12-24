//! A conversation with a marker in each kind of text it can hold, for the tests that look in the
//! places where none of it may be. Each kind has its own, so that a marker that is found names
//! where it came from.

use super::chat::*;
use devbox_cli::client::Client;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};

pub const INSTRUCTION: &str = "PRIVATE-instruction";
pub const ANSWER: &str = "PRIVATE-answer";
pub const TITLE: &str = "PRIVATE-title";
pub const FOLDER: &str = "PRIVATE-folder";
pub const COMMAND: &str = "PRIVATE-command";
pub const STDERR: &str = "PRIVATE-stderr";
pub const ERROR: &str = "PRIVATE-error";
/// What the user types into a secret field of a question.
pub const SECRET: &str = "PRIVATE-secret";

/// What is stored for the user to read. The secret is not.
pub const STORED: [&str; 7] = [INSTRUCTION, ANSWER, TITLE, FOLDER, COMMAND, STDERR, ERROR];

/// How many times [`walk`] starts the tool.
pub const LAUNCHES: u32 = 3;

/// A conversation that is over.
pub struct Walked {
    pub id: String,
    /// The tool's own number of it.
    conversation: String,
}

impl Walked {
    /// No line of `text` tells what was said or which conversation of the tool's it was.
    pub fn untold(&self, place: &str, text: &[u8]) {
        for line in text.split(|byte| *byte == b'\n') {
            let shown = String::from_utf8_lossy(line).replace('\0', " ");
            let told = found(line);
            assert!(told.is_empty(), "{place}: {shown}");
            assert!(!shown.contains(&self.conversation), "{place}: {shown}");
        }
    }
}

/// The markers that `text` holds.
pub fn found(text: &[u8]) -> Vec<&'static str> {
    let holds = |marker: &&str| {
        text.windows(marker.len())
            .any(|part| part == marker.as_bytes())
    };
    STORED.into_iter().chain([SECRET]).filter(holds).collect()
}

/// A tool that says something of every kind, asks twice and fails, and is still busy after that.
fn talkative() -> Value {
    let item = |key: &str, open: bool, body: Value| {
        let value = json!({"key":key,"turn":"$turn","open":open,"body":body});
        event("item", value)
    };
    let asks = |key: &str, ask: Value, answers: &[&str]| {
        let body = json!({"kind":"request","id":key,"ask":ask,"answers":answers,
            "complete":true,"state":{"type":"open"}});
        json!({"key":key,"turn":"g1-t1","open":true,"body":body})
    };
    let field = |name: &str, secret: bool| {
        json!({"name":name,"label":name,"kind":"text","options":[],"preset":[],
            "required":true,"other":false,"secret":secret})
    };
    let output = json!({"text":ANSWER,"leftOut":0});
    let command = json!({"kind":"command","command":COMMAND,"output":output,"status":"running"});
    let approval = json!({"type":"permission","action":"command","subject":COMMAND});
    let question = json!({"type":"question","text":ANSWER,
        "fields":[field("plain", false), field("token", true)]});
    let failed = json!({"type":"failed","reason":"other","message":ERROR});
    json!([
        {"on":"instruct","do":[
            accepted(),
            turn_started(),
            {"stderr":STDERR},
            item("answer", true, json!({"kind":"answer","text":"","questions":[]})),
            event("append", json!({"key":"answer","text":ANSWER})),
            item("command", true, command),
            event("item", asks("approval", approval, &["allowOnce", "refuse"])),
        ]},
        {"on":"answer","do":[
            event("requestClosed", json!({"request":"approval"})),
            event("item", asks("question", question, &[])),
        ]},
        {"on":"answer","do":[
            event("requestClosed", json!({"request":"question"})),
            event("turnEnded", json!({"turn":"g1-t1","end":failed})),
        ]},
        {"on":"instruct","do":[accepted(), turn_started()]},
    ])
}

/// Answers the request `key` as soon as it is shown.
async fn answer(client: &Client, id: &str, key: &str, answer: Value) {
    let shown = |items: &[Value]| {
        let item = items.iter().find(|item| item["body"]["id"] == key)?;
        (item["body"]["state"]["type"] == "open").then(|| item["shown"].clone())
    };
    let items = items_when(client, id, |items| shown(items).is_some()).await;
    let params = json!({"id":id,"generation":1,"request":key,"shown":shown(&items),
        "answer":answer});
    call(client, "agents.respond", params).await;
}

/// Kills the tool, as a lack of memory would, and waits until its host is gone as well.
async fn tool_dies(chat: &Chat, client: &Client, id: &str) {
    for tool in chat.tools() {
        kill(Pid::from_raw(tool), Signal::SIGKILL).expect("the tool");
    }
    task_when(client, id, |task| task["chat"]["process"] == "off").await;
}

/// The host has read the start file of `generation`, which holds the folder and the tool's line,
/// and removed it.
fn no_start_file(chat: &Chat, id: &str, generation: u32) {
    let file = chat.daemon.paths.host_start_file(id, generation);
    assert!(!file.exists(), "{}", file.display());
}

/// Starts, approves, answers a question, sees the turn fail, does not end the next one, sees the
/// tool die, opens it again, fails to open it a third time, and ends the conversation. The tool
/// runs [`LAUNCHES`] times.
/// The folder of `chat` must be named with [`FOLDER`].
pub async fn walk(chat: &Chat, client: &Client) -> Walked {
    assert!(chat.folder.ends_with(FOLDER));
    chat.write_script(talkative());
    let mut request = chat.request(INSTRUCTION);
    request["title"] = json!(TITLE);
    let id = start(client, request).await;
    let allow = json!({"type":"choice","choice":"allowOnce"});
    answer(client, &id, "approval", allow).await;
    no_start_file(chat, &id, 1);
    let fields = json!([{"name":"plain","values":[ANSWER]},{"name":"token","values":[SECRET]}]);
    let fields = json!({"type":"fields","fields":fields});
    answer(client, &id, "question", fields).await;
    items_when(client, &id, |items| {
        items
            .iter()
            .any(|item| item["body"]["text"].as_str().is_some_and(|it| it == ERROR))
    })
    .await;

    submit(client, &id, INSTRUCTION, "send").await;
    turn_open(chat).await;
    // Ending it is not confirmed: the daemon logs that it named what runs, and no more.
    let left = refused(client, "agents.close", json!({"id":id,"stopRunning":false})).await;
    assert_eq!(left.0, "agents.work_running");
    // What the next tools do; this one has read its script.
    chat.write_script(json!([]));
    tool_dies(chat, client, &id).await;

    let reopen = |generation: u32| json!({"id":id,"generation":generation});
    call(client, "agents.reopen", reopen(1)).await;
    task_when(client, &id, |task| {
        task["chat"]["generation"] == 2 && task["chat"]["process"] == "on"
    })
    .await;
    no_start_file(chat, &id, 2);
    let cannot = vec![json!({"stderr":STDERR}), json!({"exit":4})];
    chat.write_script(on("open", cannot));
    tool_dies(chat, client, &id).await;

    call(client, "agents.reopen", reopen(2)).await;
    task_when(client, &id, |task| {
        task["chat"]["generation"] == LAUNCHES && task["chat"]["process"] == "off"
    })
    .await;
    no_start_file(chat, &id, LAUNCHES);
    let record = chat.record().await;
    let failure = &record["failure"];
    assert_eq!(failure["why"]["message"], STDERR, "{failure}");
    let conversation = record["conversation"]["id"].as_str().expect("the tool's");
    let conversation = conversation.to_owned();
    let closed = ends(client, "agents.close", &id, false).await;
    assert_eq!(closed["state"], "closed");
    let received = chat.received();
    assert!(
        received
            .iter()
            .any(|line| line.to_string().contains(SECRET)),
        "the tool got the secret"
    );
    Walked { id, conversation }
}
