//! Conversations with Claude Code, with a real daemon, real hosts and `fake-claude.py`.

#[path = "chat_claude/profiles.rs"]
mod profiles;
mod support;

use devbox_cli::client::Client;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use support::chat::*;
use support::claude::*;
use support::hosts::gone;
use support::shown::*;
use support::trust::*;

/// The answers the tool got to what it asked.
fn answers(claude: &Claude) -> usize {
    claude.got("control_response").len()
}

/// Kills the hosts and waits for their tools, which go with them.
async fn kill_hosts(claude: &Claude) {
    let tools = claude.tools();
    for host in claude.chat.hosts() {
        kill(Pid::from_raw(host), Signal::SIGKILL).expect("kill the host");
    }
    for tool in tools {
        gone(tool).await;
    }
}

/// A turn that is open for a minute, and the conversation it is in.
async fn in_a_long_turn(claude: &Claude, client: &Client) -> (String, String) {
    let id = start(client, claude.request("slow: 60")).await;
    turn_open(&claude.chat).await;
    let record = claude.chat.record().await;
    let conversation = record["conversation"]["id"].as_str().expect("id");
    (id, conversation.to_owned())
}

/// [재연결]
async fn reopen(client: &Client, id: &str, generation: u32) {
    call(client, "agents.reopen", reopening(id, generation)).await;
}

/// Why `generation` did not open.
async fn not_opened(claude: &Claude, client: &Client, id: &str, generation: u32) -> Value {
    task_when(client, id, |task| {
        task["chat"]["generation"] == generation && task["state"] == "failed"
    })
    .await;
    let failure = claude.chat.record().await["failure"].clone();
    assert_eq!(failure["type"], "open", "{failure}");
    failure["why"].clone()
}

#[tokio::test]
async fn an_approval_is_answered_from_another_window() {
    let claude = Claude::launched(json!({}));
    let marker = || std::fs::read_to_string(claude.chat.folder.join("marker")).ok();
    let first = claude.chat.daemon.client().await;
    let id = start(&first, claude.request("run: echo x >> marker")).await;
    let shown = card(&first, &id).await;
    drop(first);

    let client = claude.chat.daemon.client().await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow.clone()).await;
    state(&client, &id, "idle").await;
    assert_eq!((marker().as_deref(), answers(&claude)), (Some("x\n"), 1));
    let (code, _) = refused(&client, "agents.respond", allow).await;
    assert_eq!(code, "agents.request_closed");

    let again = submission(&id, "again", text("run: echo y >> marker"), "send");
    call(&client, "agents.submit", again).await;
    let shown = card(&client, &id).await;
    let turn = json!({"id":id,"generation":1,"what":{"type":"turn","turn":shown["turn"]}});
    call(&client, "agents.interrupt", turn).await;
    state(&client, &id, "idle").await;
    let late = response(&id, &shown, "allowOnce");
    let (code, _) = refused(&client, "agents.respond", late).await;
    assert_eq!(code, "agents.request_closed");
    assert_eq!((marker().as_deref(), answers(&claude)), (Some("x\n"), 1));
}

#[tokio::test]
async fn a_claude_conversation_survives_a_daemon_restart() {
    let mut claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    // A folder without Git, and no project was ever added. The answer goes on until there is `go`.
    let asked = "slow: 120 go";
    let id = start(&client, claude.request(asked)).await;
    turn_open(&claude.chat).await;
    let (hosts, tools) = (claude.chat.hosts(), claude.tools());
    assert_eq!((hosts.len(), tools.len()), (1, 1));
    drop(client);
    claude.chat.terminate(PATIENCE).await;
    assert!(!claude.history().contains("chunk"), "the turn was over");
    claude.chat.relaunch();
    let client = claude.chat.daemon.client().await;
    std::fs::write(claude.chat.folder.join("go"), "").expect("go");
    let task = state(&client, &id, "idle").await;
    assert_eq!((claude.chat.hosts(), claude.tools()), (hosts, tools));
    assert_eq!((claude.starts().len(), claude.told().len()), (1, 1));
    assert_eq!(task["attention"]["seq"], 1, "{task}");
    let said = said(&client, &id).await;
    let chunks = said.iter().map(|(_, text)| text.matches("chunk").count());
    let answer: String = (0..chunks.sum()).map(|at| format!("chunk{at} ")).collect();
    assert_eq!(said, exchange(asked, &answer));
    assert!(
        claude.history().contains(&format!("\"{answer}\"")),
        "all of it"
    );
}

#[tokio::test]
async fn a_killed_claude_opens_the_same_conversation() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let (id, conversation) = in_a_long_turn(&claude, &client).await;
    kill_hosts(&claude).await;
    state(&client, &id, "failed").await;
    reopen(&client, &id, 1).await;
    on_again(&client, &id, 2).await;
    let first = format!("--session-id={conversation}");
    assert_eq!(claude.arguments("--session-id"), [vec![first], vec![]]);
    let second = format!("--resume={conversation}");
    assert_eq!(claude.arguments("--resume"), [vec![], vec![second]]);
    assert_eq!(claude.told(), ["slow: 60"]);
    // The reopened conversation sends nothing again: one more instruction, one more line.
    let mut next = submission(&id, "next", text("next"), "send");
    next["generation"] = json!(2);
    call(&client, "agents.submit", next).await;
    state(&client, &id, "idle").await;
    assert_eq!(claude.told(), ["slow: 60", "next"]);
}

#[tokio::test]
async fn an_instruction_found_in_the_history_needs_no_question() {
    let mut claude = Claude::new();
    let stop = ("DEVBOX_TEST_FAULT".into(), "send.written".into());
    claude.chat.daemon.extra_env.push(stop);
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("hi")).await;
    drop(client);
    claude.chat.dies().await;
    until("the tool keeps the answer", || {
        claude.history().contains("echo: hi")
    })
    .await;
    kill_hosts(&claude).await;
    claude.chat.relaunch();
    let client = claude.chat.daemon.client().await;
    let ends_in = |state: &'static str| move |rows: &[String]| rows[0].ends_with(state);
    claude.chat.rows_when(ends_in(":unknown")).await;
    reopen(&client, &id, 1).await;
    claude.chat.rows_when(ends_in(":accepted")).await;
    on_again(&client, &id, 2).await;
    assert_eq!(claude.told(), ["hi"]);
}

#[tokio::test]
async fn a_conversation_without_a_record_is_not_replaced() {
    let claude = Claude::launched(json!({"dieAfter":"started"}));
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("hi")).await;
    state(&client, &id, "failed").await;
    let conversation = claude.chat.record().await["conversation"]["id"].clone();
    let conversation = conversation.as_str().expect("id");
    reopen(&client, &id, 1).await;
    let why = not_opened(&claude, &client, &id, 2).await;
    assert_eq!(why, json!({"type":"gone"}));
    let first = format!("--session-id={conversation}");
    assert_eq!(claude.arguments("--session-id"), [vec![first], vec![]]);
    let second = format!("--resume={conversation}");
    assert_eq!(claude.arguments("--resume"), [vec![], vec![second]]);
    assert_eq!(claude.told(), ["hi"]);
}

#[tokio::test]
async fn nothing_goes_on_by_itself_after_a_reopening() {
    const GOES_ON: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";
    let mut claude = Claude::new();
    let variable = (GOES_ON.into(), "1".into());
    claude.chat.daemon.extra_env.push(variable);
    let profile = claude.chat.daemon.home.path().join(".profile");
    let shell = std::fs::read_to_string(&profile).expect("profile");
    std::fs::write(&profile, format!("{shell}export {GOES_ON}=1\n")).expect("profile");
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let (id, _) = in_a_long_turn(&claude, &client).await;
    kill_hosts(&claude).await;
    state(&client, &id, "failed").await;
    reopen(&client, &id, 1).await;
    on_again(&client, &id, 2).await;
    let starts = claude.starts();
    assert_eq!(starts.len(), 2);
    for start in starts {
        let names = start["env"].as_array().expect("names");
        assert!(names.contains(&json!("CLAUDE_CONFIG_DIR")), "{names:?}");
        assert!(!names.contains(&json!(GOES_ON)), "{names:?}");
    }
}

#[tokio::test]
async fn a_folder_is_asked_about_before_claude_starts() {
    let user_only: &[&str] = &["--setting-sources=user"];
    for (answer, sources) in [("use", &[] as &[&str]), ("without", user_only)] {
        let claude = Claude::launched(json!({}));
        for file in ["settings.json", "scheduled_tasks.json"] {
            put(&claude.chat.folder, &format!(".claude/{file}"));
        }
        let client = claude.chat.daemon.client().await;
        let request = claude.request("hi");
        let question = asked(&client, "agents.start", request.clone()).await;
        let files = [".claude/scheduled_tasks.json", ".claude/settings.json"];
        assert_eq!(question["files"], json!(files));
        assert_eq!(question["without"], true);
        let note = "저장된 예약은 대화를 열면 지시 없이 스스로 시작합니다. \
             Claude Code는 설정 없이 열면 CLAUDE.md도 읽지 않습니다.";
        assert_eq!(question["note"], note);
        assert_eq!(claude.received(), Vec::<Value>::new());
        let id = start(&client, with(&request, &question, answer)).await;
        state(&client, &id, "idle").await;
        assert_eq!(claude.arguments("--setting-sources"), [sources]);
        assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
    }
}

#[tokio::test]
async fn settings_nobody_can_show_are_never_used() {
    let claude = Claude::launched(json!({"sources":[{"source":"projectSettings"}]}));
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("hi")).await;
    let why = not_opened(&claude, &client, &id, 1).await;
    let file = claude.chat.folder.join(".claude/settings.json");
    assert_eq!(why, json!({"type":"folderFiles","files":[file]}));
    reopen(&client, &id, 1).await;
    let why = not_opened(&claude, &client, &id, 2).await;
    let told = "도구가 작업 폴더의 설정을 읽었는데 Devbox는 그 파일을 찾지 못했습니다. \
                보여 드리지 못한 설정으로는 열지 않습니다.";
    assert_eq!(why, json!({"type":"tool","message":told}));
    assert_eq!(claude.starts().len(), 2);
    assert_eq!(claude.told(), Vec::<String>::new());
}

#[tokio::test]
async fn a_plan_that_was_approved_stays_approved() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let mut request = claude.request("plan");
    request["settings"] = json!({"permission":"plan"});
    let id = start(&client, request).await;
    let shown = card(&client, &id).await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &id, "idle").await;
    kill_hosts(&claude).await;
    off(&client, &id).await;
    reopen(&client, &id, 1).await;
    on_again(&client, &id, 2).await;
    let modes = ["plan", "default"].map(|mode| [format!("--permission-mode={mode}")]);
    assert_eq!(claude.arguments("--permission-mode"), modes);
}

#[tokio::test]
async fn work_left_behind_is_named_before_the_end() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("background: sleep 300")).await;
    let shown = card(&client, &id).await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &id, "idle").await;
    assert_eq!(
        still_runs(&client, "agents.close", &id).await,
        json!({"turn":false,"items":["sleep 300"],"total":1,"known":true})
    );
    let mut left = claude.chat.processes("300");
    assert_eq!(left.len(), 1);
    left.extend(claude.tools());
    ends(&client, "agents.close", &id, true).await;
    for pid in left {
        gone(pid).await;
    }
    let ended = claude.received().pop().expect("the last line");
    assert_eq!(ended["end"], "SIGTERM");
}

#[tokio::test]
async fn conversations_in_one_folder_stay_apart() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let past = start(&client, claude.request("earlier")).await;
    state(&client, &past, "idle").await;
    let before = items(&client, &past).await;

    let command = "run: echo x >> marker";
    let (asking, quick) = tokio::join!(
        start(&client, claude.request(command)),
        start(&client, claude.request("quick"))
    );
    let done = state(&client, &quick, "idle").await;
    assert_eq!(done["attention"]["seq"], 1);
    let shown = card(&client, &asking).await;
    // What the hooks of a terminal task would say of it.
    let hook = json!({"hook_event_name":"Stop","cwd":claude.chat.folder});
    let event = json!({"agentId":asking,"source":"claude","payload":hook.to_string()});
    call(&client, "agents.event", event).await;
    assert_eq!(get(&client, &asking).await["state"], "waiting");

    let allow = response(&asking, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &asking, "idle").await;
    let marker = std::fs::read_to_string(claude.chat.folder.join("marker"));
    assert_eq!(marker.expect("marker"), "x\n");
    let last = said(&client, &asking).await.pop().expect("an answer");
    assert_eq!(last, ("answer".into(), "done".into()));
    assert_eq!(
        said(&client, &quick).await,
        exchange("quick", "echo: quick")
    );
    assert_eq!(items(&client, &past).await, before);
    let mut conversations = claude.arguments("--session-id").concat();
    conversations.sort();
    conversations.dedup();
    assert_eq!(conversations.len(), 3);
}

#[tokio::test]
async fn the_settings_files_of_the_user_are_never_written() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("hi")).await;
    state(&client, &id, "idle").await;
    kill_hosts(&claude).await;
    off(&client, &id).await;
    reopen(&client, &id, 1).await;
    on_again(&client, &id, 2).await;
    ends(&client, "agents.close", &id, false).await;
    for (name, text) in OWN {
        let now = std::fs::read(claude.config.join(name)).expect("settings");
        assert_eq!(now, text.as_bytes(), "{name}");
    }
    assert!(!claude.chat.daemon.home.path().join(".claude").exists());
}

#[tokio::test]
async fn what_the_window_says_is_dropped_does_not_hold() {
    let mut claude = Claude::new();
    let command = "claude --permission-mode auto";
    let named = format!(
        "[[agents.profiles]]\nid='named'\nlabel='named'\ncommand='{command}'\nhooks='claude'\n"
    );
    claude.chat.daemon.write_config(&named);
    // The user's own settings choose it too.
    let own = json!({"source":"userSettings","settings":{"permissions":{"defaultMode":"auto"}}});
    claude.set_up(json!({"sources":[own]}));
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let ready = call(&client, "agents.capabilities", json!({"profile":"named"})).await;
    let said = json!([{"name":"--permission-mode auto","rights":true}]);
    assert_eq!(ready["ignored"], said);

    let mut request = claude.request("hi");
    request["profile"] = json!("named");
    let id = start(&client, request).await;
    state(&client, &id, "idle").await;
    let mut modes = claude.got("control_request");
    modes.retain(|line| line["line"]["request"]["subtype"] == "set_permission_mode");
    assert_eq!(modes.len(), 1, "{modes:?}");
    assert_eq!(modes[0]["line"]["request"]["mode"], "default");
    let record = claude.chat.record().await;
    assert_eq!(record["reported"]["permission"]["value"], "default");
}

#[tokio::test]
async fn a_command_whose_end_is_not_the_tools_starts_nothing() {
    let mut claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let id = start(&client, claude.request("hi")).await;
    state(&client, &id, "idle").await;
    let hosts = claude.chat.hosts();
    assert_eq!(hosts.len(), 1);
    let history = claude.history();
    drop(client);
    claude.chat.terminate(PATIENCE).await;
    let chained = |id: &str, hooks: &str| {
        let command = match hooks {
            "claude" => "cd sub && claude --verbose",
            _ => "codex --verbose && true",
        };
        format!(
            "[[agents.profiles]]\nid='{id}'\nlabel='{id}'\ncommand='{command}'\nhooks='{hooks}'\n"
        )
    };
    std::fs::create_dir(claude.chat.folder.join("sub")).expect("other folder");
    let profiles = chained("claude", "claude") + &chained("other", "codex");
    claude.chat.daemon.write_config(&profiles);
    claude.chat.relaunch();
    let client = claude.chat.daemon.client().await;

    let reason =
        "명령이 도구로 끝나는지, 작업 폴더에서 실행되는지 확인할 수 없습니다. [터미널]에서 여세요.";
    for profile in ["claude", "other"] {
        let answer = call(&client, "agents.capabilities", json!({"profile":profile})).await;
        assert_eq!(answer, json!({"state":"terminal","message":reason}));
    }
    let (code, _) = refused(&client, "agents.start", claude.request("hi")).await;
    assert_eq!(code, "agents.chat_unsupported");
    let tasks = call(&client, "agents.list", json!({})).await;
    assert_eq!(tasks["items"].as_array().expect("tasks").len(), 1);

    on_again(&client, &id, 1).await;
    for has_settings in [false, true] {
        if has_settings {
            put(&claude.chat.folder, ".claude/settings.json");
        }
        let change = json!({"id":id, "generation":1, "askAgain":true});
        let (code, _) = refused(&client, "agents.reopen", change).await;
        assert_eq!(code, "agents.chat_unsupported");
    }
    let change = support::settings::set("permission", json!("bypassPermissions"));
    let params =
        support::settings::configuration(&client, &id, change, json!({"widen":true})).await;
    let (code, _) = refused(&client, "agents.configure", params).await;
    assert_eq!(code, "agents.chat_unsupported");
    assert_eq!(claude.chat.hosts(), hosts);
    let now = get(&client, &id).await;
    assert_eq!(now["chat"]["generation"], 1);
    assert_eq!(now["chat"]["process"], "on");
    assert_eq!(claude.history(), history);
    assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
    assert_eq!(claude.starts().len(), 1);
}

#[tokio::test]
async fn an_unresolved_added_folder_is_approved_only_for_this_opening() {
    let mut claude = Claude::new();
    let command = r#"claude --add-dir="./$MORE""#;
    let profile = format!(
        "[[agents.profiles]]\nid='claude'\nlabel='named'\ncommand='{command}'\nhooks='claude'\n"
    );
    claude.chat.daemon.write_config(&profile);
    claude
        .chat
        .daemon
        .extra_env
        .push(("MORE".into(), "shared".into()));
    put(&claude.chat.folder, "shared/.claude/commands/first.md");
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let id = start_with(&client, &claude.request("hi"), "use").await;
    state(&client, &id, "idle").await;
    kill_hosts(&claude).await;
    off(&client, &id).await;
    let reopen = reopening(&id, 1);
    let question = asked(&client, "agents.reopen", reopen.clone()).await;
    assert!(
        question["note"]
            .as_str()
            .expect("reason")
            .contains("확인할 수 없")
    );
    assert_eq!(claude.starts().len(), 1);
    call(&client, "agents.reopen", with(&reopen, &question, "use")).await;
    on_again(&client, &id, 2).await;
    assert_eq!(claude.starts().len(), 2);
}
