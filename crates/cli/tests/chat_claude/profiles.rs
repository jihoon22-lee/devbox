//! Conversation admission and consent across changes to the working folder or generation.

use super::*;
use support::settings::{configure, conversation, conversation_when, lift, set, settled};

fn profile(claude: &mut Claude, command: &str) {
    let config = format!(
        "[[agents.profiles]]\nid='claude'\nlabel='Claude'\ncommand='{command}'\nhooks='claude'\n"
    );
    claude.chat.daemon.write_config(&config);
    claude.chat.daemon.launch();
}

#[tokio::test]
async fn a_relative_path_never_launches_the_project_program() {
    let mut claude = Claude::new();
    let bin = claude.chat.folder.join("bin");
    std::fs::create_dir(&bin).expect("local bin");
    let marker = claude.chat.folder.join("local-ran");
    devbox_test_support::write_executable(
        &bin.join("claude"),
        "#!/bin/sh\ntouch local-ran\nexit 1\n",
    );
    let safe = claude.chat.daemon.home.path().join("bin");
    profile(
        &mut claude,
        &format!("env PATH=./bin:{}:/usr/bin:/bin claude", safe.display()),
    );
    let client = claude.chat.daemon.client().await;
    let answer = call(&client, "agents.capabilities", json!({"profile":"claude"})).await;
    let request = claude.request("hi");
    let result = client.raw_call("agents.start", request, None).await;
    if let Ok(body) = &result {
        let task: Value = serde_json::from_str(body).expect("task");
        state(&client, task["id"].as_str().expect("task id"), "failed").await;
    }
    assert!(!marker.exists(), "the project program ran");
    assert!(result.is_err());
    let (code, _) = refused(&client, "agents.start", claude.request("again")).await;
    assert_eq!(code, "agents.chat_unsupported");
    assert_eq!(answer["state"], "terminal");
    assert!(claude.starts().is_empty());
}

/// A profile that used to run a trusted Codex now names a nested launcher.
async fn refuse_nested(command: &str) {
    let mut codex = support::codex::Codex::launched(json!({}));
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request("hi")).await;
    state(&client, &id, "idle").await;
    let hosts = codex.chat.hosts();
    drop(client);
    codex.chat.terminate(PATIENCE).await;

    let bin = codex.chat.folder.join("bin");
    std::fs::create_dir(&bin).expect("local bin");
    let local = "#!/bin/sh\ntouch \"$HOME/local-ran\"\nexit 1\n";
    devbox_test_support::write_executable(&bin.join("codex"), local);
    devbox_test_support::write_executable(&codex.chat.folder.join("codex"), local);
    let safe = "#!/bin/sh\ntouch \"$HOME/safe-ran\"\nexit 1\n";
    codex.chat.fake("codex", safe);
    codex.chat.fake("npx", safe);
    let home = codex.chat.daemon.home.path().to_owned();
    let command = command.replace("@bin@", &home.join("bin").display().to_string());
    codex.chat.daemon.write_config(&format!(
        "[[agents.profiles]]\nid='codex'\nlabel='Codex'\ncommand='{command}'\nhooks='codex'\n"
    ));
    codex.chat.relaunch();
    let client = codex.chat.daemon.client().await;
    on_again(&client, &id, 1).await;

    let answer = call(&client, "agents.capabilities", json!({"profile":"codex"})).await;
    let (new, _) = refused(&client, "agents.start", codex.request("again")).await;
    let change = json!({"id":id,"generation":1,"askAgain":true});
    let (reopen, _) = refused(&client, "agents.reopen", change).await;
    assert_eq!(new, "agents.chat_unsupported");
    assert_eq!(reopen, "agents.chat_unsupported");
    assert_eq!(answer["state"], "terminal");
    assert_eq!(
        answer["message"],
        "대화로 열려면 프로필의 명령에 설치한 도구의 실행 파일을 직접 지정하세요."
    );
    assert!(!home.join("local-ran").exists());
    assert!(!home.join("safe-ran").exists());
    assert_eq!(codex.chat.hosts(), hosts);
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
}

#[tokio::test]
async fn nested_path_is_refused_at_start_and_reopen() {
    refuse_nested("timeout 1h env PATH=./bin:@bin@:/usr/bin:/bin codex").await;
}

#[tokio::test]
async fn nested_relative_program_is_refused_at_start_and_reopen() {
    refuse_nested("timeout 1h ./codex").await;
}

#[tokio::test]
async fn nested_package_is_refused_at_start_and_reopen() {
    refuse_nested("npx @openai/codex").await;
}

const UNRESOLVED: &str = r#"claude --add-dir="./$MORE""#;

#[tokio::test]
async fn a_managed_start_needs_just_one_answer_for_the_unresolved_word() {
    let mut claude = Claude::new();
    profile(&mut claude, UNRESOLVED);
    let client = claude.chat.daemon.client().await;
    let mut request = claude.request("hi");
    request["target"] = json!({"kind":"managed","projectId":null});
    let first = asked(&client, "agents.start", request.clone()).await;
    let id = start(&client, with(&request, &first, "use")).await;
    let task = task_when(&client, &id, |task| {
        matches!(task["state"].as_str(), Some("idle" | "failed"))
    })
    .await;
    assert_eq!(
        task["state"],
        "idle",
        "{:?}",
        claude.chat.record().await["failure"]
    );
    kill_hosts(&claude).await;
    off(&client, &id).await;
    let next = asked(&client, "agents.reopen", reopening(&id, 1)).await;
    assert_eq!(first["files"], next["files"]);
    assert_eq!(first["digest"], next["digest"]);
    assert_eq!(claude.starts().len(), 1);
}

#[tokio::test]
async fn continuing_a_waiting_permission_uses_its_one_time_answer() {
    let mut claude = Claude::new();
    profile(&mut claude, UNRESOLVED);
    let client = claude.chat.daemon.client().await;
    let mut request = claude.request("slow: 180 go");
    request["settings"] = json!({"permission":"plan"});
    let id = start_with(&client, &request, "use").await;
    turn_open(&claude.chat).await;
    submit(&client, &id, "A", "queue").await;
    configure(
        &client,
        &id,
        set("permission", Value::Null),
        json!({"widen":true}),
    )
    .await;
    lift(&claude.chat.folder.join("go"));
    conversation_when(&client, &id, |read| read["queue"]["paused"] == "trust").await;
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let first = asked(&client, "agents.queue", resume.clone()).await;
    put(&claude.chat.folder, ".claude/settings.json");
    let question = asked(&client, "agents.queue", with(&resume, &first, "use")).await;
    assert_ne!(question["digest"], first["digest"]);
    assert_eq!(claude.starts().len(), 1);
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    let read = conversation_when(&client, &id, |read| {
        read["generation"] == 2 || read["queue"]["paused"] == "trust"
    })
    .await;
    assert_eq!(read["generation"], 2, "{:?}", read["pending"]);
    claude
        .chat
        .rows_when(|rows| rows.contains(&"A:accepted".to_owned()))
        .await;
    let read = conversation(&client, &id).await;
    assert!(settled(&read), "{read}");
    assert_eq!(claude.told(), ["slow: 180 go", "A"]);
    assert_eq!(claude.starts().len(), 2);
    state(&client, &id, "idle").await;
    let again = json!({"id":id,"generation":2,"askAgain":true});
    asked(&client, "agents.reopen", again).await;
    assert_eq!(claude.starts().len(), 2);
}
