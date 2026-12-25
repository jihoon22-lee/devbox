//! Conversations with OpenCode and Antigravity, with a real daemon, real hosts and `fake-acp.py`.
//! What a file in the folder does to an open conversation is in `chat_acp_folder.rs`.

mod support;

use devbox_cli::client::Client;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::time::Duration;
use support::{acp::*, chat::*, hosts::gone, settings::*, shown::*, trust::*};

const MARK: &str = "run: echo x >> marker";

/// Kills the tool, or its host and the tool with it.
async fn kill_one(acp: &AcpChat, host: bool) {
    let tools = acp.tools();
    assert_eq!(tools.len(), 1);
    let killed = if host {
        acp.chat.hosts()
    } else {
        tools.clone()
    };
    for process in killed {
        kill(Pid::from_raw(process), Signal::SIGKILL).expect("kill");
    }
    gone(tools[0]).await;
}

/// Two conversations in one folder, of which one asks. Its answer counts there alone, also when
/// the daemon was restarted while it asked.
async fn answers_stay_apart(tool: Acp, restart: bool) {
    let mut acp = AcpChat::launched(tool, json!({}));
    let marker = acp.chat.folder.join("marker");
    let mut client = acp.chat.daemon.client().await;
    let other = start(&client, acp.asking("quick")).await;
    state(&client, &other, "idle").await;
    let asking = start(&client, acp.asking(MARK)).await;
    let shown = card(&client, &asking).await;
    if restart {
        let (hosts, tools) = (acp.chat.hosts(), acp.tools());
        assert_eq!((hosts.len(), tools.len()), (2, 2), "{tool:?}");
        drop(client);
        acp.chat.terminate(PATIENCE).await;
        acp.chat.relaunch();
        client = acp.chat.daemon.client().await;
        // The same one, of the same processes.
        assert_eq!(card(&client, &asking).await, shown);
        assert_eq!((acp.chat.hosts(), acp.tools()), (hosts, tools));
    }
    let wrong = response(&other, &shown, "allowOnce");
    let (code, _) = refused(&client, "agents.respond", wrong).await;
    assert_eq!(code, "agents.request_closed", "{tool:?}");
    assert_eq!(card(&client, &asking).await, shown);
    assert!(!marker.exists(), "{tool:?}");

    let allow = response(&asking, &shown, "allowOnce");
    call(&client, "agents.respond", allow.clone()).await;
    state(&client, &asking, "idle").await;
    let (code, _) = refused(&client, "agents.respond", allow).await;
    assert_eq!(code, "agents.request_closed", "{tool:?}");
    let ran = std::fs::read_to_string(&marker).expect("the command ran");
    assert_eq!(ran, "x\n", "{tool:?}");
    let last = said(&client, &asking).await.pop().expect("an answer");
    assert_eq!(last, ("answer".into(), "ran".into()), "{tool:?}");
    let quick = exchange("quick", "echo: quick");
    assert_eq!(said(&client, &other).await, quick, "{tool:?}");
    assert_eq!(acp.conversations().len(), 2, "{tool:?}");
    assert_eq!(acp.starts().len(), 2, "{tool:?}");
}

#[tokio::test]
async fn an_answer_counts_only_where_it_was_asked() {
    for tool in BOTH {
        answers_stay_apart(tool, false).await;
    }
}

#[tokio::test]
async fn an_answer_counts_only_where_it_was_asked_after_a_restart() {
    for tool in BOTH {
        answers_stay_apart(tool, true).await;
    }
}

#[tokio::test]
async fn a_killed_tool_opens_the_same_conversation() {
    let cases = BOTH.map(|tool| [(tool, false), (tool, true)]);
    for (tool, host) in cases.into_iter().flatten() {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.asking("slow: 60")).await;
        turn_open(&acp.chat).await;
        let kept = acp.conversations();
        assert_eq!(kept.len(), 1, "{tool:?}");
        kill_one(&acp, host).await;
        state(&client, &id, "failed").await;
        // [재연결]
        call(&client, "agents.reopen", reopening(&id, 1)).await;
        on_again(&client, &id, 2).await;
        let resumed = acp.got("session/resume");
        let resumed: Vec<_> = resumed.iter().map(|params| &params["sessionId"]).collect();
        assert_eq!(resumed, [&json!(kept[0])], "{tool:?}");
        assert_eq!(acp.got("session/new").len(), 1, "{tool:?}");
        assert_eq!(acp.told(), ["slow: 60"], "{tool:?}");
        submit_now(&client, &id, "next", "send").await;
        accepted_as(&acp.chat, "next").await;
        state(&client, &id, "idle").await;
        assert_eq!(acp.told(), ["slow: 60", "next"], "{tool:?}");
        assert_eq!(acp.conversations(), kept, "{tool:?}");
    }
}

/// OpenCode does not say that a turn of its own is over: that takes 20 s of silence.
#[tokio::test]
async fn a_reservation_waits_for_the_turn_the_tool_started() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.asking("later: 0 slow: 1.5")).await;
        let own = |read: &Value| read["turn"]["by"] == "tool";
        conversation_when(&client, &id, own).await;
        let row = submit(&client, &id, "next", "queue").await;
        assert_eq!(row["state"], "queued", "{tool:?}");
        assert_eq!(acp.told().len(), 1, "{tool:?}");
        accepted_as(&acp.chat, "next").await;
        state(&client, &id, "idle").await;
        let said = said(&client, &id).await;
        let own = said.iter().position(|(_, text)| text.contains("tick14"));
        let sent = said.iter().position(|(_, text)| text == "next");
        assert!(own.is_some() && own < sent, "{said:?}");
        assert_eq!(acp.told(), ["later: 0 slow: 1.5", "next"], "{tool:?}");
    }
}

#[tokio::test]
async fn work_left_behind_is_named_before_the_end() {
    for tool in BOTH {
        let mut acp = AcpChat::new(tool);
        let rest = ("DEVBOX_TEST_IDLE_MS".into(), "1000".into());
        acp.chat.daemon.extra_env.push(rest);
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let idle = start(&client, acp.asking("hi")).await;
        state(&client, &idle, "idle").await;
        let id = start(&client, acp.asking("stay: 300")).await;
        state(&client, &id, "idle").await;
        // The subagent or the schedule.
        let stays = if tool == OPENCODE {
            "child task"
        } else {
            "schedule: * * * * * woken"
        };
        let named = |items: Value| {
            let total = items.as_array().map(Vec::len);
            json!({"turn":false,"items":items,"total":total,"known":true})
        };
        let left = still_runs(&client, "agents.close", &id).await;
        assert_eq!(left, named(json!([stays])), "{tool:?}");
        let words = text("bg: sleep 300");
        let words = submission(&id, "background", words, "send");
        call(&client, "agents.submit", words).await;
        let shown = card(&client, &id).await;
        call(
            &client,
            "agents.respond",
            response(&id, &shown, "allowOnce"),
        )
        .await;
        state(&client, &id, "idle").await;
        let left = still_runs(&client, "agents.close", &id).await;
        assert_eq!(left, named(json!(["sleep 300", stays])), "{tool:?}");
        let sleeps = acp.chat.processes("300");
        assert_eq!(sleeps.len(), 1, "{tool:?}");
        // A rest does not end it either.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(conversation(&client, &id).await["process"], "on");
        assert_eq!(acp.chat.processes("300"), sleeps, "{tool:?}");
        ends(&client, "agents.close", &id, true).await;
        gone(sleeps[0]).await;
        // One that does nothing is ended without a question.
        ends(&client, "agents.close", &idle, false).await;
        assert_eq!(acp.tools(), Vec::<i32>::new(), "{tool:?}");
    }
}

const RULES: &str = "OPENCODE_CONFIG_CONTENT";

/// Neither the task, the conversation, the log nor a command line has the rules.
async fn hides_the_rules(acp: &AcpChat, client: &Client, id: &str) {
    let shown = [conversation(client, id).await, get(client, id).await];
    let shown = shown.iter().map(Value::to_string).chain([acp.chat.log()]);
    for place in shown.chain(acp.command_lines()) {
        assert!(!place.contains(RULES), "{place}");
        assert!(!place.contains("experimental.tool.auto"), "{place}");
    }
}

#[tokio::test]
async fn the_chosen_permission_reaches_the_tool_alone() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = start(&client, acp.asking("hi")).await;
    state(&client, &id, "idle").await;
    let starts = acp.starts();
    let rules = starts[0]["opencode"][RULES].as_str().expect("rules");
    assert!(rules.contains(r#""effect":"ask""#), "{rules}");
    assert!(starts[0]["opencode"]["OPENCODE_CONFIG_PROJECT_DISABLE"].is_string());
    let words = starts[0]["arguments"].as_array().expect("arguments");
    assert_eq!(words.last(), Some(&json!("acp")));
    assert!(!json!(words).to_string().contains(RULES), "{words:?}");
    // At least the host and its tool.
    assert!(acp.command_lines().len() >= 2);
    hides_the_rules(&acp, &client, &id).await;
    // Nor does an error.
    let refused = json!({"code":-32603,"message":"cannot open this"});
    acp.set_up(json!({"errors":{"session/new":refused}}));
    let id = start(&client, acp.asking("hi")).await;
    state(&client, &id, "failed").await;
    let read = conversation(&client, &id).await;
    let why = read["failure"].to_string();
    assert!(why.contains("cannot open this"), "{read}");
    assert!(acp.starts()[1]["opencode"][RULES].is_string());
    hides_the_rules(&acp, &client, &id).await;

    let acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let mut request = acp.request("hi");
    request["settings"] = json!({"permission":"plan"});
    let id = start(&client, request).await;
    state(&client, &id, "idle").await;
    let set = acp.got("session/set_config_option");
    let mode = |params: &&Value| params["configId"] == "mode" && params["value"] == "plan";
    assert_eq!(set.iter().filter(mode).count(), 1, "{set:?}");
    let read = conversation(&client, &id).await;
    assert_eq!(read["reported"]["permission"]["value"], "plan");
}

#[tokio::test]
async fn opencode_asks_where_nobody_decided() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = start(&client, acp.request(MARK)).await;
    let shown = card(&client, &id).await;
    assert!(!acp.chat.folder.join("marker").exists());
    let refusal = shown["body"]["answers"].as_array().expect("answers").last();
    let refusal = refusal.and_then(Value::as_str).expect("a refusal");
    call(&client, "agents.respond", response(&id, &shown, refusal)).await;
    state(&client, &id, "idle").await;
    assert!(!acp.chat.folder.join("marker").exists());
}

/// What `permissionLockedBy` is for a conversation of the profile `other`, which runs `command`,
/// in a folder with `files`.
async fn locked_by(tool: Acp, command: &str, files: &[&str]) -> Value {
    let mut acp = AcpChat::new(tool);
    acp.profile(command);
    for file in files {
        put(&acp.chat.folder, file);
    }
    acp.chat.daemon.launch();
    let client = acp.chat.daemon.client().await;
    let mut request = acp.request("");
    request["profile"] = json!("other");
    if command.starts_with("OPENCODE_") {
        let (code, _) = refused(&client, "agents.start", request).await;
        assert_eq!(code, "agents.chat_unsupported");
        assert!(acp.starts().is_empty());
        return json!("refused");
    }
    let id = if files.is_empty() {
        start(&client, request).await
    } else {
        start_with(&client, &request, "use").await
    };
    let read = on_in(&client, &id, 1).await;
    assert_eq!(
        read["permissions"] == json!([]),
        !read["permissionLockedBy"].is_null(),
        "{command} {files:?}"
    );
    read["permissionLockedBy"].clone()
}

#[tokio::test]
async fn what_locks_the_permission_is_told() {
    let cases: [(Acp, &str, &[&str], Value); 8] = [
        (ANTIGRAVITY, "agy", &[], Value::Null),
        (
            ANTIGRAVITY,
            "agy --dangerously-skip-permissions",
            &[],
            json!("command"),
        ),
        (ANTIGRAVITY, "agy", &[".agents/hooks.json"], json!("folder")),
        (
            ANTIGRAVITY,
            "agy",
            &[".agents/mcp_config.json"],
            Value::Null,
        ),
        (OPENCODE, "opencode", &[], Value::Null),
        (
            OPENCODE,
            "OPENCODE_DISABLE_PROJECT_CONFIG=0 opencode",
            &[],
            json!("refused"),
        ),
        (
            OPENCODE,
            "OPENCODE_CONFIG_CONTENT='{}' opencode",
            &[],
            json!("refused"),
        ),
        (OPENCODE, "opencode", &["opencode.json"], json!("folder")),
    ];
    for (tool, command, files, expected) in cases {
        let locked = locked_by(tool, command, files).await;
        assert_eq!(locked, expected, "{command} {files:?}");
    }
}

/// Both of them once `each` says so.
async fn both(client: &Client, ids: &[String; 2], ready: impl Fn(&Value) -> bool) {
    for id in ids {
        conversation_when(client, id, &ready).await;
    }
}

fn opened(read: &Value) -> bool {
    read["process"] == "on"
}

#[tokio::test]
async fn only_opencode_opens_its_first_conversation_alone() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({"delays":{"session/new":1.5}}));
        let client = acp.chat.daemon.client().await;
        let first = start(&client, acp.asking("")).await;
        until("the first is being opened", || {
            acp.got("session/new").len() == 1
        })
        .await;
        let second = start(&client, acp.asking("")).await;
        if tool == OPENCODE {
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!((acp.starts().len(), acp.chat.hosts().len()), (1, 1));
            let waits = conversation(&client, &second).await;
            assert_eq!(waits["process"], "starting");
            conversation_when(&client, &first, opened).await;
        }
        both(&client, &[first, second], opened).await;
        // From the first that opened on, they open at the same time.
        let more = [
            start(&client, acp.asking("")).await,
            start(&client, acp.asking("")).await,
        ];
        until("both are being opened", || {
            acp.got("session/new").len() == 4
        })
        .await;
        let open = [
            conversation(&client, &more[0]).await,
            conversation(&client, &more[1]).await,
        ];
        assert!(!open.iter().any(opened), "{tool:?} {open:?}");
        both(&client, &more, opened).await;
    }
}

/// The first of them is being opened and stays so.
async fn an_opening_without_an_end() -> (AcpChat, Client, String) {
    let acp = AcpChat::launched(OPENCODE, json!({"delays":{"session/new":80}}));
    let client = acp.chat.daemon.client().await;
    let first = start(&client, acp.asking("one")).await;
    until("the first is being opened", || {
        acp.got("session/new").len() == 1
    })
    .await;
    // Whatever is started from now on opens at once.
    acp.set_up(json!({}));
    (acp, client, first)
}

/// Start returns the reservation. Only a stored generation is waiting for its turn
/// and can be closed while the task still says preparing.
async fn waiting_for_first(acp: &AcpChat, client: &Client) -> String {
    let id = start(client, acp.asking("two")).await;
    conversation_when(client, &id, |chat| {
        chat["generation"] == 1 && chat["process"] == "starting"
    })
    .await;
    id
}

#[tokio::test]
async fn a_conversation_that_waits_for_its_turn_can_be_ended() {
    let (acp, client, first) = an_opening_without_an_end().await;
    let ended = waiting_for_first(&acp, &client).await;
    let last = start(&client, acp.asking("three")).await;
    // The start answers before the conversation has a tool that can be ended.
    conversation_when(&client, &ended, |read| read["generation"] == 1).await;
    ends(&client, "agents.close", &ended, false).await;
    assert_eq!(get(&client, &ended).await["state"], "closed");
    assert_eq!(acp.starts().len(), 1);
    ends(&client, "agents.close", &first, false).await;
    state(&client, &last, "idle").await;
    assert_eq!(acp.told(), ["three"]);
    assert_eq!(acp.starts().len(), 2);
}

#[tokio::test]
async fn what_waited_for_its_turn_when_the_daemon_ended_is_sent_once() {
    let (mut acp, client, first) = an_opening_without_an_end().await;
    let id = waiting_for_first(&acp, &client).await;
    drop(client);
    acp.chat.terminate(PATIENCE).await;
    acp.chat.relaunch();
    let client = acp.chat.daemon.client().await;
    state(&client, &id, "failed").await;
    let read = conversation(&client, &id).await;
    let kept = &read["queue"]["items"];
    assert_eq!(
        (&kept[0]["state"], &kept[1]),
        (&json!("queued"), &Value::Null)
    );
    // [재연결] waits like a start: the first is still being opened.
    call(&client, "agents.reopen", reopening(&id, 1)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(acp.starts().len(), 1);
    ends(&client, "agents.close", &first, false).await;
    on_in(&client, &id, 2).await;
    assert_eq!(acp.told(), Vec::<String>::new());
    let resume = json!({"id":id,"generation":2,"change":{"type":"resume"}});
    call(&client, "agents.queue", resume).await;
    until("it is sent", || !acp.told().is_empty()).await;
    state(&client, &id, "idle").await;
    assert_eq!(said(&client, &id).await, exchange("two", "echo: two"));
    assert_eq!(acp.told(), ["two"]);
}

/// The commands that prepare a new work folder run before the tool, and nothing limits them.
#[tokio::test]
async fn the_wait_for_a_turn_has_an_end() {
    let mut acp = AcpChat::new(OPENCODE);
    let limit = ("DEVBOX_TEST_TURN_MS".into(), "6000".into());
    acp.chat.daemon.extra_env.push(limit);
    acp.chat.daemon.launch();
    let client = acp.chat.daemon.client().await;
    let setup = [(".devbox/devbox.toml", "[agent]\nsetup=['sleep 300']\n")];
    let project = project(&acp.chat, &client, &setup).await;
    let mut request = in_worktree(&project);
    request["profile"] = json!(OPENCODE.profile);
    let first = start(&client, request).await;
    until("it prepares", || acp.chat.processes("300").len() == 1).await;
    let second = start(&client, acp.asking("two")).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(acp.chat.hosts().len(), 1);
    state(&client, &second, "idle").await;
    assert_eq!(acp.told(), ["two"]);
    assert_eq!(get(&client, &first).await["state"], "preparing");
    assert_eq!(acp.chat.processes("300").len(), 1);
}

/// A conversation gets no folder of hooks: one that lies there is in nobody's way and stays.
#[tokio::test]
async fn antigravity_opens_in_a_new_work_folder() {
    let acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let project = project(&acp.chat, &client, &[("a.txt", "a")]).await;
    let user = acp.chat.daemon.home.path();
    let work = user.join("projects/app-agents/beside");
    let hooks = user.join("projects/app-agents/beside.agy-hooks");
    std::fs::create_dir_all(&hooks).expect("folder of hooks");
    std::fs::write(hooks.join("kept"), "x").expect("file");
    let mut request = in_worktree(&project);
    request["profile"] = json!(ANTIGRAVITY.profile);
    request["target"]["branch"] = json!("beside");
    let id = start(&client, request).await;
    state(&client, &id, "idle").await;
    assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
    assert_eq!(get(&client, &id).await["worktreePath"], json!(work));
    assert_eq!(acp.starts()[0]["cwd"], json!(work));
    let names = std::fs::read_dir(&hooks).expect("folder of hooks");
    let names: Vec<_> = names
        .map(|entry| entry.expect("file").file_name())
        .collect();
    assert_eq!(names, ["kept"]);
}

/// Each takes 5 s to open and has 9 s for it, which both together do not fit into.
#[tokio::test]
async fn the_wait_for_a_turn_is_no_part_of_the_opening() {
    let mut acp = AcpChat::new(OPENCODE);
    acp.set_up(json!({"delays":{"session/new":5}}));
    let limit = ("DEVBOX_TEST_OPEN_MS".into(), "9000".into());
    acp.chat.daemon.extra_env.push(limit);
    acp.chat.daemon.launch();
    let client = acp.chat.daemon.client().await;
    let first = start(&client, acp.asking("one")).await;
    let second = start(&client, acp.asking("two")).await;
    for id in [&first, &second] {
        state(&client, id, "idle").await;
    }
    let mut told = acp.told();
    told.sort();
    assert_eq!(told, ["one", "two"]);
}

#[tokio::test]
async fn the_next_has_its_turn_when_the_first_did_not_open() {
    let setup =
        json!({"errors":{"session/new":{"code":-32000,"message":"Authentication required"}}});
    let acp = AcpChat::launched(OPENCODE, setup);
    let client = acp.chat.daemon.client().await;
    let first = start(&client, acp.asking("one")).await;
    let second = start(&client, acp.asking("two")).await;
    for id in [&first, &second] {
        state(&client, id, "failed").await;
    }
    assert_eq!(acp.starts().len(), 2);
}
