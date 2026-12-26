mod support;
use serde_json::{Value, json};
use std::time::Duration;
use support::{ChildGuard, TestDaemon, exits};

/// Plays opencode: keeps what the start script handed it and reads instructions line by line.
const FAKE_OPENCODE: &str = r#"#!/usr/bin/env bash
if [ "$1" = --help ]; then
  if [ -f "$HOME/has-standalone" ]; then echo "  --standalone  Run without the shared server"; fi
  exit 0
fi
printf '%s' "$OPENCODE_CONFIG_CONTENT" > "$HOME/opencode-config"
for arg do printf '%s\n' "$arg"; done > "$HOME/opencode-args.part"
mv "$HOME/opencode-args.part" "$HOME/opencode-args"
if [ -f "$HOME/end-before-session" ]; then exit 0; fi
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;

fn fixture() -> TestDaemon {
    let d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux config");
    // The help probe is only for a direct executable, never a shell wrapper.
    let tool = d.home.path().join("opencode");
    devbox_test_support::write_executable(&tool, FAKE_OPENCODE);
    let command = devbox_core::sh_quote(tool.to_str().expect("path"));
    d.write_config(&format!(
        "[[agents.profiles]]\nid='oc'\nlabel='opencode fixture'\ncommand={}\nhooks='opencode'\n",
        serde_json::to_string(&command).expect("TOML quoted string")
    ));
    d
}

/// The configured plugin is a folder of the private hooks folder, holding devbox's plugin.
fn assert_plugin_folder(d: &TestDaemon, config: &Value) {
    let url = config["plugin"][0].as_str().expect("plugin URL");
    let plugin = std::path::PathBuf::from(url.strip_prefix("file://").expect("file URL"));
    assert_eq!(
        plugin.parent(),
        Some(&*d.paths.data_dir.join("agent-hooks"))
    );
    let name = plugin.file_name().and_then(|n| n.to_str()).expect("name");
    assert!(name.starts_with("opencode-plugin-"), "{name}");
    assert_eq!(
        std::fs::read_to_string(plugin.join("index.ts")).expect("plugin file"),
        include_str!("../../agents/assets/opencode-plugin.ts")
    );
}

/// What the devbox opencode plugin runs for one report.
fn report(d: &TestDaemon, id: &str, payload: &str) {
    let mut command = d.environment(env!("CARGO_BIN_EXE_devbox"));
    command
        .args(["agent", "event", "--from", "opencode", payload])
        .env("DEVBOX_AGENT_ID", id);
    assert!(exits(ChildGuard(command.spawn().expect("spawn plugin report"))).success());
}

#[tokio::test]
async fn an_opencode_permission_wait_refuses_sends_until_the_plugin_resolves_it() {
    let mut d = fixture();
    let repo = d.git_repo("projects/app");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, "oc", false).await;
    let running = d
        .wait_for_terminal(&client, &id, "running", Duration::from_secs(10))
        .await;
    let home = d.home.path().to_owned();
    support::bounded(async {
        while !home.join("opencode-args").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // The session loads devbox's plugin from the private hooks folder, and gets the prompt.
    let config: Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("opencode-config")).expect("plugin config"),
    )
    .expect("config JSON");
    assert_plugin_folder(&d, &config);
    assert_eq!(
        std::fs::read_to_string(home.join("opencode-args")).expect("tool arguments"),
        "--prompt=fix it\n"
    );
    let pane = format!("={}:", running["terminalId"].as_str().expect("terminal"));
    let screen = |d: &TestDaemon| d.tmux(&["capture-pane", "-p", "-J", "-S", "-", "-t", &pane]);
    report(
        &d,
        &id,
        r#"{"v":1,"event":"working","sessionId":"ses_root"}"#,
    );
    report(&d, &id, r#"{"v":1,"event":"needsInput","message":"bash"}"#);
    let waiting = d
        .wait_for(&client, &id, "waiting", Duration::from_secs(2))
        .await;
    assert_eq!(waiting["sessionId"], "ses_root");
    assert_eq!(waiting["attention"]["message"], "opencode 승인 요청: bash");
    let text = "owned-s7-7-instruction";
    let refused = client
        .raw_call("agents.send", json!({"id":id,"text":text}), None)
        .await
        .expect_err("send while opencode asks for a permission");
    assert!(
        matches!(&refused, devbox_cli::client::ClientError::Rpc { code, .. } if code == "agents.awaiting_input"),
        "{refused:?}"
    );
    let after = d
        .wait_for(&client, &id, "waiting", Duration::from_secs(2))
        .await;
    for field in ["attention", "followUps", "activitySeq"] {
        assert_eq!(after[field], waiting[field], "{field}");
    }
    assert!(!screen(&d).contains(text));
    assert!(
        !d.tmux(&["list-buffers", "-F", "#{buffer_name} #{buffer_sample}"])
            .contains(text)
    );
    report(&d, &id, r#"{"v":1,"event":"inputResolved"}"#);
    d.wait_for(&client, &id, "running", Duration::from_secs(2))
        .await;
    let sent: Value = serde_json::from_str(
        &client
            .raw_call("agents.send", json!({"id":id,"text":text}), None)
            .await
            .expect("the same send after the reply"),
    )
    .expect("task");
    assert_eq!(sent["followUps"].as_array().expect("history").len(), 1);
    // The tool reads its input in order: one line proves the refused send never arrived.
    let received = home.join("received");
    support::bounded(async {
        while !std::fs::read_to_string(&received).is_ok_and(|lines| lines.ends_with('\n'))
            || !screen(&d).contains(text)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(&received).expect("received input"),
        format!("{text}\n")
    );
    assert_eq!(screen(&d).matches(text).count(), 1);
}

/// The plugin may never have reported a session, even if the initial instruction ran.
#[tokio::test]
async fn opencode_resume_without_a_session_never_replays_the_initial_prompt() {
    let mut d = fixture();
    let home = d.home.path().to_owned();
    let marker = home.join("end-before-session");
    std::fs::write(&marker, "").expect("stop the fixture before the plugin report");
    let repo = d.git_repo("projects/app");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, "oc", false).await;
    let ended = d
        .wait_for(&client, &id, "review", Duration::from_secs(10))
        .await;
    assert!(ended["sessionId"].is_null());
    let args = home.join("opencode-args");
    assert_eq!(
        std::fs::read_to_string(&args).expect("first launch"),
        "--prompt=fix it\n"
    );
    std::fs::remove_file(&args).expect("clear first launch receipt");
    std::fs::remove_file(marker).expect("allow resumed fixture to stay open");
    let resumed: Value = serde_json::from_str(
        &client
            .raw_call("agents.resume", json!({"id":id}), None)
            .await
            .expect("resume"),
    )
    .expect("resumed task");
    assert_eq!(resumed["prompt"], "fix it");
    support::bounded(async {
        while !args.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(std::fs::read_to_string(args).expect("resume arguments"), "");
    client
        .raw_call(
            "agents.send",
            json!({"id":id,"text":"user follow-up"}),
            None,
        )
        .await
        .expect("manual follow-up");
    support::bounded(async {
        while std::fs::read_to_string(home.join("received"))
            .as_deref()
            .ok()
            != Some("user follow-up\n")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// opencode 2 names `--standalone` in its help: its start and its resume get it, so the task
/// has a server of its own, which loads the plugin.
#[tokio::test]
async fn an_opencode_with_a_standalone_option_starts_and_resumes_with_it() {
    let mut d = fixture();
    let home = d.home.path().to_owned();
    std::fs::write(home.join("has-standalone"), "").expect("an opencode 2 fixture");
    let marker = home.join("end-before-session");
    std::fs::write(&marker, "").expect("stop the fixture before the plugin report");
    let repo = d.git_repo("projects/app");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, "oc", false).await;
    d.wait_for(&client, &id, "review", Duration::from_secs(10))
        .await;
    let args = home.join("opencode-args");
    assert_eq!(
        std::fs::read_to_string(&args).expect("first launch"),
        "--standalone\n--prompt=fix it\n"
    );
    let config = std::fs::read_to_string(home.join("opencode-config")).expect("plugin config");
    assert_plugin_folder(&d, &serde_json::from_str(&config).expect("config JSON"));
    std::fs::remove_file(&args).expect("clear first launch receipt");
    std::fs::remove_file(marker).expect("allow resumed fixture to stay open");
    client
        .raw_call("agents.resume", json!({"id":id}), None)
        .await
        .expect("resume");
    support::bounded(async {
        while !args.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(args).expect("resume arguments"),
        "--standalone\n"
    );
}

#[test]
fn opencode_config_merges_the_environment_or_exits_silently() {
    let run = |value: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_devbox"))
            .args(["agent", "opencode-config", "--plugin", "file:///plugin"])
            .env("OPENCODE_CONFIG_CONTENT", value)
            .output()
            .expect("devbox")
    };
    let good = run(r#"{"model":"test","plugin":["first"]}"#);
    assert!(good.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&good.stdout).expect("json"),
        json!({"model":"test","plugin":["first","file:///plugin"]})
    );
    let bad = run("private-invalid");
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stdout.is_empty() && bad.stderr.is_empty());
}

#[test]
fn opencode_fixture_clears_inherited_inline_settings() {
    let fixture = fixture();
    let launch = fixture.environment(env!("CARGO_BIN_EXE_devbox"));
    assert!(
        launch
            .get_envs()
            .any(|(key, value)| key == "OPENCODE_CONFIG_CONTENT" && value.is_none())
    );
}
