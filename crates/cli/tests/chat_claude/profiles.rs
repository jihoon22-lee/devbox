//! Conversation admission and consent across changes to the working folder or generation.

use super::*;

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
