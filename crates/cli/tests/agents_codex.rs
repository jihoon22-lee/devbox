mod support;
use serde_json::{Value, json};
use std::time::Duration;
use support::TestDaemon;

async fn notify(
    client: &devbox_cli::client::Client,
    id: &str,
    cwd: &str,
    thread: &str,
    turn: &str,
) {
    client.raw_call("agents.event", json!({"agentId":id,"source":"codex","payload":json!({"type":"agent-turn-complete","thread-id":thread,"turn-id":turn,"cwd":cwd,"last-assistant-message":"done"}).to_string()}), None).await.expect("completion candidate");
}
/// Millisecond UTC timestamp from the same system clock the daemon reads. Shelling out to
/// `date +%3N` is not portable: uutils `date` ignores the width and drops leading zeros, so
/// `.065…` became `.65…` and turn two could sort before turn one.
fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn record(time: &str, kind: &str, payload: Value) -> String {
    json!({"timestamp":time,"type":kind,"payload":payload}).to_string() + "\n"
}
#[tokio::test]
async fn exact_primary_thread_and_current_turn_gate_completion_over_rpc() {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux conf");
    let tool = d.home.path().join("hold.sh");
    std::fs::write(&tool, "while read -r line; do :; done\n").expect("owned fake");
    let command = format!(
        "bash {}",
        devbox_core::sh_quote(tool.to_str().expect("path"))
    );
    d.write_config(&format!(
        "[[agents.profiles]]\nid='fake-codex'\nlabel='Fake'\ncommand={}\nhooks='codex'\n",
        serde_json::to_string(&command).expect("quote")
    ));
    let repo = d.git_repo("projects/codex");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, "fake-codex", true).await;
    let running = d
        .wait_for(&client, &id, "running", Duration::from_secs(5))
        .await;
    let cwd = running["workdir"].as_str().expect("workdir");
    let missing = client.raw_call("agents.event", json!({"agentId":id,"source":"codex","payload":json!({"type":"agent-turn-complete","thread-id":"primary","turn-id":"one","cwd":cwd}).to_string()}), None).await.expect_err("missing metadata rejected");
    assert!(format!("{missing:?}").contains("agents.session_metadata"));
    d.wait_for(&client, &id, "running", Duration::from_secs(2))
        .await;
    let time = timestamp();
    let dir = d
        .home
        .path()
        .join(".codex/sessions")
        .join(time[..10].replace('-', "/"));
    std::fs::create_dir_all(&dir).expect("owned rollout dir");
    let file = dir.join("rollout-owned-primary.jsonl");
    let mut body = record(
        &time,
        "session_meta",
        json!({"id":"primary","timestamp":time,"cwd":cwd,"source":"cli","thread_source":"user"}),
    );
    body += &record(
        &time,
        "event_msg",
        json!({"type":"task_started","turn_id":"one","started_at":time}),
    );
    body += &record(&time, "turn_context", json!({"turn_id":"one","cwd":cwd}));
    body += &record(
        &time,
        "event_msg",
        json!({"type":"token_count","info":{"total_token_usage":{"input_tokens":9,"output_tokens":3,"cached_input_tokens":4,"cache_write_input_tokens":2,"reasoning_output_tokens":1}}}),
    );
    let title = record(
        &time,
        "session_meta",
        json!({"id":"title","timestamp":time,"cwd":cwd,"source":"cli","thread_source":"title"}),
    ) + &record(
        &time,
        "event_msg",
        json!({"type":"token_count","info":{"total_token_usage":{"input_tokens":999}}}),
    );
    std::fs::write(dir.join("rollout-newer-title.jsonl"), title).expect("owned auxiliary rollout");
    std::fs::write(&file, &body).expect("owned rollout");
    notify(&client, &id, cwd, "automatic-title", "one").await;
    let running = d
        .wait_for(&client, &id, "running", Duration::from_secs(2))
        .await;
    assert_eq!(running["sessionId"], "primary");
    notify(&client, &id, cwd, "primary", "one").await;
    d.wait_for(&client, &id, "idle", Duration::from_secs(2))
        .await;
    let usage: devbox_agents::AgentUsage = serde_json::from_str(
        &client
            .raw_call("agents.usage", json!({"id":id}), None)
            .await
            .expect("bound usage"),
    )
    .expect("owned fixture");
    let tokens = usage.tokens.expect("owned fixture");
    assert_eq!(
        (
            tokens.input,
            tokens.output,
            tokens.cache_read,
            tokens.cache_write
        ),
        (9, 3, 4, 2)
    );
    assert!(!usage.truncated);
    let time = timestamp();
    body += &record(
        &time,
        "event_msg",
        json!({"type":"task_started","turn_id":"two","started_at":time}),
    );
    body += &record(&time, "turn_context", json!({"turn_id":"two","cwd":cwd}));
    std::fs::write(&file, &body).expect("new turn");
    // The background fallback runs at most once per two seconds; allow its
    // 250 ms lifecycle tick and daemon scheduling to cross that boundary.
    d.wait_for(&client, &id, "running", Duration::from_secs(5))
        .await;
    client.raw_call("agents.event",json!({"agentId":id,"launchId":d.agent_launch(&id).await,"source":"claude","payload":"{\"hook_event_name\":\"PermissionRequest\",\"tool_name\":\"Bash\"}"}),None).await.expect("new turn waiting");
    notify(&client, &id, cwd, "primary", "one").await;
    d.wait_for(&client, &id, "waiting", Duration::from_secs(2))
        .await;
    notify(&client, &id, cwd, "primary", "two").await;
    d.wait_for(&client, &id, "idle", Duration::from_secs(2))
        .await;
}

#[tokio::test]
async fn a_codex_that_refuses_the_report_option_never_looks_done() {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux conf");
    // Stands in for a later Codex that ends at `-c`, which carries the completion report.
    let tool = d.home.path().join("refuses.sh");
    std::fs::write(
        &tool,
        "for word; do [ \"$word\" = -c ] && exit 2; done\nwhile read -r line; do :; done\n",
    )
    .expect("owned fake");
    let command = format!(
        "bash {}",
        devbox_core::sh_quote(tool.to_str().expect("path"))
    );
    d.write_config(&format!(
        "[[agents.profiles]]\nid='fake-codex'\nlabel='Fake'\ncommand={}\nhooks='codex'\n",
        serde_json::to_string(&command).expect("quote")
    ));
    let repo = d.git_repo("projects/codex");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, "fake-codex", true).await;
    let task = d
        .wait_for(&client, &id, "failed", Duration::from_secs(20))
        .await;
    assert_eq!(task["reason"], "exit:2", "{task}");
    assert_eq!(task["toolExited"], true, "{task}");
    assert_ne!(task["attention"]["kind"], "idle", "{task}");
}
