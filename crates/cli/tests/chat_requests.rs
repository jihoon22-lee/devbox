//! Answers to approvals and questions, and stopping, with a real daemon and the scripted tool.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use support::chat::*;

/// An open request of the turn, as the tool tells it.
fn asks(key: &str, ask: Value, answers: &[&str], complete: bool) -> Value {
    let body = json!({"kind":"request","id":key,"ask":ask,"answers":answers,
        "complete":complete,"state":{"type":"open"}});
    event(
        "item",
        json!({"key":key,"turn":"$turn","open":true,"body":body}),
    )
}

fn command(subject: &str) -> Value {
    json!({"type":"permission","action":"command","subject":subject})
}

fn approval(key: &str) -> Value {
    let answers = ["allowOnce", "refuse", "refuseAndStop"];
    asks(key, command("rm x"), &answers, true)
}

fn question(key: &str, fields: Value, complete: bool) -> Value {
    let ask = json!({"type":"question","text":"?","fields":fields});
    asks(key, ask, &[], complete)
}

fn field(name: &str, required: bool, secret: bool) -> Value {
    json!({"name":name,"label":name,"kind":"text","options":[],"preset":[],
        "required":required,"other":false,"secret":secret})
}

fn closed(key: &str) -> Value {
    event("requestClosed", json!({"request":key}))
}

fn interrupted() -> Value {
    event(
        "turnEnded",
        json!({"turn":"$turn","end":{"type":"interrupted"}}),
    )
}

/// A turn that stays open after `then`.
fn turn(then: Vec<Value>) -> Value {
    let mut actions = vec![accepted(), turn_started()];
    actions.extend(then);
    json!({"on":"instruct","do":actions})
}

fn rule(on: &str, actions: Vec<Value>) -> Value {
    json!({"on":on,"do":actions})
}

fn open(gate: &Path) {
    std::fs::write(gate, "").expect("gate");
}

/// The item of the request `key` once `ready` holds.
async fn card_when(client: &Client, id: &str, key: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let found = |items: &[Value]| {
        items
            .iter()
            .find(|item| item["body"]["id"] == key && ready(item))
            .cloned()
    };
    let items = items_when(client, id, |items| found(items).is_some()).await;
    found(&items).expect("card")
}

async fn card(client: &Client, id: &str, key: &str) -> Value {
    card_when(client, id, key, |_| true).await
}

fn response(id: &str, key: &str, shown: &Value, answer: &Value) -> Value {
    json!({"id":id,"generation":1,"request":key,"shown":shown,"answer":answer})
}

fn choice(choice: &str) -> Value {
    json!({"type":"choice","choice":choice})
}

fn filled(values: &[(&str, &str)]) -> Value {
    let fields: Vec<_> = values
        .iter()
        .map(|(name, value)| json!({"name":name,"values":[value]}))
        .collect();
    json!({"type":"fields","fields":fields})
}

async fn respond(client: &Client, id: &str, key: &str, shown: &Value, answer: Value) {
    let params = response(id, key, shown, &answer);
    call(client, "agents.respond", params).await;
}

async fn not_taken(
    client: &Client,
    id: &str,
    key: &str,
    shown: &Value,
    answer: Value,
) -> (String, Value) {
    let params = response(id, key, shown, &answer);
    refused(client, "agents.respond", params).await
}

fn stop(id: &str, what: Value) -> Value {
    json!({"id":id,"generation":1,"what":what})
}

fn told_of(chat: &Chat, kind: &str) -> Vec<Value> {
    chat.received()
        .into_iter()
        .filter(|line| line["command"]["type"] == kind)
        .collect()
}

/// Stops the turn and waits until the tool has that: whatever was written to it before is in too.
async fn all_told(chat: &Chat, client: &Client, id: &str) {
    let turn = items(client, id).await[0]["turn"].clone();
    let params = stop(id, json!({"type":"turn","turn":turn}));
    call(client, "agents.interrupt", params).await;
    until("the stop arrives", || {
        !told_of(chat, "interrupt").is_empty()
    })
    .await;
}

async fn no_alert(alerts: &mut devbox_cli::client::Subscription) {
    let more = tokio::time::timeout(Duration::from_millis(500), alerts.next_event()).await;
    assert!(more.is_err(), "no further alert");
}

async fn alert(alerts: &mut devbox_cli::client::Subscription) {
    tokio::time::timeout(PATIENCE, alerts.next_event())
        .await
        .expect("an alert in time")
        .expect("event");
}

#[tokio::test]
async fn two_windows_answer_once() {
    let chat = Chat::launched();
    chat.write_script(json!([turn(vec![approval("r")])]));
    let one = chat.daemon.client().await;
    let two = chat.daemon.client().await;
    let id = chat.start(&one, "go").await;
    let shown = card(&one, &id, "r").await["shown"].clone();
    let refuse = response(&id, "r", &shown, &choice("refuse"));
    let allow = response(&id, "r", &shown, &choice("allowOnce"));
    let (first, second) = tokio::join!(
        one.raw_call("agents.respond", refuse, None),
        two.raw_call("agents.respond", allow, None)
    );
    assert!(first.is_ok() != second.is_ok(), "{first:?} {second:?}");
    let lost = first.err().or(second.err()).expect("one is refused");
    assert_eq!(lost.to_string(), "rpc error agents.request_closed");
    state(&one, &id, "running").await;
    all_told(&chat, &one, &id).await;
    assert_eq!(told_of(&chat, "answer").len(), 1);
}

#[tokio::test]
async fn an_old_card_answers_nothing() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let of = |key: &str, about: &str| {
        let body = json!({"kind":"request","id":key,"about":about,"ask":command("rm x"),
            "answers":["allowOnce","refuse"],"complete":true,"state":{"type":"open"}});
        event(
            "item",
            json!({"key":key,"turn":"$turn","open":true,"body":body}),
        )
    };
    chat.write_script(json!([turn(vec![
        of("r1", "c1"),
        json!({"waitFor":gate}),
        closed("r1"),
        of("r2", "c2"),
    ])]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let old = card(&client, &id, "r1").await["shown"].clone();
    open(&gate);
    card(&client, &id, "r2").await;
    let (code, _) = not_taken(&client, &id, "r1", &old, choice("allowOnce")).await;
    assert_eq!(code, "agents.request_closed");
    let (code, _) = not_taken(&client, &id, "r2", &old, choice("allowOnce")).await;
    assert_eq!(code, "agents.request_changed");
    all_told(&chat, &client, &id).await;
    assert_eq!(told_of(&chat, "answer"), Vec::<Value>::new());
}

#[tokio::test]
async fn a_request_that_changed_is_asked_again() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let files = |diff: &str| {
        let ask = json!({"type":"permission","action":"files",
            "files":[{"path":"a.txt","change":{"type":"edit"},"diff":diff,"leftOut":0}]});
        asks("r", ask, &["allowOnce", "refuse"], true)
    };
    chat.write_script(json!([turn(vec![
        files("+one"),
        json!({"waitFor":gate}),
        files("+two"),
    ])]));
    let client = chat.daemon.client().await;
    let mut alerts = client
        .subscribe("agents.attention")
        .await
        .expect("subscribe");
    let id = chat.start(&client, "go").await;
    let old = card(&client, &id, "r").await["shown"].clone();
    alert(&mut alerts).await;
    open(&gate);
    let new = card_when(&client, &id, "r", |item| item["shown"] != old).await;
    let (code, _) = not_taken(&client, &id, "r", &old, choice("allowOnce")).await;
    assert_eq!(code, "agents.request_changed");
    assert_eq!(told_of(&chat, "answer"), Vec::<Value>::new());
    respond(&client, &id, "r", &new["shown"], choice("allowOnce")).await;
    no_alert(&mut alerts).await;
    all_told(&chat, &client, &id).await;
    assert_eq!(told_of(&chat, "answer").len(), 1);
}

#[tokio::test]
async fn only_offered_answers_are_accepted() {
    let chat = Chat::launched();
    let partial = asks("cut", command("rm x"), &["allowOnce", "refuse"], false);
    chat.write_script(json!([turn(vec![
        partial,
        question("ask", json!([field("name", false, false)]), false),
        approval("whole"),
    ])]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let tries = [
        ("cut", choice("allowOnce"), "choice"),
        ("ask", filled(&[("name", "kim")]), "fields"),
        ("whole", choice("allowChat"), "choice"),
    ];
    for (key, answer, wrong) in tries {
        let shown = card(&client, &id, key).await["shown"].clone();
        let (code, detail) = not_taken(&client, &id, key, &shown, answer).await;
        assert_eq!(code, "agents.answer_invalid", "{key}");
        assert_eq!(detail["field"], wrong, "{key} {detail}");
        assert_eq!(told_of(&chat, "answer").len(), 0, "{key}");
    }
    for key in ["cut", "ask", "whole"] {
        let shown = card(&client, &id, key).await["shown"].clone();
        respond(&client, &id, key, &shown, choice("refuse")).await;
    }
    all_told(&chat, &client, &id).await;
    assert_eq!(told_of(&chat, "answer").len(), 3);
}

#[tokio::test]
async fn a_question_is_checked_and_its_secret_is_not_kept() {
    let chat = Chat::launched();
    let fields = json!([field("name", true, false), field("token", false, true)]);
    chat.write_script(json!([
        turn(vec![question("q", fields, true)]),
        rule("answer", vec![]),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let shown = card(&client, &id, "q").await["shown"].clone();
    let empty = filled(&[("name", ""), ("token", "s3cret-value")]);
    let (code, detail) = not_taken(&client, &id, "q", &shown, empty).await;
    assert_eq!(code, "agents.answer_invalid");
    assert_eq!(detail["field"], "name", "{detail}");
    let answer = filled(&[("name", "plain-value"), ("token", "s3cret-value")]);
    respond(&client, &id, "q", &shown, answer.clone()).await;
    until("the tool has it", || !told_of(&chat, "answer").is_empty()).await;
    assert_eq!(
        told_of(&chat, "answer")[0]["command"]["answer"],
        answer,
        "the tool gets it as it is"
    );
    respond(&client, &id, "q", &shown, answer).await;
    all_told(&chat, &client, &id).await;
    assert_eq!(told_of(&chat, "answer").len(), 1);

    let database = chat.daemon.paths.db_path.clone();
    let mut wal = database.clone().into_os_string();
    wal.push("-wal");
    let mut stored = std::fs::read(&database).expect("database");
    stored.extend(std::fs::read(wal).unwrap_or_default());
    let holds = |needle: &str| {
        stored
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    assert!(holds("plain-value"), "the search looks where answers are");
    assert!(!holds("s3cret-value"));
    assert!(!chat.log().contains("s3cret-value"));
}

#[tokio::test]
async fn two_open_requests_wait_together() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(json!([turn(vec![
        approval("a"),
        json!({"waitFor":gate}),
        approval("b"),
    ])]));
    let client = chat.daemon.client().await;
    let mut alerts = client
        .subscribe("agents.attention")
        .await
        .expect("subscribe");
    let id = chat.start(&client, "go").await;
    alert(&mut alerts).await;
    open(&gate);
    alert(&mut alerts).await;
    let first = card(&client, &id, "a").await["shown"].clone();
    respond(&client, &id, "a", &first, choice("refuse")).await;
    assert_eq!(get(&client, &id).await["state"], "waiting");
    let second = card(&client, &id, "b").await["shown"].clone();
    respond(&client, &id, "b", &second, choice("refuse")).await;
    state(&client, &id, "running").await;
    no_alert(&mut alerts).await;
}

#[tokio::test]
async fn an_interrupt_names_its_turn_and_holds_the_queue() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(json!([
        turn(vec![approval("r")]),
        rule(
            "interrupt",
            vec![json!({"waitFor":gate}), closed("r"), interrupted()]
        ),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let item = card(&client, &id, "r").await;
    let (shown, running) = (item["shown"].clone(), item["turn"].clone());
    submit(&client, &id, "a", "queue").await;
    let mut alerts = client
        .subscribe("agents.attention")
        .await
        .expect("subscribe");
    let other = stop(&id, json!({"type":"turn","turn":"other"}));
    let (code, _) = refused(&client, "agents.interrupt", other).await;
    assert_eq!(code, "agents.turn_over");
    let this = stop(&id, json!({"type":"turn","turn":running}));
    call(&client, "agents.interrupt", this.clone()).await;
    call(&client, "agents.interrupt", this).await;
    assert_eq!(chat.record().await["paused"], "interrupted");
    open(&gate);
    state(&client, &id, "idle").await;
    let gone = card(&client, &id, "r").await;
    assert_eq!(gone["body"]["state"]["type"], "gone");
    assert_eq!(get(&client, &id).await["attention"], Value::Null);
    no_alert(&mut alerts).await;
    let (code, _) = not_taken(&client, &id, "r", &shown, choice("allowOnce")).await;
    assert_eq!(code, "agents.request_closed");
    // What goes out now comes after anything that was written before.
    change(&client, &id, json!({"type":"resume"})).await;
    until("a goes out", || chat.told().len() == 2).await;
    assert_eq!(told_of(&chat, "interrupt").len(), 1);
    assert_eq!(told_of(&chat, "answer").len(), 0);
}

#[tokio::test]
async fn refusing_and_stopping_holds_the_queue() {
    let chat = Chat::launched();
    chat.write_script(json!([
        turn(vec![approval("r")]),
        // The tool knows no `$turn` on an answer; the first one of a generation is this.
        rule(
            "answer",
            vec![
                closed("r"),
                event(
                    "turnEnded",
                    json!({"turn":"g1-t1","end":{"type":"interrupted"}})
                ),
            ]
        ),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let shown = card(&client, &id, "r").await["shown"].clone();
    submit(&client, &id, "a", "queue").await;
    respond(&client, &id, "r", &shown, choice("refuseAndStop")).await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.record().await["paused"], "interrupted");
    assert_eq!(chat.told(), ["go"]);
    change(&client, &id, json!({"type":"resume"})).await;
    state(&client, &id, "idle").await;
    until("a goes out", || chat.told().len() == 2).await;
    assert_eq!(chat.told(), ["go", "a"]);
}

#[tokio::test]
async fn nothing_is_allowed_while_a_stop_is_out() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(json!([
        turn(vec![approval("r"), approval("s")]),
        rule(
            "interrupt",
            vec![
                json!({"waitFor":gate}),
                event("interruptFailed", json!({"turn":"$turn"})),
            ]
        ),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let item = card(&client, &id, "r").await;
    let other = card(&client, &id, "s").await["shown"].clone();
    let this = stop(&id, json!({"type":"turn","turn":item["turn"]}));
    call(&client, "agents.interrupt", this.clone()).await;
    let shown = item["shown"].clone();
    let (code, _) = not_taken(&client, &id, "r", &shown, choice("allowOnce")).await;
    assert_eq!(code, "agents.request_closed");
    let kept = card(&client, &id, "r").await;
    assert_eq!(kept["body"]["state"]["type"], "open");
    respond(&client, &id, "s", &other, choice("refuse")).await;
    open(&gate);
    let deadline = std::time::Instant::now() + PATIENCE;
    while chat.record().await["stopping"] != Value::Null {
        assert!(std::time::Instant::now() < deadline, "the stop fails");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    respond(&client, &id, "r", &shown, choice("allowOnce")).await;
    // A second stop comes after anything that was written before.
    call(&client, "agents.interrupt", this).await;
    until("both stops arrive", || {
        told_of(&chat, "interrupt").len() == 2
    })
    .await;
    assert_eq!(told_of(&chat, "answer").len(), 2);
}

#[tokio::test]
async fn a_stop_button_works_after_refusing_and_stopping() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let end = json!({"turn":"g1-t1","end":{"type":"interrupted"}});
    // The tool closes the request and goes on until it is interrupted.
    chat.write_script(json!([
        turn(vec![approval("r")]),
        rule("answer", vec![closed("r")]),
        rule(
            "interrupt",
            vec![json!({"waitFor":gate}), event("turnEnded", end)]
        ),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let item = card(&client, &id, "r").await;
    submit(&client, &id, "a", "queue").await;
    let shown = item["shown"].clone();
    respond(&client, &id, "r", &shown, choice("refuseAndStop")).await;
    let this = stop(&id, json!({"type":"turn","turn":item["turn"]}));
    call(&client, "agents.interrupt", this.clone()).await;
    call(&client, "agents.interrupt", this).await;
    until("the stop arrives", || {
        !told_of(&chat, "interrupt").is_empty()
    })
    .await;
    open(&gate);
    state(&client, &id, "idle").await;
    // What goes out now comes after anything that was written before.
    change(&client, &id, json!({"type":"resume"})).await;
    until("a goes out", || chat.told().len() == 2).await;
    assert_eq!(told_of(&chat, "interrupt").len(), 1);
}

#[tokio::test]
async fn a_stop_that_crosses_the_end_says_nothing() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(json!([
        turn(vec![]),
        rule(
            "interrupt",
            vec![
                json!({"waitFor":gate}),
                turn_ended(),
                event("interruptFailed", json!({"turn":"$turn"})),
                event("reported", json!({"model":"after"})),
            ]
        ),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let open_items = items_when(&client, &id, |items| {
        !items.is_empty() && items[0]["turn"] != Value::Null
    })
    .await;
    let running = open_items[0]["turn"].as_str().expect("turn").to_owned();
    let this = stop(&id, json!({"type":"turn","turn":running}));
    call(&client, "agents.interrupt", this).await;
    let steer = submission(&id, "aside", text("aside"), &format!("steer:{running}"));
    let (code, _) = refused(&client, "agents.submit", steer).await;
    assert_eq!(code, "agents.turn_over");
    assert_eq!(chat.rows().await.len(), 1);
    open(&gate);
    let deadline = std::time::Instant::now() + PATIENCE;
    while chat.record().await["reported"]["model"] != "after" {
        assert!(std::time::Instant::now() < deadline, "all of it arrives");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let notices: Vec<_> = of_kind(&items(&client, &id).await, "notice")
        .into_iter()
        .filter(|body| body["code"] == "interruptFailed")
        .cloned()
        .collect();
    assert_eq!(notices, Vec::<Value>::new());
}

#[tokio::test]
async fn background_work_ends_by_its_name() {
    let chat = Chat::launched();
    let all: Vec<_> = (0..201)
        .map(|n| json!({"id":format!("w{n}"),"command":"sleep","process":true}))
        .collect();
    let opened = event(
        "opened",
        json!({"conversation":"$id","version":"1.0.0","replaced":false}),
    );
    let gate = chat.daemon.home.path().join("gate");
    let told = vec![opened, json!({"waitFor":gate}), event("work", json!(all))];
    chat.write_script(on("open", told));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    assert_eq!(chat.record().await["work"], json!([]));
    open(&gate);
    let deadline = std::time::Instant::now() + PATIENCE;
    let listed = loop {
        let record = chat.record().await;
        match record["work"].as_array() {
            Some(work) if !work.is_empty() => break work.len(),
            _ => assert!(std::time::Instant::now() < deadline, "the work is told"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(listed, 200);
    let end = |work: &str| stop(&id, json!({"type":"work","work":work}));
    call(&client, "agents.interrupt", end("w200")).await;
    call(&client, "agents.interrupt", end("w1")).await;
    until("the tool has it", || !told_of(&chat, "endWork").is_empty()).await;
    // Whatever was written before this is in by the time it is.
    submit(&client, &id, "after", "send").await;
    until("after goes out", || chat.told().len() == 1).await;
    let ended = told_of(&chat, "endWork");
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["command"]["work"], "w1");
}
