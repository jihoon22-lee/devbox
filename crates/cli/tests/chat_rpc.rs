//! Conversations with Pi and omp, with a real daemon, real hosts, `fake-pi.py` and `fake-omp.py`.
//! What a file in the folder does to them is in `chat_rpc_folder.rs`.

mod support;

use nix::{
    fcntl::{Flock, FlockArg},
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::time::Duration;
use support::{chat::*, hosts::gone, rpc::*, settings::*, shown::*, trust::*};

const MARK: &str = "run: echo x >> marker";

/// Waits for one alert of the instance, and that no second one follows.
async fn alerts_once(alerts: &mut devbox_cli::client::Subscription, case: &str) {
    tokio::time::timeout(PATIENCE, alerts.next_event())
        .await
        .expect(case)
        .expect("event");
    let more = tokio::time::timeout(Duration::from_millis(700), alerts.next_event()).await;
    assert!(more.is_err(), "{case}: one alert");
}

/// Kills the tool as if it had crashed.
async fn kill_tool(rpc: &RpcChat) {
    let tools = rpc.tools();
    assert_eq!(tools.len(), 1);
    kill(Pid::from_raw(tools[0]), Signal::SIGKILL).expect("kill");
    gone(tools[0]).await;
}

/// The first call of the model fails, its retry is answered, and what waited behind is a run of
/// its own.
#[tokio::test]
async fn an_answer_after_a_retry_and_what_waited_alerts_once() {
    for tool in BOTH {
        let rpc = RpcChat::launched(tool, json!({}));
        let client = rpc.chat.daemon.client().await;
        let subscribed = client.subscribe("agents.attention").await;
        let mut alerts = subscribed.expect("subscribe");
        let id = start(&client, rpc.request("retry: later")).await;
        let task = state(&client, &id, "idle").await;
        alerts_once(&mut alerts, tool.profile).await;
        assert_eq!(task["attention"]["kind"], "idle", "{tool:?} {task}");
        assert_eq!(task["attention"]["message"], "echo: later", "{tool:?}");
        let said = said(&client, &id).await;
        let answers: Vec<_> = said.iter().filter(|(kind, _)| kind == "answer").collect();
        let texts: Vec<_> = answers.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(texts, ["answered", "echo: later"], "{tool:?} {said:?}");
        assert_eq!(rpc.told(), ["retry: later"], "{tool:?}");
    }
}

#[tokio::test]
async fn an_answer_that_fails_after_it_was_accepted_alerts_as_failed() {
    for tool in BOTH {
        for code in ["400", "500"] {
            let rpc = RpcChat::launched(tool, json!({}));
            let client = rpc.chat.daemon.client().await;
            let subscribed = client.subscribe("agents.attention").await;
            let mut alerts = subscribed.expect("subscribe");
            let id = start(&client, rpc.request(&format!("fail: {code}"))).await;
            let case = format!("{} {code}", tool.profile);
            alerts_once(&mut alerts, &case).await;
            let task = state(&client, &id, "idle").await;
            assert_eq!(task["attention"]["kind"], "failed", "{case} {task}");
            let rows = rpc.chat.rows().await;
            let accepted = rows.len() == 1 && rows[0].ends_with(":accepted");
            assert!(accepted, "{case} {rows:?}");
            assert_eq!(rpc.told().len(), 1, "{case}");
        }
    }
}

#[tokio::test]
async fn an_allowed_command_runs_once_and_a_refused_one_never() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let marker = rpc.chat.folder.join("marker");
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request(MARK)).await;
    let shown = card(&client, &id).await;
    assert!(!marker.exists());
    call(&client, "agents.respond", response(&id, &shown, "refuse")).await;
    state(&client, &id, "idle").await;
    // Too late to change it.
    let allow = response(&id, &shown, "allowOnce");
    let (code, _) = refused(&client, "agents.respond", allow).await;
    assert_eq!(code, "agents.request_closed");
    assert!(!marker.exists());

    let again = submission(&id, "again", text(MARK), "send");
    call(&client, "agents.submit", again).await;
    let shown = card(&client, &id).await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow.clone()).await;
    state(&client, &id, "idle").await;
    let (code, _) = refused(&client, "agents.respond", allow).await;
    assert_eq!(code, "agents.request_closed");
    let ran = std::fs::read_to_string(&marker).expect("the command ran");
    assert_eq!(ran, "x\n");
    assert_eq!(rpc.got("extension_ui_response").len(), 2);
}

#[tokio::test]
async fn an_approval_outlives_the_daemon_and_is_heard_once() {
    let mut rpc = RpcChat::launched(OMP, json!({}));
    let marker = rpc.chat.folder.join("marker");
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request(MARK)).await;
    let shown = card(&client, &id).await;
    let (hosts, tools) = (rpc.chat.hosts(), rpc.tools());
    assert_eq!((hosts.len(), tools.len()), (1, 1));
    drop(client);
    rpc.chat.terminate(PATIENCE).await;
    rpc.chat.relaunch();
    let client = rpc.chat.daemon.client().await;
    assert_eq!(card(&client, &id).await, shown);
    assert_eq!((rpc.chat.hosts(), rpc.tools()), (hosts, tools));
    assert!(!marker.exists());
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &id, "idle").await;
    assert_eq!(rpc.got("extension_ui_response").len(), 1);
    let ran = std::fs::read_to_string(&marker).expect("the command ran");
    assert_eq!(ran, "x\n");
    assert_eq!(rpc.told(), [MARK]);
}

#[tokio::test]
async fn a_killed_tool_opens_the_same_conversation() {
    for tool in BOTH {
        let rpc = RpcChat::launched(tool, json!({}));
        let client = rpc.chat.daemon.client().await;
        let id = start(&client, rpc.unasked("slow: 20")).await;
        until("the command runs", || {
            rpc.chat.processes("sleep").len() == 1
        })
        .await;
        let kept = rpc.conversations();
        assert_eq!(kept.len(), 1, "{tool:?}");
        kill_tool(&rpc).await;
        state(&client, &id, "failed").await;
        // [재연결]
        call(&client, "agents.reopen", reopening(&id, 1)).await;
        on_again(&client, &id, 2).await;
        assert_eq!(rpc.told(), ["slow: 20"], "{tool:?}");
        submit_now(&client, &id, "next", "send").await;
        accepted_as(&rpc.chat, "next").await;
        state(&client, &id, "idle").await;
        assert_eq!(rpc.told(), ["slow: 20", "next"], "{tool:?}");
        assert_eq!(rpc.conversations(), kept, "{tool:?}");
        let arguments = rpc.starts()[1]["args"].to_string();
        let file = kept[0].display().to_string();
        assert!(arguments.contains(&file), "{tool:?} {arguments}");
        let said = said(&client, &id).await;
        let asked = said.iter().filter(|(kind, _)| kind == "user").count();
        assert_eq!(asked, 2, "{tool:?} {said:?}");
    }
}

/// omp says that another process writes the conversation, and would go on in a new one. Pi says
/// nothing of the kind.
#[tokio::test]
async fn a_conversation_another_omp_writes_is_not_opened() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("hi")).await;
    state(&client, &id, "idle").await;
    kill_tool(&rpc).await;
    off(&client, &id).await;
    let kept = rpc.conversations();
    // It is named after the conversation, which is the end of the name of its file.
    let name = kept[0].file_stem().and_then(|name| name.to_str());
    let (_, talk) = name.expect("name").rsplit_once('_').expect("ID");
    let lock = std::fs::File::options()
        .write(true)
        .open(kept[0].with_file_name(format!("{talk}.lock")));
    let other = Flock::lock(lock.expect("lock"), FlockArg::LockExclusiveNonblock);
    let other = other.expect("the killed one holds nothing");

    submit(&client, &id, "next", "send").await;
    let task = state(&client, &id, "failed").await;
    let failure = rpc.chat.record().await["failure"].clone();
    assert_eq!(
        failure,
        json!({"type":"open","why":{"type":"inUse"}}),
        "{task}"
    );
    assert_eq!(rpc.told(), ["hi"]);
    until("omp has ended", || rpc.tools().is_empty()).await;

    drop(other);
    call(&client, "agents.reopen", reopening(&id, 2)).await;
    on_again(&client, &id, 3).await;
    assert_eq!(rpc.conversations(), kept);
}

/// A service with a name is started by omp's own daemon, and outlives the tool.
#[tokio::test]
async fn a_service_omp_left_is_named_before_the_end() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("serve: sleep 29")).await;
    let shown = card(&client, &id).await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &id, "idle").await;
    until("the service runs", || rpc.chat.processes("29").len() == 1).await;
    let left = still_runs(&client, "agents.close", &id).await;
    assert_eq!(left["turn"], false, "{left}");
    let items = left["items"].as_array().expect("items");
    let named = |item: &Value| item.as_str().is_some_and(|item| item.contains("sleep 29"));
    assert!(items.iter().any(named), "{left}");
    let mut running = rpc.chat.processes("29");
    running.extend(rpc.tools());
    ends(&client, "agents.close", &id, true).await;
    for pid in running {
        gone(pid).await;
    }
    assert_eq!(rpc.chat.hosts(), Vec::<i32>::new());
}

#[tokio::test]
async fn omp_asks_where_nobody_decided_and_not_where_the_user_did() {
    for decided in [false, true] {
        let mut rpc = RpcChat::new(OMP);
        if decided {
            let settings = "tools:\n  approvalMode: yolo\n";
            std::fs::write(rpc.dir.join("config.yml"), settings).expect("settings");
        }
        rpc.chat.daemon.launch();
        let marker = rpc.chat.folder.join("marker");
        let client = rpc.chat.daemon.client().await;
        let id = start(&client, rpc.request(MARK)).await;
        if !decided {
            let shown = card(&client, &id).await;
            assert!(!marker.exists());
            call(&client, "agents.respond", response(&id, &shown, "refuse")).await;
        }
        state(&client, &id, "idle").await;
        assert_eq!(marker.exists(), decided);
        let answers = rpc.got("extension_ui_response").len();
        assert_eq!(answers, usize::from(!decided));
        let read = conversation(&client, &id).await;
        let mode = if decided { "yolo" } else { "always-ask" };
        assert_eq!(read["reported"]["permission"]["value"], mode, "{read}");
    }
}

/// omp starts in an empty folder, where such a word names something else.
#[tokio::test]
async fn a_command_that_leans_on_the_folder_opens_no_conversation() {
    let mut rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("hi")).await;
    state(&client, &id, "idle").await;
    kill_tool(&rpc).await;
    off(&client, &id).await;
    drop(client);
    rpc.chat.terminate(PATIENCE).await;
    let leaning = |id: &str, command: &str| {
        format!("[[agents.profiles]]\nid='{id}'\nlabel='{id}'\ncommand='{command}'\nhooks='omp'\n")
    };
    let profiles = leaning("omp", "omp --extension ./mine.ts") + &leaning("other", "bin/omp");
    rpc.chat.daemon.write_config(&profiles);
    rpc.chat.relaunch();
    let client = rpc.chat.daemon.client().await;

    for profile in ["omp", "other"] {
        let mut request = rpc.request("hi");
        request["profile"] = json!(profile);
        let (code, _) = refused(&client, "agents.start", request).await;
        assert_eq!(code, "agents.chat_unsupported");
    }
    let tasks = call(&client, "agents.list", json!({})).await;
    assert_eq!(tasks["items"].as_array().expect("tasks").len(), 1);

    let (code, _) = refused(&client, "agents.reopen", reopening(&id, 1)).await;
    assert_eq!(code, "agents.chat_unsupported");
    assert_eq!(conversation(&client, &id).await["generation"], 1);
    assert_eq!(rpc.starts().len(), 1);
}

/// In a terminal the same command stands in the folder the user has chosen.
#[tokio::test]
async fn omp_with_such_a_command_still_opens_a_terminal() {
    let mut rpc = RpcChat::new(OMP);
    rpc.profile("omp --extension ./mine.ts");
    rpc.chat.daemon.launch();
    let client = rpc.chat.daemon.client().await;
    let mut request = rpc.request("");
    request["profile"] = json!("other");
    request["mode"] = json!("cli");
    start(&client, request).await;
    until("omp has started", || rpc.starts().len() == 1).await;
    let start = &rpc.starts()[0];
    assert_eq!(start["args"], json!(["--extension", "./mine.ts"]));
    assert_eq!(start["cwd"], json!(rpc.chat.folder));
}
