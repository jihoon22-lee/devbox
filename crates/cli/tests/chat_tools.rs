//! What each of the six tools has to do in a conversation: ten columns, looked at with a real
//! daemon, real hosts and the scripted tool of each. What a test of one tool shows already is
//! named in the table and not written a second time, and of what a tool cannot do the answer is
//! looked at that says so.

mod support;

use Cell::*;
use devbox_cli::client::Client;
use serde_json::{Value, json};
use support::{
    acp::{ANTIGRAVITY, Acp, AcpChat, OPENCODE},
    chat::*,
    claude::Claude,
    codex::Codex,
    hosts::gone,
    rpc::{OMP, PI, Rpc, RpcChat},
    settings::*,
    shown::*,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Claude,
    Codex,
    OpenCode,
    Antigravity,
    Pi,
    Omp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cell {
    /// The column runs with this tool.
    Runs,
    /// The tool cannot do it, and the column looks at the answer that says so.
    Cannot,
    /// This file has this test.
    In(&'static str, &'static str),
}

const CLAUDE: &str = include_str!("chat_claude.rs");
const CODEX: &str = include_str!("chat_codex.rs");
const ACP: &str = include_str!("chat_acp.rs");
const ACP_FOLDER: &str = include_str!("chat_acp_folder.rs");
const RPC: &str = include_str!("chat_rpc.rs");
const RPC_FOLDER: &str = include_str!("chat_rpc_folder.rs");

/// 1. Two instructions go one after the other, once each.
/// 2. The tool does not start before the settings of the folder are answered for.
/// 3. An allowed command runs once. A refused one does not, nor does one a late answer allows.
/// 4. The answer to a question reaches the tool as it was given. A cancelled one shows why.
/// 5. What steers a turn goes in once, and what was reserved goes out once after the turn.
/// 6. A stop ends the running command, and the next instruction is heard.
/// 7. An answer goes on when only the daemon starts again.
/// 8. A killed tool opens the same conversation, and no instruction is sent again.
/// 9. The model changes, the conversation is compacted and says how full the context is.
/// 10. What still runs is named before the end, and nothing is left after it.
#[rustfmt::skip]
const TABLE: [(Tool, [Cell; 10]); 6] = [
    (Tool::Claude, [
        Runs,
        In(CLAUDE, "a_folder_is_asked_about_before_claude_starts"),
        Runs, Runs, Runs, Runs,
        In(CLAUDE, "a_claude_conversation_survives_a_daemon_restart"),
        In(CLAUDE, "a_killed_claude_opens_the_same_conversation"),
        Runs,
        In(CLAUDE, "work_left_behind_is_named_before_the_end"),
    ]),
    (Tool::Codex, [
        Runs,
        In(CODEX, "a_folder_cannot_widen_the_permission"),
        Runs, Runs, Runs, Runs,
        In(CODEX, "a_codex_conversation_survives_a_daemon_restart"),
        In(CODEX, "a_killed_codex_opens_the_same_thread"),
        Runs, Runs,
    ]),
    (Tool::OpenCode, [
        Runs,
        In(ACP_FOLDER, "nothing_starts_before_the_folder_is_answered_for"),
        Runs, Runs, Runs, Runs, Runs,
        In(ACP, "a_killed_tool_opens_the_same_conversation"),
        Runs,
        In(ACP, "work_left_behind_is_named_before_the_end"),
    ]),
    (Tool::Antigravity, [
        Runs,
        In(ACP_FOLDER, "nothing_starts_before_the_folder_is_answered_for"),
        Runs, Runs, Runs, Runs, Runs,
        In(ACP, "a_killed_tool_opens_the_same_conversation"),
        Runs,
        In(ACP, "work_left_behind_is_named_before_the_end"),
    ]),
    (Tool::Pi, [
        Runs,
        In(RPC_FOLDER, "nothing_starts_before_the_folder_is_answered_for"),
        Cannot, Runs, Runs, Runs, Runs,
        In(RPC, "a_killed_tool_opens_the_same_conversation"),
        Runs, Cannot,
    ]),
    (Tool::Omp, [
        Runs,
        In(RPC_FOLDER, "nothing_starts_before_the_folder_is_answered_for"),
        In(RPC, "an_allowed_command_runs_once_and_a_refused_one_never"),
        Runs, Runs, Runs, Runs,
        In(RPC, "a_killed_tool_opens_the_same_conversation"),
        Runs,
        In(RPC, "a_service_omp_left_is_named_before_the_end"),
    ]),
];

/// The tools a column runs with, and whether they can do what it is about.
fn column(number: usize) -> impl Iterator<Item = (Tool, bool)> {
    TABLE.iter().filter_map(move |(tool, cells)| {
        let cell = cells[number - 1];
        (!matches!(cell, In(..))).then_some((*tool, cell == Runs))
    })
}

#[test]
fn every_test_the_table_names_is_there() {
    for (tool, cells) in TABLE {
        for cell in cells {
            let In(file, name) = cell else { continue };
            let test = format!("#[tokio::test]\nasync fn {name}(");
            assert!(file.contains(&test), "{tool:?}: {name}");
        }
    }
}

/// The scripted Codex has one model of its own, which leaves nothing to change to.
fn codex_model(id: &str, usual: bool) -> Value {
    json!({"id":id,"model":id,"displayName":id,"hidden":false,"isDefault":usual,
        "defaultReasoningEffort":"medium",
        "supportedReasoningEfforts":[{"reasoningEffort":"medium","description":""}]})
}

/// A daemon with the scripted tool.
enum Scripted {
    Claude(Claude),
    Codex(Codex),
    Acp(AcpChat),
    Rpc(RpcChat),
}

impl Scripted {
    fn launched(tool: Tool) -> Self {
        let acp = |tool: Acp| Self::Acp(AcpChat::launched(tool, json!({})));
        let rpc = |tool: Rpc| Self::Rpc(RpcChat::launched(tool, json!({})));
        match tool {
            Tool::Claude => Self::Claude(Claude::launched(json!({}))),
            Tool::Codex => {
                let models = [codex_model("m1", true), codex_model("m2", false)];
                Self::Codex(Codex::launched(json!({"models":models})))
            }
            Tool::OpenCode => acp(OPENCODE),
            Tool::Antigravity => acp(ANTIGRAVITY),
            Tool::Pi => rpc(PI),
            Tool::Omp => rpc(OMP),
        }
    }

    fn chat(&self) -> &Chat {
        match self {
            Self::Claude(one) => &one.chat,
            Self::Codex(one) => &one.chat,
            Self::Acp(one) => &one.chat,
            Self::Rpc(one) => &one.chat,
        }
    }

    async fn restart(&mut self) -> Client {
        let chat = match self {
            Self::Claude(one) => &mut one.chat,
            Self::Codex(one) => &mut one.chat,
            Self::Acp(one) => &mut one.chat,
            Self::Rpc(one) => &mut one.chat,
        };
        chat.terminate(PATIENCE).await;
        chat.relaunch();
        chat.daemon.client().await
    }

    /// A start with the permission that has the tool ask, where it has one.
    fn request(&self, prompt: &str) -> Value {
        match self {
            Self::Claude(one) => one.request(prompt),
            Self::Codex(one) => one.request(prompt),
            Self::Acp(one) => one.asking(prompt),
            Self::Rpc(one) => one.request(prompt),
        }
    }

    fn received(&self) -> Vec<Value> {
        match self {
            Self::Claude(one) => one.received(),
            Self::Codex(one) => one.received(),
            Self::Acp(one) => one.received(),
            Self::Rpc(one) => one.received(),
        }
    }

    /// The text of each instruction the tool was given, in their order.
    fn told(&self) -> Vec<String> {
        match self {
            Self::Claude(one) => one.told(),
            Self::Codex(one) => one.told(),
            Self::Acp(one) => one.told(),
            Self::Rpc(one) => one.told(),
        }
    }

    fn tools(&self) -> Vec<i32> {
        match self {
            Self::Claude(one) => one.tools(),
            Self::Codex(one) => one.servers(),
            Self::Acp(one) => one.tools(),
            Self::Rpc(one) => one.tools(),
        }
    }
}

async fn answer(client: &Client, id: &str, shown: &Value, answer: Value) {
    let params = json!({"id":id,"generation":1,"request":shown["body"]["id"],
        "shown":shown["shown"],"answer":answer});
    call(client, "agents.respond", params).await;
}

fn choice(choice: &str) -> Value {
    json!({"type":"choice","choice":choice})
}

/// The refusal a card offers.
fn refusal(shown: &Value) -> &str {
    let answers = shown["body"]["answers"].as_array().expect("answers");
    let mut answers = answers.iter().filter_map(Value::as_str);
    let refusal = answers.find(|answer| answer.starts_with("refuse"));
    refusal.expect("a refusal")
}

/// Allows the command the tool asks about, where it asks.
async fn allow(tool: Tool, client: &Client, id: &str) {
    if tool != Tool::Pi {
        let shown = card(client, id).await;
        answer(client, id, &shown, choice("allowOnce")).await;
    }
}

/// A turn that lasts `seconds`. Claude and omp spend them in a command they ask about: Claude
/// takes in what steers a turn behind a command, not in the middle of an answer.
async fn long(run: &Scripted, tool: Tool, client: &Client, seconds: u32) -> (String, String) {
    let word = if tool == Tool::Claude {
        "run: sleep"
    } else {
        "slow:"
    };
    let words = format!("{word} {seconds}");
    let id = start(client, run.request(&words)).await;
    if matches!(tool, Tool::Claude | Tool::Omp) {
        allow(tool, client, &id).await;
    }
    let taken = |rows: &[String]| rows.iter().any(|row| row.ends_with(":accepted"));
    run.chat().rows_when(taken).await;
    (id, words)
}

/// The last answer of the tool.
async fn last(client: &Client, id: &str) -> String {
    let mut said = said(client, id).await;
    said.retain(|(kind, _)| kind == "answer");
    said.pop().expect("an answer").1
}

#[tokio::test]
async fn two_instructions_go_one_after_the_other() {
    for (tool, _) in column(1) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("one")).await;
        state(&client, &id, "idle").await;
        submit(&client, &id, "two", "send").await;
        accepted_as(run.chat(), "two").await;
        state(&client, &id, "idle").await;
        let both = [exchange("one", "echo: one"), exchange("two", "echo: two")];
        assert_eq!(said(&client, &id).await, both.concat(), "{tool:?}");
        assert_eq!(run.told(), ["one", "two"], "{tool:?}");
        let rows = run.chat().rows().await;
        let accepted = rows.iter().filter(|row| row.ends_with(":accepted"));
        assert_eq!((rows.len(), accepted.count()), (2, 2), "{tool:?} {rows:?}");
    }
}

#[tokio::test]
async fn a_command_runs_only_as_it_was_answered() {
    const MARK: &str = "run: echo x >> marker";
    for (tool, can) in column(3) {
        let run = Scripted::launched(tool);
        let marker = run.chat().folder.join("marker");
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request(MARK)).await;
        if !can {
            // It has no way of asking, says so, and none can be chosen.
            state(&client, &id, "idle").await;
            let read = conversation(&client, &id).await;
            let offered = read["permissions"].as_array().expect("permissions");
            let offered: Vec<_> = offered.iter().map(|one| &one["value"]).collect();
            assert_eq!(offered, [&json!("unasked")], "{tool:?}");
            let profile = json!({"profile":read["tool"]});
            let ready = call(&client, "agents.capabilities", profile).await;
            let support = ready["support"].as_array().expect("support");
            assert!(support.contains(&json!(["approval", "no"])), "{ready}");
            let mut asks = run.request(MARK);
            asks["settings"] = json!({"permission":"ask"});
            let (code, _) = refused(&client, "agents.start", asks).await;
            assert_eq!(code, "agents.setting_unknown", "{tool:?}");
            let shown = items(&client, &id).await;
            assert!(of_kind(&shown, "request").is_empty(), "{shown:?}");
            assert_eq!(std::fs::read_to_string(&marker).expect("ran"), "x\n");
            continue;
        }
        let shown = card(&client, &id).await;
        answer(&client, &id, &shown, choice(refusal(&shown))).await;
        state(&client, &id, "idle").await;
        let late = response(&id, &shown, "allowOnce");
        let (code, _) = refused(&client, "agents.respond", late).await;
        assert_eq!(code, "agents.request_closed", "{tool:?}");
        assert!(!marker.exists(), "{tool:?}");

        let again = submission(&id, "again", text(MARK), "send");
        call(&client, "agents.submit", again).await;
        let shown = card(&client, &id).await;
        answer(&client, &id, &shown, choice("allowOnce")).await;
        state(&client, &id, "idle").await;
        let again = response(&id, &shown, "allowOnce");
        let (code, _) = refused(&client, "agents.respond", again).await;
        assert_eq!(code, "agents.request_closed", "{tool:?}");
        let ran = std::fs::read_to_string(&marker).expect("the command ran");
        assert_eq!(ran, "x\n", "{tool:?}");
    }
}

/// A value for each field of a question: the first choice, or one's own words.
fn filled(shown: &Value) -> Value {
    let fields = shown["body"]["ask"]["fields"].as_array().expect("fields");
    if fields.is_empty() {
        return choice("accept");
    }
    let values = fields.iter().map(|field| {
        let value = match (&field["options"][0]["value"], field["kind"].as_str()) {
            (Value::String(first), _) => first.as_str(),
            (_, Some("number")) => "7",
            _ => "내 말",
        };
        json!({"name":field["name"],"values":[value]})
    });
    json!({"type":"fields","fields":values.collect::<Vec<_>>()})
}

/// Where the line of an answer has what was filled in, and that for `filled`.
fn heard(tool: Tool) -> (&'static str, Value) {
    match tool {
        Tool::Claude => (
            "/line/response/response/updatedInput/answers",
            json!({"Which database should we use?":"SQLite","Which features do you want?":"Auth"}),
        ),
        Tool::Codex => (
            "/line/result/answers",
            json!({"q1":{"answers":["빨강"]},"q2":{"answers":["내 말"]}}),
        ),
        Tool::OpenCode => ("/line/result/content", json!({"q0":"bun"})),
        // It knows a choice by its number.
        Tool::Antigravity => ("/line/result/content", json!({"q1":"1"})),
        Tool::Pi => ("/confirmed", json!(true)),
        Tool::Omp => (
            "/data",
            json!({"days":7,"db":"sqlite","extra":["logs"],"note":"내 말"}),
        ),
    }
}

/// The note that a turn was stopped.
fn stopped() -> Value {
    json!({"code":"turnStopped","kind":"notice","level":"info","text":""})
}

/// What the scripted tool makes of a question that was cancelled.
fn cancelled(tool: Tool) -> Value {
    let answer = |text: &str| json!({"kind":"answer","questions":[],"text":text});
    match tool {
        Tool::Claude => answer("not done"),
        Tool::Codex => answer("echo: ask"),
        // Its turn ends with a cancelled question.
        Tool::OpenCode => stopped(),
        Tool::Antigravity => answer("answered: null"),
        Tool::Pi => answer("confirmed: false"),
        Tool::Omp => answer("answers: {}"),
    }
}

#[tokio::test]
async fn a_question_is_answered_as_given_and_can_be_cancelled() {
    for (tool, _) in column(4) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("ask")).await;
        let shown = card(&client, &id).await;
        let given = filled(&shown);
        answer(&client, &id, &shown, given.clone()).await;
        state(&client, &id, "idle").await;
        let (at, values) = heard(tool);
        let filled_in = || {
            let received = run.received().into_iter();
            let values = received.filter_map(|line| line.pointer(at).cloned());
            values.collect::<Vec<_>>()
        };
        assert_eq!(filled_in(), std::slice::from_ref(&values), "{tool:?}");

        submit(&client, &id, "ask", "send").await;
        let shown = card(&client, &id).await;
        let refusal = choice(refusal(&shown));
        answer(&client, &id, &shown, refusal.clone()).await;
        state(&client, &id, "idle").await;
        let rows = items(&client, &id).await;
        let cards = of_kind(&rows, "request").into_iter();
        let states: Vec<_> = cards.map(|card| card["state"].clone()).collect();
        let answered = |answer| json!({"type":"answered","answer":answer});
        assert_eq!(states, [answered(given), answered(refusal)], "{tool:?}");
        let last = rows.last().expect("an end");
        assert_eq!(last["body"], cancelled(tool), "{tool:?}");
        assert!(!filled_in()[1..].contains(&values), "{tool:?}");

        // A stop makes the question void, and says so.
        let again = submission(&id, "again", text("ask"), "send");
        call(&client, "agents.submit", again).await;
        let shown = card(&client, &id).await;
        let stop = json!({"id":id,"generation":1,"what":{"type":"turn","turn":shown["turn"]}});
        call(&client, "agents.interrupt", stop).await;
        state(&client, &id, "idle").await;
        let rows = items(&client, &id).await;
        let end = rows.last_chunk::<2>().expect("an end");
        assert_eq!(end[0]["body"]["state"], json!({"type":"gone"}), "{tool:?}");
        assert_eq!(end[1]["body"], stopped(), "{tool:?}");
    }
}

#[tokio::test]
async fn a_steer_goes_into_the_turn_and_a_reservation_behind_it() {
    for (tool, _) in column(5) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let (id, first) = long(&run, tool, &client, 4).await;
        let open = |read: &Value| read["turn"]["id"].is_string();
        let read = conversation_when(&client, &id, open).await;
        let turn = read["turn"]["id"].as_str().expect("turn");
        submit(&client, &id, "later", "queue").await;
        submit(&client, &id, "aside", &format!("steer:{turn}")).await;
        accepted_as(run.chat(), "later").await;
        state(&client, &id, "idle").await;
        assert_eq!(run.told(), [&first, "aside", "later"], "{tool:?}");
        let rows = run.chat().rows().await;
        let accepted = rows.iter().filter(|row| row.ends_with(":accepted"));
        assert_eq!((rows.len(), accepted.count()), (3, 3), "{tool:?} {rows:?}");
        let items = items(&client, &id).await;
        let of = |words: &str| {
            let mut sent = items
                .iter()
                .filter(|item| item["body"]["kind"] == "user" && item["body"]["text"] == words);
            let turn = sent.next().expect(words)["turn"].clone();
            assert!(sent.next().is_none(), "{tool:?}: {words} once");
            turn
        };
        assert_eq!(of("aside"), json!(turn), "{tool:?}");
        assert_ne!(of("later"), json!(turn), "{tool:?}");
        assert_eq!(last(&client, &id).await, "echo: later", "{tool:?}");
    }
}

#[tokio::test]
async fn a_stop_ends_the_command_and_the_next_instruction_is_heard() {
    for (tool, _) in column(6) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("run: sleep 28")).await;
        allow(tool, &client, &id).await;
        until("it runs", || run.chat().processes("28").len() == 1).await;
        let running = run.chat().processes("28")[0];
        let turn = conversation(&client, &id).await["turn"]["id"].clone();
        let stop = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
        call(&client, "agents.interrupt", stop).await;
        gone(running).await;
        state(&client, &id, "idle").await;
        submit(&client, &id, "next", "send").await;
        accepted_as(run.chat(), "next").await;
        state(&client, &id, "idle").await;
        assert_eq!(last(&client, &id).await, "echo: next", "{tool:?}");
        assert_eq!(run.told(), ["run: sleep 28", "next"], "{tool:?}");
    }
}

#[tokio::test]
async fn an_answer_goes_on_when_only_the_daemon_starts_again() {
    for (tool, _) in column(7) {
        let mut run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let (id, words) = long(&run, tool, &client, 6).await;
        turn_open(run.chat()).await;
        let before = (run.chat().hosts(), run.tools());
        assert_eq!((before.0.len(), before.1.len()), (1, 1), "{tool:?}");
        drop(client);
        let client = run.restart().await;
        let task = state(&client, &id, "idle").await;
        assert_eq!((run.chat().hosts(), run.tools()), before, "{tool:?}");
        assert_eq!(run.told(), [words], "{tool:?}");
        assert_eq!(task["attention"]["kind"], "idle", "{tool:?} {task}");
        let whole = match tool {
            Tool::Pi | Tool::Omp => "done".to_owned(),
            _ => (0..60).map(|tick| format!("tick{tick} ")).collect(),
        };
        assert_eq!(last(&client, &id).await, whole, "{tool:?}");
    }
}

#[tokio::test]
async fn the_model_changes_and_the_conversation_is_compacted() {
    for (tool, _) in column(9) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("hi")).await;
        state(&client, &id, "idle").await;
        let listed = |read: &Value| read["models"].is_array();
        let read = conversation_when(&client, &id, listed).await;
        let models = read["models"].as_array().expect("models");
        let model = models.last().expect("a model")["value"].clone();
        assert_ne!(read["reported"]["model"], model, "{tool:?}");
        configure(&client, &id, set("model", model.clone()), json!({})).await;
        submit(&client, &id, "next", "send").await;
        accepted_as(run.chat(), "next").await;
        state(&client, &id, "idle").await;
        let read = conversation(&client, &id).await;
        assert_eq!(read["reported"]["model"], model, "{tool:?}");
        assert!(settled(&read), "{tool:?} {read}");
        let used = &read["context"];
        assert!(
            used["size"].is_u64() && used["used"].is_u64(),
            "{tool:?} {used}"
        );

        let compact = json!({"id":id,"generation":read["generation"]});
        call(&client, "agents.compact", compact).await;
        let compacted = |items: &[Value]| {
            let done =
                |item: &&Value| item["body"]["kind"] == "compaction" && item["open"] == false;
            items.iter().filter(done).count() == 1
        };
        items_when(&client, &id, compacted).await;
        state(&client, &id, "idle").await;
        assert_eq!(last(&client, &id).await, "echo: next", "{tool:?}");
    }
}

#[tokio::test]
async fn what_is_left_is_named_before_the_end() {
    for (tool, can) in column(10) {
        let run = Scripted::launched(tool);
        let client = run.chat().daemon.client().await;
        // Codex has a word for it. In Pi it is a command that nobody waits for.
        let words = if can {
            "stay: 27"
        } else {
            "run: sleep 27 > /dev/null 2>&1 &"
        };
        let id = start(&client, run.request(words)).await;
        state(&client, &id, "idle").await;
        until("it runs", || run.chat().processes("27").len() == 1).await;
        let read = conversation(&client, &id).await;
        assert_eq!(read["features"]["work"], can, "{tool:?}");
        if !can {
            // Pi does not tell it, so the conversation cannot show it. The processes do.
            assert_eq!(read["work"], Value::Null, "{tool:?}");
        }
        let left = still_runs(&client, "agents.close", &id).await;
        let named = json!({"turn":false,"items":["sleep 27"],"total":1,"known":true});
        assert_eq!(left, named, "{tool:?}");
        let mut running = run.chat().processes("27");
        running.extend(run.tools());
        ends(&client, "agents.close", &id, true).await;
        for pid in running {
            gone(pid).await;
        }
        assert_eq!(run.chat().hosts(), Vec::<i32>::new(), "{tool:?}");
    }
}
