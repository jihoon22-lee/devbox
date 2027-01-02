//! Settings the tool has to be opened again for, with a real daemon and the scripted tool.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use support::{chat::*, settings::*};

fn wide() -> Value {
    set("permission", json!("wide"))
}

fn yes() -> Value {
    json!({"widen":true})
}

/// Changes to `wide` once the user has confirmed what ends.
async fn widened(client: &Client, id: &str) -> Value {
    let params = configuration(client, id, wide(), yes()).await;
    let params = confirmed(client, "agents.configure", params).await;
    call(client, "agents.configure", params).await
}

fn sleeps() -> Value {
    json!({"spawn":["sleep","300"]})
}

fn runs(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    stat.is_ok_and(|stat| !stat.contains(") Z"))
}

async fn ended(pid: i32) {
    until("what was named has ended", || !runs(pid)).await;
}

/// An approval of the open turn, answered as `answered` says.
fn asks_once(answered: Vec<Value>) -> Value {
    let ask = json!({"type":"permission","action":"command","subject":"rm x"});
    let body = json!({"kind":"request","id":"r","ask":ask,"answers":["allowOnce","refuse"],
        "complete":true,"state":{"type":"open"}});
    let item = json!({"key":"r","turn":"$turn","open":true,"body":body});
    json!([
        rule(
            "instruct",
            vec![accepted(), turn_started(), event("item", item)]
        ),
        rule("answer", answered),
    ])
}

/// The answer ends the plan: the tool goes on with `wide`.
fn goes_wide() -> Vec<Value> {
    vec![
        event("requestClosed", json!({"request":"r"})),
        event("chose", json!({"key":"permission","value":"wide"})),
        reported(json!({"permission":{"value":"wide","detail":"wide"}})),
    ]
}

fn first_turn_ended() -> Value {
    event(
        "turnEnded",
        json!({"turn":"g1-t1","end":{"type":"completed"}}),
    )
}

/// Allows the only open request.
async fn allow(client: &Client, id: &str) {
    let asking = |items: &[Value]| items.iter().any(|item| item["body"]["id"] == "r");
    let items = items_when(client, id, asking).await;
    let card = items.iter().find(|item| item["body"]["id"] == "r");
    let params = json!({"id":id,"generation":1,"request":"r","shown":card.expect("card")["shown"],
        "answer":{"type":"choice","choice":"allowOnce"}});
    call(client, "agents.respond", params).await;
}

#[tokio::test]
async fn a_wider_permission_needs_a_yes() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    let read = conversation(&client, &id).await;
    let offered: Vec<_> = read["permissions"]
        .as_array()
        .expect("permissions")
        .iter()
        .map(|choice| choice["value"].clone())
        .collect();
    assert_eq!(offered, ["narrow", "wide"]);
    assert_eq!(read["applies"]["permission"], json!(["reopen", "reopen"]));
    let (code, _) = not_configured(&client, &id, wide(), json!({})).await;
    assert_eq!(code, "agents.setting_widens");
    let (code, _) = not_configured(&client, &id, set("permission", Value::Null), json!({})).await;
    assert_eq!(code, "agents.setting_widens");
    let (code, detail) = not_configured(&client, &id, set("permission", json!("all")), yes()).await;
    assert_eq!(code, "agents.setting_unknown");
    assert_eq!(detail["key"], "permission");
    let changed = configure(&client, &id, wide(), yes()).await;
    assert_eq!(changed["generation"], 2);
    let read = on_in(&client, &id, 2).await;
    assert!(settled(&read), "{read}");
    let told = |read: &Value| read["reported"]["permission"]["value"].clone();
    conversation_when(&client, &id, |read| told(read) == "wide").await;
    configure(&client, &id, set("permission", json!("narrow")), json!({})).await;
    on_in(&client, &id, 3).await;
    conversation_when(&client, &id, |read| told(read) == "narrow").await;
    let permissions: Vec<_> = opens(&chat)
        .iter()
        .map(|open| open["settings"]["permission"].clone())
        .collect();
    assert_eq!(permissions, ["narrow", "wide", "narrow"]);

    // Opened with the tool's own setting, which nobody can place.
    let unknown = chat.opened(&client).await;
    let narrow = set("permission", json!("narrow"));
    let (code, _) = not_configured(&client, &unknown, narrow, json!({})).await;
    assert_eq!(code, "agents.setting_widens");
}

#[tokio::test]
async fn a_change_that_reopens_names_what_ends() {
    let chat = Chat::launched();
    let turn = vec![accepted(), turn_started(), sleeps(), turn_ended()];
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    accepted_as(&chat, "go").await;
    let completed = state(&client, &id, "idle").await;
    // Without what the user was shown, `stopRunning` confirms nothing.
    for more in [yes(), json!({"widen":true,"stopRunning":true})] {
        let (code, detail) = not_configured(&client, &id, wide(), more).await;
        assert_eq!(code, "agents.work_running");
        assert_eq!(
            (&detail["turn"], &detail["items"], &detail["total"]),
            (&json!(false), &json!(["sleep 300"]), &json!(1))
        );
    }
    let changed = widened(&client, &id).await;
    assert_eq!(changed["generation"], 2);
    assert_eq!(changed["settingsVersion"], 1);
    on_in(&client, &id, 2).await;
    let opened = opens(&chat);
    assert_eq!(opened[1]["settings"]["permission"], "wide");
    assert_eq!(opened[1]["conversation"]["id"], opened[0]["fresh"]);
    ended(chat.spawned()[0]).await;
    // An empty completion has no answer to announce, even after reopening.
    assert!(of_kind(&items(&client, &id).await, "answer").is_empty());
    for task in [completed, get(&client, &id).await] {
        assert_eq!(task["attention"], Value::Null);
        assert_eq!(task["activitySeq"], 0);
    }
}

#[tokio::test]
async fn a_change_while_the_tool_opens_waits() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    let opening = vec![json!({"waitFor":gate}), event("opened", said)];
    chat.write_script(json!([rule("open", opening)]));
    let client = chat.daemon.client().await;
    let mut request = chat.request("go");
    request["settings"] = json!({"permission":"narrow","effort":"low"});
    let id = start(&client, request).await;
    until("the tool opens", || opens(&chat).len() == 1).await;
    let changed = configure(&client, &id, wide(), yes()).await;
    assert_eq!(changed["process"], "starting");
    assert_eq!(pending(&changed), ("waiting".into(), json!("wide")));
    let changed = configure(&client, &id, set("effort", json!("high")), json!({})).await;
    assert_eq!(changed["pending"].as_array().map(Vec::len), Some(2));
    lift(&gate);
    let read = on_in(&client, &id, 2).await;
    assert!(settled(&read), "{read}");
    chat.rows_when(|rows| rows.len() == 1 && rows[0].ends_with(":accepted"))
        .await;
    let settings: Vec<_> = opens(&chat)
        .iter()
        .map(|open| open["settings"].clone())
        .collect();
    assert_eq!(
        settings,
        [
            json!({"permission":"narrow","effort":"low"}),
            json!({"permission":"wide","effort":"high"})
        ]
    );
    assert_eq!(given(&chat), ["instruct"]);
    assert_eq!(chat.told(), ["go"]);
}

/// The latest stored answer is the one announced once the tool waits for the user.
async fn notice(client: &Client, id: &str, answers: &[&str], seq: u64) {
    let ready = |rows: &[Value]| of_kind(rows, "answer").len() >= answers.len();
    let rows = items_when(client, id, ready).await;
    let stored: Vec<_> = of_kind(&rows, "answer")
        .into_iter()
        .map(|body| body["text"].as_str().expect("answer text"))
        .collect();
    assert_eq!(stored, answers);
    let task = state(client, id, "idle").await;
    assert_eq!(task["attention"]["kind"], "idle", "{task}");
    assert_eq!(
        task["attention"]["message"],
        *answers.last().expect("answer")
    );
    assert_eq!(task["attention"]["seq"], seq);
    assert_eq!(task["activitySeq"], seq);
}

/// A turn over which the permission is changed. `reserved`: A waits behind it. `serves`: it leaves
/// a server.
async fn changed_in_a_turn(reserved: bool, serves: bool) -> (Chat, String) {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut turn = held_turn(&gate);
    turn.extend(serves.then(sleeps));
    let body = json!({"kind":"answer","text":"echo: $text","questions":[]});
    turn.push(event(
        "item",
        json!({"key":"$turn-answer","turn":"$turn","open":false,"body":body}),
    ));
    turn.push(turn_ended());
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    turn_open(&chat).await;
    if reserved {
        submit(&client, &id, "A", "queue").await;
    }
    let changed = configure(&client, &id, wide(), yes()).await;
    assert_eq!(pending(&changed), ("waiting".into(), json!("wide")));
    assert_eq!(changed["reported"]["permission"]["value"], "narrow");
    chat.write_script(json!([]));
    lift(&gate);
    (chat, id)
}

#[tokio::test]
async fn a_change_during_a_turn_waits_for_its_end() {
    let (chat, id) = changed_in_a_turn(true, false).await;
    let client = chat.daemon.client().await;
    accepted_as(&chat, "A").await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["generation"], 2);
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");
    assert_eq!(chat.told(), ["go", "A"]);
    // Nothing was told before A.
    notice(&client, &id, &["echo: go", "echo: A"], 1).await;

    // What came up meanwhile was named to nobody.
    for takes_back in [false, true] {
        let (chat, id) = changed_in_a_turn(true, true).await;
        let client = chat.daemon.client().await;
        let confirms = |read: &Value| read["pending"][0]["state"] == "confirm";
        let read = conversation_when(&client, &id, confirms).await;
        assert_eq!(
            (&read["generation"], &read["process"]),
            (&json!(1), &json!("on"))
        );
        assert_eq!(read["queue"]["paused"], "setting");
        // A does not follow for now, so what was answered is told.
        notice(&client, &id, &["echo: go"], 1).await;
        let (code, _) = not_configured(&client, &id, wide(), yes()).await;
        assert_eq!(code, "agents.work_running");
        assert_eq!(chat.told(), ["go"]);
        let server = chat.spawned()[0];
        if takes_back {
            configure(&client, &id, cancel("permission"), json!({})).await;
        } else {
            widened(&client, &id).await;
        }
        accepted_as(&chat, "A").await;
        let generation = if takes_back { 1 } else { 2 };
        assert_eq!(conversation(&client, &id).await["generation"], generation);
        assert_eq!(chat.told(), ["go", "A"]);
        notice(&client, &id, &["echo: go", "echo: A"], 2).await;
        if takes_back {
            assert!(runs(server));
            let pid = nix::unistd::Pid::from_raw(server);
            nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGKILL).expect("own sleep");
        } else {
            ended(server).await;
        }
    }
}

#[tokio::test]
async fn a_notice_outlives_the_opening_after_it() {
    let (chat, id) = changed_in_a_turn(false, false).await;
    let client = chat.daemon.client().await;
    let read = on_in(&client, &id, 2).await;
    assert!(settled(&read), "{read}");
    notice(&client, &id, &["echo: go"], 1).await;
    submit_now(&client, &id, "B", "send").await;
    accepted_as(&chat, "B").await;
    notice(&client, &id, &["echo: go", "echo: B"], 2).await;
}

#[tokio::test]
async fn a_change_waits_for_a_folder_that_is_gone() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut turn = held_turn(&gate);
    turn.push(turn_ended());
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    turn_open(&chat).await;
    configure(&client, &id, wide(), yes()).await;
    let aside = chat.folder.with_extension("aside");
    std::fs::rename(&chat.folder, &aside).expect("own folder");
    lift(&gate);
    let confirms = |read: &Value| read["pending"][0]["state"] == "confirm";
    let read = conversation_when(&client, &id, confirms).await;
    assert_eq!(read["queue"]["paused"], "setting");
    assert_eq!(
        (&read["generation"], &read["process"]),
        (&json!(1), &json!("on"))
    );
    // Asked for by the user, it is refused before anything is stored.
    let (code, _) = not_configured(&client, &id, wide(), yes()).await;
    assert_eq!(code, "agents.folder_invalid");
    std::fs::rename(&aside, &chat.folder).expect("own folder");
    configure(&client, &id, wide(), yes()).await;
    on_in(&client, &id, 2).await;
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");
}

#[tokio::test]
async fn the_chosen_values_survive() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let turn = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    chat.write_script(json!([rule("instruct", turn)]));
    configure(&client, &id, set("model", json!("m2")), json!({})).await;
    configure(&client, &id, wide(), yes()).await;
    on_in(&client, &id, 2).await;
    configure(&client, &id, set("effort", json!("high")), json!({})).await;
    conversation_when(&client, &id, settled).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let chosen = json!({"model":"m2","effort":"high","permission":"wide"});
    let read = on_in(&client, &id, 2).await;
    assert_eq!(read["chosen"], chosen);
    assert_eq!(read["settingsVersion"], 3);
    submit_now(&client, &id, "X", "send").await;
    conversation_when(&client, &id, |read| read["process"] == "off").await;
    chat.write_script(json!([]));
    submit_now(&client, &id, "Y", "send").await;
    accepted_as(&chat, "Y").await;
    assert_eq!(models(&chat), ["m2", "m2"]);
    assert_eq!(opens(&chat)[2]["settings"], chosen);
}

#[tokio::test]
async fn a_change_while_the_tool_is_off_waits_for_nothing() {
    let chat = Chat::launched();
    let turn = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    conversation_when(&client, &id, |read| read["process"] == "off").await;
    let read = configure(&client, &id, wide(), yes()).await;
    assert!(settled(&read), "{read}");
    assert_eq!(
        (&read["process"], &read["generation"]),
        (&json!("off"), &json!(1))
    );
    assert_eq!(opens(&chat).len(), 1);
    submit_now(&client, &id, "B", "send").await;
    accepted_as(&chat, "B").await;
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");

    // What the ended tool used allows nothing.
    let read = conversation_when(&client, &id, |read| read["process"] == "off").await;
    assert_eq!(read["reported"]["permission"]["value"], "wide");
    configure(&client, &id, set("permission", json!("narrow")), json!({})).await;
    let (code, _) = not_configured(&client, &id, wide(), json!({})).await;
    assert_eq!(code, "agents.setting_widens");
}

#[tokio::test]
async fn an_approved_plan_does_not_come_back() {
    let chat = Chat::launched();
    let mut answered = goes_wide();
    answered.extend([first_turn_ended(), json!({"exit":0})]);
    chat.write_script(asks_once(answered));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    let stale = configuration(&client, &id, set("model", json!("m")), json!({})).await;
    allow(&client, &id).await;
    let read = conversation_when(&client, &id, |read| read["process"] == "off").await;
    assert_eq!(read["chosen"]["permission"], "wide");
    assert_eq!(
        (&read["settingsVersion"], &read["generation"]),
        (&json!(1), &json!(1))
    );
    assert!(settled(&read), "{read}");
    let (code, detail) = refused(&client, "agents.configure", stale).await;
    assert_eq!(code, "agents.settings_changed");
    assert_eq!(detail["version"], 1);
    chat.write_script(json!([]));
    submit(&client, &id, "B", "send").await;
    accepted_as(&chat, "B").await;
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");
}

#[tokio::test]
async fn a_later_choice_survives_an_answer() {
    for value in [Value::Null, json!("wide")] {
        let chat = Chat::launched();
        let gate = chat.daemon.home.path().join("gate");
        let mut answered = goes_wide();
        answered.extend([json!({"waitFor":gate}), first_turn_ended()]);
        chat.write_script(asks_once(answered));
        let client = chat.daemon.client().await;
        let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
        submit(&client, &id, "go", "send").await;
        turn_open(&chat).await;
        let change = set("permission", value.clone());
        let changed = configure(&client, &id, change, yes()).await;
        assert_eq!(pending(&changed), ("waiting".into(), value.clone()));
        allow(&client, &id).await;
        let told = |read: &Value| read["reported"]["permission"]["value"] == "wide";
        let read = conversation_when(&client, &id, told).await;
        assert_eq!(read["chosen"]["permission"], value);
        assert_eq!(read["settingsVersion"], 2);
        chat.write_script(json!([]));
        if value.is_null() {
            assert_eq!(pending(&read), ("waiting".into(), Value::Null));
            lift(&gate);
            on_in(&client, &id, 2).await;
            assert_eq!(opens(&chat)[1]["settings"], json!({}));
        } else {
            assert!(settled(&read), "{read}");
            lift(&gate);
            state(&client, &id, "idle").await;
            submit(&client, &id, "B", "send").await;
            accepted_as(&chat, "B").await;
            assert_eq!(conversation(&client, &id).await["generation"], 1);
        }
    }
}

#[tokio::test]
async fn a_command_that_decides_offers_nothing() {
    let mut chat = Chat::new();
    let line = profile("synth", &chat.script);
    let fixed = line.replace("\"\nhooks", " --fixed\"\nhooks");
    assert_ne!(fixed, line);
    chat.daemon.write_config(&fixed);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["permissions"], json!([]));
    assert_eq!(read["applies"]["permission"], json!([]));
    assert_eq!(read["applies"]["permissionDefault"], "reopen");
    let narrow = set("permission", json!("narrow"));
    let (code, detail) = not_configured(&client, &id, narrow, yes()).await;
    assert_eq!(code, "agents.setting_unknown");
    assert_eq!(detail["key"], "permission");
    let read = configure(&client, &id, set("permission", Value::Null), yes()).await;
    assert_eq!(read["settingsVersion"], 1);
    // It was that already.
    assert!(settled(&read), "{read}");
    assert_eq!(read["generation"], 1);
}
