//! The steps of an ending: what waits for it, what is ended with it, and how one that was cut off
//! goes on.

mod support;

use serde_json::json;
use std::path::Path;
use support::chat::*;
use support::hosts::{alive, gone};

fn nothing_runs(chat: &Chat) -> bool {
    chat.hosts().is_empty() && chat.tools().is_empty()
}

#[tokio::test]
async fn nothing_opens_while_a_task_ends() {
    let chat = Chat::launched();
    let slowly = vec![json!({"sleep":3000}), json!({"exit":0})];
    chat.write_script(on("close", slowly));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let other = chat.daemon.client().await;
    let started = chat.received().len();
    let end = ends(&client, "agents.close", &id, false);
    let send = async {
        until("the tool is told to end", || {
            let received = chat.received();
            received.iter().any(|line| line.get("close").is_some())
        })
        .await;
        refused(
            &other,
            "agents.submit",
            submission(&id, "late", text("late"), "send"),
        )
        .await
    };
    let (closed, (code, _)) = tokio::join!(end, send);
    assert_eq!(closed["state"], "closed");
    assert_eq!(code, "agents.bad_state");
    until("nothing runs", || nothing_runs(&chat)).await;
    let received = chat.received();
    let later = &received[started..];
    assert!(
        later.iter().all(|line| line.get("argv").is_none()),
        "{later:?}"
    );
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn a_confirmed_reopening_ends_what_it_named() {
    reopens_as_confirmed(false).await;
    reopens_as_confirmed(true).await;
}

/// `meanwhile`: the tool ended by itself while the user read the list.
async fn reopens_as_confirmed(meanwhile: bool) {
    let chat = Chat::launched();
    let sleep = json!({"spawn":["sleep","300"]});
    chat.write_script(json!([
        {"on":"instruct","do":[accepted(), turn_started(), sleep]},
        {"on":"interrupt","do":[]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    until("it left a server", || !chat.spawned().is_empty()).await;
    let server = chat.spawned()[0];
    let turn = chat.record().await["turn"]["id"].clone();
    let params = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", params).await;
    let reopen = json!({"id":id,"generation":1});
    let early = refused(&client, "agents.reopen", reopen.clone()).await;
    assert_eq!(early.0, "agents.turn_running", "it may still stop");
    // As if ten seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.stopping',0)")
        .await;
    let (_, left) = refused(&client, "agents.reopen", reopen.clone()).await;
    assert_eq!(left["items"], json!(["sleep 300"]));
    let reopen = confirmed(&client, "agents.reopen", reopen).await;
    assert!(alive(server));
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
    if meanwhile {
        let tool = nix::unistd::Pid::from_raw(chat.tools()[0]);
        nix::sys::signal::kill(tool, nix::sys::signal::Signal::SIGKILL).expect("signal");
        task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
        assert!(alive(server), "it was started apart");
    }
    chat.write_script(json!([]));
    let task = call(&client, "agents.reopen", reopen).await;
    assert_eq!(task["chat"]["generation"], 2);
    gone(server).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
}

#[tokio::test]
async fn a_teardown_that_writes_a_log_ends_after_one_more_yes() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    // The log beside the folder outlives it.
    let config = "[agent]\nteardown=['echo x >> teardown.log; echo x >> \"$HOME/teardowns\"']\n";
    let project = project(&chat, &client, &[(".devbox/devbox.toml", config)]).await;
    let id = start(&client, in_worktree(&project)).await;
    state(&client, &id, "idle").await;
    let params = ending(&client, "agents.discard", &id, false).await;
    let (code, _) = refused(&client, "agents.discard", params).await;
    assert_eq!(code, "agents.state_changed");
    let task = get(&client, &id).await;
    assert_eq!(
        (&task["state"], &task["chat"]["process"]),
        (&json!("review"), &json!("off"))
    );
    let closed = ends(&client, "agents.discard", &id, false).await;
    assert_eq!(closed["state"], "closed");
    let log = std::fs::read_to_string(chat.daemon.home.path().join("teardowns"));
    assert_eq!(log.expect("log"), "x\n");
}

#[tokio::test]
async fn an_unreadable_conversation_can_be_ended() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", held_turn(&gate)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "later", "queue").await;
    chat.execute("UPDATE agents_chats SET body='{'").await;
    let left = still_runs(&client, "agents.close", &id).await;
    assert_eq!(left["known"], false, "{left}");
    assert!(!nothing_runs(&chat));
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
    assert_eq!(closed["chat"]["waiting"], 0);
    until("nothing runs", || nothing_runs(&chat)).await;
    let rows = chat.rows().await;
    assert!(rows.contains(&"later:withdrawn".to_owned()), "{rows:?}");
}

#[tokio::test]
async fn a_failed_merge_keeps_the_conversation() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", held_turn(&gate)));
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[("shared", "before\n")]).await;
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "running").await;
    turn_open(&chat).await;
    submit(&client, &id, "later", "queue").await;
    let folder = task["worktreePath"].as_str().expect("work folder");
    let repo = chat.daemon.home.path().join("projects/app");
    for (folder, words) in [(Path::new(folder), "theirs\n"), (&repo, "ours\n")] {
        std::fs::write(folder.join("shared"), words).expect("file");
        chat.daemon.git(folder, &["commit", "-qam", "change"]);
    }
    let left = still_runs(&client, "agents.merge", &id).await;
    assert_eq!(left["turn"], true);
    let params = ending(&client, "agents.merge", &id, true).await;
    let (code, _) = refused(&client, "agents.merge", params).await;
    assert_eq!(code, "agents.conflict");
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "review");
    assert_eq!(task["chat"]["process"], "off");
    assert!(task["attention"].is_null(), "{task}");
    let record = chat.record().await;
    assert_eq!(record["paused"], "user");
    assert!(record["failure"].is_null());
    until("nothing runs", || nothing_runs(&chat)).await;
    chat.write_script(json!([]));
    submit(&client, &id, "B", "send").await;
    chat.rows_when(|rows| rows.contains(&"B:accepted".to_owned()))
        .await;
    let task = state(&client, &id, "idle").await;
    assert_eq!(task["chat"]["generation"], 2);
    let after = chat.record().await;
    assert_eq!(after["conversation"]["id"], record["conversation"]["id"]);
    assert_eq!(chat.told(), ["hi", "B"], "what waited waits on");
}

#[tokio::test]
async fn a_stop_between_ending_and_closing_can_be_repeated() {
    let mut chat = Chat::faulted("close.stopped");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let params = json!({"id":id,"stopRunning":false});
    let cut = client.raw_call("agents.close", params, None).await;
    assert!(cut.is_err(), "the daemon ended itself");
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "idle");
    assert_eq!(task["chat"]["process"], "off");
    assert!(nothing_runs(&chat));
    let closed = ends(&client, "agents.close", &id, false).await;
    assert_eq!(closed["state"], "closed");
}

#[tokio::test]
async fn a_refused_ending_lets_go() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(held(&gate, 1));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "next", "queue").await;
    still_runs(&client, "agents.close", &id).await;
    std::fs::write(&gate, "").expect("gate");
    // What waited goes out as if nobody had asked.
    chat.rows_when(|rows| rows.contains(&"next:accepted".to_owned()))
        .await;
    let items = items_when(&client, &id, |items| of_kind(items, "answer").len() == 2).await;
    assert!(notices(&items, "toolEnded").is_empty());
    state(&client, &id, "idle").await;
}

/// Whether the refusal of what was confirmed once names a turn.
async fn asked_again(client: &devbox_cli::client::Client, params: &serde_json::Value) -> bool {
    let (code, detail) = refused(client, "agents.close", params.clone()).await;
    assert_eq!(code, "agents.work_running");
    assert_ne!(detail["state"], params["confirmed"]);
    detail["turn"] == true
}

#[tokio::test]
async fn an_instruction_that_went_out_meanwhile_is_asked_about() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut first = held_turn(&gate);
    first.push(turn_ended());
    chat.write_script(json!([
        {"on":"instruct","do":first},
        {"on":"instruct","do":[accepted(), turn_started()]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "next", "queue").await;
    let close = json!({"id":id,"stopRunning":false});
    let early = confirmed(&client, "agents.close", close.clone()).await;
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.contains(&"next:accepted".to_owned()))
        .await;
    assert!(
        asked_again(&client, &early).await,
        "a turn nobody was shown"
    );
    assert_eq!(get(&client, &id).await["state"], "running");
    assert!(!nothing_runs(&chat));
    let params = confirmed(&client, "agents.close", close).await;
    let closed = call(&client, "agents.close", params).await;
    assert_eq!(closed["state"], "closed");
    until("nothing runs", || nothing_runs(&chat)).await;
}

/// The user confirms the list between `before` and `after`, in which nothing new begins.
async fn stays_confirmed(mut before: Vec<serde_json::Value>, after: Vec<serde_json::Value>) {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let done = gate.with_extension("done");
    before.extend([json!({"spawn":["sleep","300"]}), json!({"waitFor":gate})]);
    before.extend(after);
    before.push(json!({"spawn":["touch", done]}));
    chat.write_script(on("instruct", before));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    until("it left a server", || !chat.spawned().is_empty()).await;
    let server = chat.spawned()[0];
    let close = json!({"id":id,"stopRunning":false});
    let left = refused(&client, "agents.close", close.clone()).await.1;
    assert_eq!((&left["turn"], &left["total"]), (&json!(true), &json!(1)));
    let params = confirmed(&client, "agents.close", close).await;
    std::fs::write(&gate, "").expect("gate");
    until("the tool went on", || done.exists()).await;
    let closed = call(&client, "agents.close", params).await;
    assert_eq!(closed["state"], "closed");
    gone(server).await;
}

#[tokio::test]
async fn what_was_shown_may_go_on_and_end() {
    // On its way, and then its turn.
    stays_confirmed(vec![], vec![accepted(), turn_started()]).await;
    // Its turn, and then only what that left.
    stays_confirmed(vec![accepted(), turn_started()], vec![turn_ended()]).await;
}

#[tokio::test]
async fn a_confirmation_does_not_outlive_its_generation() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![
        accepted(),
        turn_started(),
        json!({"spawn":["sleep","300"]}),
        turn_ended(),
        json!({"waitFor":gate}),
        json!({"exit":0}),
    ];
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let close = json!({"id":id,"stopRunning":false});
    let early = confirmed(&client, "agents.close", close.clone()).await;
    std::fs::write(&gate, "").expect("gate");
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    chat.write_script(json!([]));
    call(&client, "agents.reopen", json!({"id":id,"generation":1})).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
    assert!(!asked_again(&client, &early).await, "no turn is open");
    let server = chat.spawned()[0];
    assert!(alive(server) && !nothing_runs(&chat));
    let params = confirmed(&client, "agents.close", close).await;
    call(&client, "agents.close", params).await;
    gone(server).await;
}

/// The tool begins a turn by itself after nothing was found to run and before anything ends.
async fn begins_meanwhile(method: &str, in_the_project: bool) {
    let mut chat = Chat::new();
    let file = |name: &str| chat.daemon.home.path().join(name);
    let (armed, gate, seen) = (file("armed"), file("gate"), file("seen"));
    // Only what an ending checks once it holds the conversation counts commits.
    let git = format!(
        "#!/bin/sh\ncase \" $* \" in *\" rev-list \"*) if [ -e '{}' ]; then touch '{}'; \
         while [ ! -e '{}' ]; do sleep 0.02; done; fi;; esac\nexec /usr/bin/git \"$@\"\n",
        armed.display(),
        gate.display(),
        seen.display()
    );
    chat.fake("git", &git);
    let own = json!({"turn":"own","by":"tool","quiet":false});
    let mut actions = vec![accepted(), turn_started(), turn_ended()];
    actions.extend([json!({"waitFor":gate}), event("turnStarted", own)]);
    chat.write_script(on("instruct", actions));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let request = if in_the_project {
        request(json!({"kind":"project","projectId":project}), "synth", "hi")
    } else {
        in_worktree(&project)
    };
    let id = start(&client, request).await;
    let task = state(&client, &id, "idle").await;
    let folder = Path::new(task["workdir"].as_str().expect("work folder"));
    chat.daemon
        .git(folder, &["commit", "--allow-empty", "-qm", "work"]);
    let params = ending(&client, method, &id, false).await;
    std::fs::write(&armed, "").expect("armed");
    let (refusal, ()) = tokio::join!(refused(&client, method, params), async {
        turn_open(&chat).await;
        std::fs::write(&seen, "").expect("seen");
    });
    let (code, detail) = refusal;
    assert_eq!(code, "agents.work_running", "{method}: {detail}");
    assert_eq!(detail["turn"], true, "{method}: {detail}");
    let after = get(&client, &id).await;
    assert_eq!(
        (&after["state"], &after["chat"]["process"]),
        (&json!("running"), &json!("on")),
        "{method}"
    );
    assert!(folder.exists() && !nothing_runs(&chat), "{method}");
}

#[tokio::test]
async fn a_turn_that_begins_before_the_end_is_named() {
    for method in [
        "agents.merge",
        "agents.pr",
        "agents.discard",
        "agents.rebase",
    ] {
        begins_meanwhile(method, false).await;
    }
    begins_meanwhile("agents.discard", true).await;
}

#[tokio::test]
async fn closing_before_launch_withdraws_only_a_known_unsent_instruction() {
    let mut chat = Chat::new();
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_FAULT".into(), "before.launch".into()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let request = chat.request("wait");
    let id = start(&client, request.clone()).await;
    let params = json!({"id":id,"stopRunning":false});
    assert_eq!(get(&client, &id).await["chat"]["generation"], 0);
    let instruction = "SELECT state||':'||body FROM agents_instructions";
    for (state, marker) in [("unknown", "null"), ("accepted", "null"), ("queued", "42")] {
        chat.execute(&format!(
            "UPDATE agents_instructions SET state='{state}', body=json_set(body,'$.sentMs',{marker})"
        )).await;
        let before = chat.query(instruction).await;
        assert_eq!(before.len(), 1);
        assert!(before[0].starts_with(state) && before[0].contains("wait"));
        assert_eq!(
            refused(&client, "agents.close", params.clone()).await.0,
            "agents.bad_state"
        );
        assert_eq!(chat.query(instruction).await, before);
        assert_eq!(get(&client, &id).await["state"], "preparing");
    }
    chat.execute("UPDATE agents_instructions SET body=json_set(body,'$.sentMs',null)")
        .await;
    let closed = call(&client, "agents.close", params).await;
    assert_eq!(closed["chat"]["process"], "off");
    assert_eq!(closed["state"], "closed");
    std::fs::write(chat.daemon.home.path().join("launch"), "").expect("release");
    until("the late launch was refused", || {
        chat.log().contains("conversation closed before launch")
    })
    .await;
    assert_eq!(start(&client, request).await, id);
    assert_eq!(
        chat.query("SELECT state FROM agents_instructions").await,
        ["withdrawn"]
    );
    assert_eq!(chat.query("SELECT id FROM agents_tasks").await, [id]);
    assert!(chat.told().is_empty() && nothing_runs(&chat));
}

#[tokio::test]
async fn closing_before_launch_keeps_the_new_worktree_and_branch() {
    let chat = Chat::faulted("before.launch");
    let client = chat.daemon.client().await;
    let config = "[agent]\ncopy=['local.txt']\n";
    let project = project(&chat, &client, &[(".devbox/devbox.toml", config)]).await;
    let repo = chat.daemon.home.path().join("projects/app");
    std::fs::write(repo.join("local.txt"), "keep").expect("source");
    let request = in_worktree(&project);
    let id = start(&client, request.clone()).await;
    let task = get(&client, &id).await;
    let path = Path::new(task["worktreePath"].as_str().expect("worktree"));
    let copied = path.join("local.txt");
    until("worktree preparation", || copied.exists()).await;
    let trees = || {
        let out = chat
            .daemon
            .environment("git")
            .current_dir(&repo)
            .args(["worktree", "list", "--porcelain", "-z"])
            .stdout(std::process::Stdio::piped())
            .output()
            .expect("worktree list");
        assert!(out.status.success());
        String::from_utf8(out.stdout).expect("worktrees")
    };
    let before = trees();
    assert!(before.contains(task["worktreePath"].as_str().expect("path")));
    assert!(before.contains(task["branch"].as_str().expect("branch")));
    let discard = ending(&client, "agents.discard", &id, false).await;
    assert_eq!(
        refused(&client, "agents.discard", discard).await.0,
        "agents.bad_state"
    );
    let closed = ends(&client, "agents.close", &id, false).await;
    assert_eq!(closed["closedHow"], "ended");
    assert_eq!(closed["branch"], task["branch"]);
    assert_eq!(closed["worktreePath"], task["worktreePath"]);
    assert!(closed["closedHeadOid"].is_null());
    std::fs::write(chat.daemon.home.path().join("launch"), "").expect("release");
    until("the late launch was refused", || {
        chat.log().contains("conversation closed before launch")
    })
    .await;
    assert_eq!(start(&client, request).await, id);
    let after = get(&client, &id).await;
    assert_eq!(after["state"], "closed");
    assert_eq!(after["chat"]["generation"], 0);
    assert_eq!(after["chat"]["process"], "off");
    assert_eq!(chat.query("SELECT id FROM agents_tasks").await, [id]);
    assert_eq!(
        chat.query("SELECT state FROM agents_instructions").await,
        ["withdrawn"]
    );
    assert!(
        chat.received()
            .iter()
            .all(|line| line.get("argv").is_none())
    );
    assert!(chat.told().is_empty() && nothing_runs(&chat));
    assert_eq!(trees(), before);
    assert_eq!(std::fs::read_to_string(copied).expect("copy"), "keep");
}
