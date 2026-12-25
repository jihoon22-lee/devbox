//! Taking over conversations that were made outside Devbox: with a real daemon and the scripted
//! tools, whose record has to be the same afterwards.

mod support;

use serde_json::{Value, json};
use std::path::Path;
use support::{
    chat::*,
    claude::Claude,
    outside::{Outside, import},
    rpc::{OMP, PI, RpcChat},
    scripted::Tool,
};

/// The tools that tell which conversations there are.
const LISTING: [Tool; 3] = [Tool::Codex, Tool::OpenCode, Tool::Antigravity];

/// All that a tool may be asked for while it is read.
const READING: [&str; 7] = [
    "initialize",
    "initialized",
    "thread/list",
    "thread/read",
    "thread/items/list",
    "session/list",
    "session/load",
];

fn talk(id: &str, title: &str) -> Value {
    json!({"id":id,"title":title,"items":[
        {"user":format!("{id} 물음")},
        {"command":"ls","output":"a.txt\n","code":1},
        {"answer":format!("{id} 대답")},
    ]})
}

fn id_of(task: &Value) -> &str {
    task["id"].as_str().expect("ID")
}

fn kinds(items: &[Value]) -> Vec<&str> {
    let kinds = items.iter().map(|item| item["body"]["kind"].as_str());
    kinds.map(|kind| kind.expect("kind")).collect()
}

fn reason(reason: &str) -> (String, Value) {
    ("agents.import_refused".into(), json!({"reason":reason}))
}

#[tokio::test]
async fn picking_one_of_two_same_titles_reads_only_that_one() {
    for tool in LISTING {
        let past = [
            talk("first-one", "같은 제목"),
            talk("other-one", "같은 제목"),
        ];
        let one = Outside::new(tool, &past).await;
        let before = one.record();
        let listed = one.candidates().await;
        assert_eq!(listed["state"], "list", "{tool:?} {listed}");
        assert_eq!(listed["alone"], json!(tool == Tool::Antigravity));
        assert_eq!(listed["next"], Value::Null);
        let items = listed["items"].as_array().expect("items");
        let shown = items
            .iter()
            .map(|item| (&item["id"], &item["title"], &item["task"]));
        let same = json!("같은 제목");
        let (first, other) = (json!("first-one"), json!("other-one"));
        let expected = [(&first, &same, &Value::Null), (&other, &same, &Value::Null)];
        assert_eq!(shown.collect::<Vec<_>>(), expected, "{tool:?}");
        assert!(
            items.iter().all(|item| item["updatedMs"].is_i64()),
            "{items:?}"
        );

        let imported = one.imported("other-one").await;
        assert_eq!(imported["existing"], json!(false));
        let task = &imported["task"];
        for (field, value) in [
            ("state", json!("closed")),
            ("closedHow", json!("imported")),
            ("imported", json!(true)),
            ("title", same.clone()),
            ("location", json!("directory")),
            ("workdir", json!(one.chat().folder)),
            ("mode", json!("chat")),
            ("sessionId", Value::Null),
            ("port", json!(0)),
            ("prompt", json!("")),
        ] {
            assert_eq!(task[field], value, "{tool:?} {field}");
        }
        let items = items_of(&one, task).await;
        assert_eq!(kinds(&items), ["user", "command", "answer"], "{tool:?}");
        assert_eq!(items[0]["body"]["text"], "other-one 물음");
        assert_eq!(
            items[1]["body"]["output"]["text"].as_str().map(str::trim),
            Some("a.txt")
        );
        assert_eq!(items[2]["body"]["text"], "other-one 대답");
        assert!(
            items.iter().all(|item| item["open"] == json!(false)),
            "{items:?}"
        );
        assert!(
            items.iter().all(|item| item["turn"] == items[0]["turn"]),
            "{items:?}"
        );

        // Only read, and only this one.
        for line in one.lines() {
            let method = line["method"].as_str().unwrap_or("a reply");
            assert!(READING.contains(&method), "{tool:?} {line}");
            assert!(!line.to_string().contains("first-one"), "{tool:?} {line}");
        }
        assert_eq!(one.record(), before, "{tool:?}");
        assert_eq!(one.scripted.tools(), Vec::<i32>::new(), "{tool:?}");
        // Not in the folder, whose settings files nobody has agreed to.
        let probe = one.chat().daemon.paths.data_dir.join("agent-probe");
        for entry in one.scripted.received() {
            if tool == Tool::OpenCode && entry.get("arguments").is_some() {
                let given = &entry["opencode"];
                assert_eq!(given["OPENCODE_DISABLE_PROJECT_CONFIG"], "1");
                assert_eq!(given["OPENCODE_CONFIG_PROJECT_DISABLE"], "1");
            }
            if let Some(folder) = entry.get("cwd") {
                assert_eq!(*folder, json!(probe), "{tool:?}");
            }
        }
        let log = one.chat().log();
        assert!(log.contains(id_of(task)), "{log}");
        for private in ["other-one", "first-one", "같은 제목"] {
            assert!(!log.contains(private), "{tool:?} {private}: {log}");
        }
        // The list says from now on where it is, and so do the past conversations.
        let named = json!({"id":task["id"],"title":same,"closed":true});
        let listed = one.candidates().await;
        assert_eq!(listed["items"][1]["task"], named, "{tool:?}");
        let history = call(&one.client, "agents.history", json!({"text":""})).await;
        assert_eq!(history["items"][0]["id"], task["id"]);
        assert_eq!(history["items"][0]["closedHow"], "imported");
    }
}

async fn items_of(one: &Outside, task: &Value) -> Vec<Value> {
    items(&one.client, id_of(task)).await
}

/// Has the tool say `other` where it says which thread it reads.
fn misnames(one: &Outside, id: &str) -> impl FnOnce() + use<> {
    let bin = one.chat().daemon.home.path().join("bin");
    let (program, real) = (bin.join("codex"), bin.join("real-codex"));
    std::fs::rename(&program, &real).expect("owned program");
    let quoted = devbox_core::sh_quote(real.to_str().expect("UTF-8 path"));
    let named = format!("s/\"thread\": {{\"id\": \"{id}\"/\"thread\": {{\"id\": \"other\"/");
    let body = format!("#!/bin/sh\n{quoted} \"$@\" | sed -u '{named}'\n");
    devbox_test_support::write_executable(&program, &body);
    move || std::fs::rename(&real, &program).expect("owned program")
}

#[tokio::test]
async fn a_talk_in_use_outside_is_only_read() {
    let one = Outside::new(Tool::Codex, &[talk("used", "쓰는 중")]).await;
    let right = misnames(&one, "used");
    let answer = refused(&one.client, "agents.import_session", one.import("used")).await;
    assert_eq!(answer, reason("notFound"));
    assert_eq!((one.tasks().await, one.sent("thread/items/list")), (0, 0));
    right();

    let mut other = one.elsewhere();
    other.open("used", &one.chat().folder);
    let before = one.record();
    let imported = one.imported("used").await;
    let task = &imported["task"];
    assert_eq!(
        kinds(&items_of(&one, task).await),
        ["user", "command", "answer"]
    );
    assert_eq!(
        (&task["state"], &task["chat"]["process"]),
        (&json!("closed"), &json!("off"))
    );
    assert_eq!(task["chat"]["waiting"], 0);
    let waiting = one.chat().query("SELECT id FROM agents_instructions").await;
    assert_eq!(waiting, Vec::<String>::new());
    assert_eq!(one.record(), before);
    assert!(other.runs());

    let new = start(&one.client, go_on(&one, task, true)).await;
    state(&one.client, &new, "failed").await;
    let shown = call(&one.client, "agents.conversation", json!({"id":new})).await;
    let why = json!({"type":"open","why":{"type":"inUse"}});
    assert_eq!(shown["failure"], why);
    assert_eq!(get(&one.client, id_of(task)).await, *task);
    assert_eq!(one.record(), before);
    assert!(other.runs());
}

/// `agents.start` that goes on with the imported `task`.
fn go_on(one: &Outside, task: &Value, alone: bool) -> Value {
    let target = json!({"kind":"past","task":task["id"],"alone":alone});
    request(target, one.profile(), "")
}

#[tokio::test]
async fn a_talk_that_is_answering_is_not_changed() {
    for tool in [Tool::Codex, Tool::OpenCode] {
        let one = Outside::new(tool, &[talk("busy", "답변 중")]).await;
        let (mut other, asked) = one.answering("busy");
        let before = one.record();
        let imported = one.imported("busy").await;
        let items = items_of(&one, &imported["task"]).await;
        assert_eq!(
            kinds(&items)[..4],
            ["user", "command", "answer", "user"],
            "{tool:?}"
        );
        assert_eq!(items[3]["body"]["text"], "run: echo 하나");
        // The scripted Codex keeps a command only once it has ended.
        let left = &items[4..];
        assert_eq!(left.len(), usize::from(tool == Tool::OpenCode), "{left:?}");
        for open in left {
            assert_eq!(open["body"]["kind"], "command");
            assert_eq!(open["body"]["status"], "stopped");
        }
        assert!(
            items.iter().all(|item| item["open"] == json!(false)),
            "{items:?}"
        );
        assert_eq!(one.record(), before, "{tool:?}");
        other.finishes(&asked);
    }
}

#[tokio::test]
async fn antigravity_is_read_only_after_a_yes() {
    let past = [talk("busy", "답변 중"), talk("still", "조용함")];
    let one = Outside::new(Tool::Antigravity, &past).await;
    let (mut other, asked) = one.answering("busy");
    let before = one.record();
    let listed = one.candidates().await;
    assert_eq!(listed["items"][0]["id"], "busy");
    let asked_already = one.starts();
    // Also of one that was not picked from the list.
    for id in ["busy", "still"] {
        let mut request = one.import(id);
        for unsaid in [json!(false), Value::Null] {
            request["alone"] = unsaid.clone();
            if unsaid.is_null() {
                request.as_object_mut().expect("request").remove("alone");
            }
            let (code, _) = refused(&one.client, "agents.import_session", request.clone()).await;
            assert_eq!(code, "agents.confirm_alone");
        }
    }
    assert_eq!((one.starts(), one.sent("session/load")), (asked_already, 0));
    assert_eq!(one.record(), before);
    assert_eq!(one.tasks().await, 0);

    other.finishes(&asked);
    for (count, id) in ["busy", "still"].into_iter().enumerate() {
        let imported = one.imported(id).await;
        assert_eq!(one.sent("session/load"), count + 1);
        let items = items_of(&one, &imported["task"]).await;
        assert_eq!(items[0]["body"]["text"], format!("{id} 물음"));
        assert_eq!(items.len(), [6, 3][count], "{items:?}");
    }
    assert!(other.runs());
}

#[tokio::test]
async fn our_own_running_conversation_is_not_read_again() {
    for tool in LISTING {
        let one = Outside::new(tool, &[]).await;
        let id = start(&one.client, one.scripted.request("run: echo 하나")).await;
        state(&one.client, &id, "waiting").await;
        let record = one.chat().record().await;
        let conversation = record["conversation"]["id"].as_str().expect("ID");
        let (starts, before) = (one.starts(), one.record());
        let mut request = one.import(conversation);
        // Nothing is read, so nothing is asked about it either.
        request["alone"] = json!(false);
        let imported = call(&one.client, "agents.import_session", request).await;
        assert_eq!(imported["existing"], json!(true), "{tool:?}");
        assert_eq!(imported["task"]["id"], json!(id));
        assert_eq!(imported["task"]["state"], "waiting");
        assert_eq!((one.starts(), one.tasks().await), (starts, 1), "{tool:?}");
        assert_eq!(one.record(), before, "{tool:?}");
        ends(&one.client, "agents.close", &id, true).await;
    }
}

#[tokio::test]
async fn another_folder_is_never_imported() {
    for tool in LISTING {
        let one = Outside::new(tool, &[]).await;
        let other = one.chat().daemon.home.path().join("other");
        std::fs::create_dir(&other).expect("owned folder");
        let mut elsewhere = talk("elsewhere", "다른 폴더");
        elsewhere["folder"] = json!(other.canonicalize().expect("folder"));
        one.set_up(&[elsewhere, talk("here", "여기")]);
        let before = one.record();
        let listed = one.candidates().await;
        let listed = listed["items"].as_array().expect("items");
        let ids: Vec<_> = listed.iter().map(|item| &item["id"]).collect();
        assert_eq!(ids, ["here"], "{tool:?}");
        for (id, why) in [("elsewhere", "otherFolder"), ("nowhere", "notFound")] {
            let answer = refused(&one.client, "agents.import_session", one.import(id)).await;
            assert_eq!(answer, reason(why), "{tool:?} {id}");
        }
        for reads in ["thread/items/list", "session/load"] {
            assert_eq!(one.sent(reads), 0, "{tool:?}");
        }
        assert_eq!(one.tasks().await, 0);
        assert_eq!(one.record(), before, "{tool:?}");
    }
}

#[tokio::test]
async fn the_history_keeps_its_order_and_its_end() {
    let said = |n: usize| match n % 2 {
        1 => json!({"user":format!("글 {n}")}),
        _ => json!({"answer":format!("글 {n}")}),
    };
    let long: Vec<Value> = (1..=1250).map(said).collect();
    let past = [json!({"id":"long","title":"긴 대화","items":long})];
    for tool in LISTING {
        let one = Outside::new(tool, &past).await;
        let imported = one.imported("long").await;
        let items = items_of(&one, &imported["task"]).await;
        assert_eq!(items.len(), 1001, "{tool:?}");
        let cut = json!({"kind":"notice","level":"info","code":"importCut","text":""});
        assert_eq!(
            (&items[0]["position"], &items[0]["body"]),
            (&json!(1), &cut)
        );
        for (at, item) in items[1..].iter().enumerate() {
            assert_eq!(item["position"], json!(at + 2));
            assert_eq!(item["body"]["text"], format!("글 {}", at + 251), "{tool:?}");
        }
        // An instruction and its answer are one turn, and each turn is one of its own.
        let turns = items[1..].chunks(2);
        let turns: Vec<_> = turns
            .map(|turn| (&turn[0]["turn"], &turn[1]["turn"]))
            .collect();
        assert!(
            turns.iter().all(|(one, two)| one.is_string() && one == two),
            "{tool:?}"
        );
        assert!(turns.windows(2).all(|two| two[0] != two[1]), "{tool:?}");
        if tool == Tool::Codex {
            assert_eq!(*turns[499].0, json!("long-turn-625"));
        }
    }
}

#[tokio::test]
async fn the_same_talk_opens_the_first_one() {
    let past = [talk("one", "하나"), talk("two", "둘")];
    let one = Outside::new(Tool::Codex, &past).await;
    let request = one.import("one");
    let first = call(&one.client, "agents.import_session", request.clone()).await;
    let again = call(&one.client, "agents.import_session", request).await;
    assert_eq!(again, first);
    let starts = one.starts();
    let second = one.imported("one").await;
    let existing = json!({"task":first["task"],"existing":true});
    assert_eq!((second, one.starts()), (existing, starts));

    let window = one.chat().daemon.client().await;
    let (left, right) = tokio::join!(
        one.imported("two"),
        call(&window, "agents.import_session", one.import("two")),
    );
    assert_eq!(left["task"], right["task"]);
    assert_ne!(left["existing"], right["existing"]);
    assert_eq!(one.tasks().await, 2);
}

#[tokio::test]
async fn an_imported_talk_asks_before_it_goes_on() {
    for tool in LISTING {
        let one = Outside::new(tool, &[talk("kept", "이어서")]).await;
        let imported = one.imported("kept").await;
        let task = &imported["task"];
        let reopened = || one.sent("thread/resume") + one.sent("session/resume");
        assert_eq!(reopened(), 0, "{tool:?}");
        let shown = call(&one.client, "agents.past", json!({"id":task["id"]})).await;
        assert_eq!(shown["carryOn"], json!({"state":"ready","alone":true}));
        let (code, _) = refused(&one.client, "agents.start", go_on(&one, task, false)).await;
        assert_eq!(code, "agents.confirm_alone", "{tool:?}");
        assert_eq!(reopened(), 0, "{tool:?}");
        let new = start(&one.client, go_on(&one, task, true)).await;
        task_when(&one.client, &new, |task| task["chat"]["process"] == "on").await;
        assert_eq!(reopened(), 1, "{tool:?}");
        let sql = format!("SELECT body FROM agents_chats WHERE id='{new}'");
        let record: Value = serde_json::from_str(&one.chat().query(&sql).await[0]).expect("JSON");
        assert_eq!(record["conversation"], json!({"id":"kept","used":true}));
        ends(&one.client, "agents.close", &new, false).await;
    }
}

#[tokio::test]
async fn claude_needs_the_whole_id() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let work = claude.chat.folder.join("작업.a");
    std::fs::create_dir(&work).expect("owned folder");
    // How Claude Code names the folder of its histories.
    let held = |folder: &Path, id: &str| {
        let name = folder.to_str().expect("UTF-8 path").chars();
        let name: String = name
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let folder = claude.config.join("projects").join(name);
        std::fs::create_dir_all(&folder).expect("owned folder");
        std::fs::write(folder.join(format!("{id}.jsonl")), "{}\n").expect("owned record");
    };
    let here = "11111111-2222-4333-8444-555555555555";
    let elsewhere = "22222222-2222-4333-8444-555555555555";
    held(&work, here);
    held(&claude.chat.folder, elsewhere);
    let ask = json!({"profile":"claude","folder":work});
    let listed = call(&client, "agents.import_candidates", ask).await;
    assert_eq!(listed, json!({"state":"byId"}));
    let (code, _) = refused(
        &client,
        "agents.import_session",
        import("claude", &work, &here[..8]),
    )
    .await;
    assert_eq!(code, "agents.invalid_input");
    let nowhere = here.replace('1', "3");
    for (id, why) in [(nowhere.as_str(), "notFound"), (elsewhere, "otherFolder")] {
        let answer = refused(
            &client,
            "agents.import_session",
            import("claude", &work, id),
        )
        .await;
        assert_eq!(answer, reason(why));
    }
    let stored = "SELECT id FROM agents_tasks";
    assert_eq!(claude.chat.query(stored).await, Vec::<String>::new());

    let imported = call(
        &client,
        "agents.import_session",
        import("claude", &work, here),
    )
    .await;
    let task = &imported["task"];
    assert_eq!(
        (&task["state"], &task["workdir"]),
        (&json!("closed"), &json!(work))
    );
    assert_eq!(items(&client, id_of(task)).await, Vec::<Value>::new());
    assert_eq!(claude.starts(), Vec::<Value>::new());
}

#[tokio::test]
async fn pi_and_omp_are_not_read() {
    for tool in [PI, OMP] {
        let one = RpcChat::launched(tool, json!({}));
        let client = one.chat.daemon.client().await;
        let ask = json!({"profile":tool.profile,"folder":one.chat.folder});
        let listed = call(&client, "agents.import_candidates", ask).await;
        assert_eq!(listed, json!({"state":"no","reason":"changes"}), "{tool:?}");
        let request = import(tool.profile, &one.chat.folder, "one");
        let answer = refused(&client, "agents.import_session", request).await;
        assert_eq!(answer, reason("changes"), "{tool:?}");
        assert_eq!(one.received(), Vec::<Value>::new(), "{tool:?}");
    }
}

#[tokio::test]
async fn removing_the_link_keeps_the_original() {
    for tool in LISTING {
        let one = Outside::new(tool, &[talk("kept", "원본")]).await;
        let before = one.record();
        let request = one.import("kept");
        let imported = call(&one.client, "agents.import_session", request.clone()).await;
        let id = imported["task"]["id"].clone();
        let leaves = call(&one.client, "agents.past", json!({"id":id})).await["leaves"].clone();
        assert_eq!(
            (&leaves["branch"], &leaves["cleanup"]),
            (&Value::Null, &json!(false))
        );
        let second = one.import("kept");
        let replay = || {
            one.client.raw_call(
                "agents.import_session",
                second.clone(),
                Some("second".into()),
            )
        };
        let existing = replay().await.expect("existing");
        let starts = one.starts();
        let deleted = call(&one.client, "agents.history_delete", json!({"ids":[id]})).await;
        assert_eq!(deleted, json!({"deleted":[id],"kept":[]}), "{tool:?}");
        assert_eq!(one.record(), before, "{tool:?}");
        assert!(one.chat().folder.is_dir());
        let (code, _) = refused(&one.client, "agents.import_session", request).await;
        assert_eq!(code, "agents.task_deleted");
        assert_eq!(replay().await.expect("cached"), existing);
        assert_eq!((one.starts(), one.tasks().await), (starts, 0));
        let again = one.imported("kept").await;
        assert_eq!(again["existing"], json!(false), "{tool:?}");
        assert_ne!(again["task"]["id"], id);
        assert_eq!(items_of(&one, &again["task"]).await.len(), 3);
    }
}

#[tokio::test]
async fn a_tool_folder_is_checked_before_reading_items() {
    for tool in [Tool::Codex, Tool::OpenCode] {
        let one = Outside::new(tool, &[]).await;
        let alias = one.chat().daemon.home.path().join("alias");
        std::os::unix::fs::symlink(&one.chat().folder, &alias).expect("owned link");
        let linked = talk("linked", "여기");
        one.edit_replies(&format!(
            "s|{}|{}|g",
            one.chat().folder.display(),
            alias.display()
        ));
        let mut gone = talk("gone", "없음");
        gone["folder"] = json!(alias.join("missing"));
        one.set_up(&[linked, gone]);
        let wrong = refused(&one.client, "agents.import_session", one.import("gone")).await;
        assert_eq!(wrong, reason("otherFolder"));
        assert_eq!(one.sent("thread/items/list") + one.sent("session/load"), 0);
        let listed = one.candidates().await;
        assert_eq!(listed["items"][0]["id"], "linked", "{tool:?}");
        let imported = one.imported("linked").await;
        assert_eq!(imported["task"]["workdir"], json!(one.chat().folder));
    }
}

#[tokio::test]
async fn a_preview_token_is_in_neither_title() {
    let url = format!(
        "https://example.org/{}?key=ghp_{}",
        "x".repeat(48),
        "a1B2".repeat(9)
    );
    let past = json!({"id":"url","title":"","items":[{"user":url}]});
    let one = Outside::new(Tool::Codex, &[past]).await;
    let list = one.candidates().await;
    let imported = one.imported("url").await;
    for title in [&list["items"][0]["title"], &imported["task"]["title"]] {
        assert!(!title.as_str().expect("title").contains("ghp_"));
    }
}
