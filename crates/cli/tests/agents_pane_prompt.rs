//! A send must not answer a Codex or pi prompt the output watcher has not reported yet. The
//! watcher needs 2 to about 6 s of unchanged output, and Enter on a trust prompt saves trust for
//! good. Nor may a send carry a control character, which the pane would take as a key.
mod support;
use devbox_cli::client::{Client, ClientError};
use serde_json::{Value, json};
use std::{os::unix::fs::PermissionsExt, time::Duration};
use support::TestDaemon;

const TRUST: &str = include_str!("../../agents/tests/fixtures/codex-0.164.0/trust.txt");
const HOOKS: &str = include_str!("../../agents/tests/fixtures/codex-0.164.0/hooks-review.txt");
const WORKING: &str = include_str!("../../agents/tests/fixtures/codex-0.164.0/working.txt");
const NETWORK: &str =
    include_str!("../../agents/tests/fixtures/codex-0.166.0/approval-network.txt");
const RESUME_GOAL: &str =
    include_str!("../../agents/tests/fixtures/codex-0.166.0/dialog-resume-goal-200x50.txt");
const PI_TRUST: &str = include_str!("../../agents/tests/fixtures/pi-1.3.0/trust.txt");
const OPENCODE_SHELL: &str =
    include_str!("../../agents/tests/fixtures/opencode-1.19.3/shell-mode.txt");
const CLAUDE_TRUST: &str = include_str!("../../agents/tests/fixtures/claude-2.1.308/trust.txt");
const CLAUDE_WORKING: &str = include_str!("../../agents/tests/fixtures/claude-2.1.308/working.txt");
const TEXT: &str = "owned-pane-check-instruction";

/// Leave a start marker, paint the screen once, then record every line that is sent.
const FAKE_CODEX: &str = r#"#!/usr/bin/env bash
touch "$HOME/fake-codex-started"
cat "$HOME/screen.txt"
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;

/// The same for pi, which first says it is ready, as devbox's extension does once pi has started
/// its session. A send is then held back only by what the pane shows.
const FAKE_PI: &str = r#"#!/usr/bin/env bash
touch "$HOME/fake-pi-started"
"$DEVBOX_BIN" agent event --from pi '{"v":1,"event":"ready"}'
cat "$HOME/screen.txt"
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;

const FAKE_OPENCODE: &str = r#"#!/usr/bin/env bash
if [ "$1" = --help ]; then exit 0; fi
touch "$HOME/fake-opencode-started"
cat "$HOME/screen.txt"
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;

/// Claude, which first shows its folder-trust dialog. Once `$HOME/decided` exists the user has
/// answered it: the screen is cleared and `$HOME/after.txt` painted, and input is recorded.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env bash
touch "$HOME/fake-claude-started"
cat "$HOME/screen.txt"
while [ ! -e "$HOME/decided" ]; do sleep 0.05; done
printf '\033[2J\033[H'
cat "$HOME/after.txt"
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;

/// The pane text of a fixture: what follows its `#` header and the `---` line.
fn screen(fixture: &str) -> &str {
    fixture
        .split_once("\n---\n")
        .expect("fixture header ends with a --- line")
        .1
}

/// A running task whose tool paints `shown` and records what it is sent; returns once `last_row`
/// is in the pane. By default the profile is the builtin `codex`, run as a fake `codex` first on
/// PATH. `custom` is a config entry `(id, extra profile lines)` that runs the same fake by path;
/// the lines give its `hooks`. `tmux` is wrapped to count pastes and, when `fail-tmux` exists, to
/// fail `fail`.
async fn showing(
    shown: &str,
    last_row: &str,
    fail: &str,
    custom: Option<(&str, &str)>,
) -> (TestDaemon, Client, String) {
    showing_as("codex", FAKE_CODEX, shown, last_row, fail, custom).await
}

/// `showing` for the builtin profile `tool`, played by `script` as a fake `tool` first on PATH.
async fn showing_as(
    tool: &str,
    script: &str,
    shown: &str,
    last_row: &str,
    fail: &str,
    custom: Option<(&str, &str)>,
) -> (TestDaemon, Client, String) {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux config");
    d.tmux_failure_wrapper(fail);
    let fake = d.home.path().join("bin").join(tool);
    devbox_test_support::write_executable(&fake, script);
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755))
        .expect("fake tool permissions");
    std::fs::write(d.home.path().join("screen.txt"), screen(shown)).expect("owned screen");
    let profile = match custom {
        Some((profile, lines)) => {
            let command = format!(
                "bash {}",
                devbox_core::sh_quote(fake.to_str().expect("fake path"))
            );
            d.write_config(&format!(
                "[[agents.profiles]]\nid='{profile}'\nlabel='Custom'\ncommand={}\n{lines}\n",
                serde_json::to_string(&command).expect("TOML quoted string")
            ));
            profile
        }
        None => tool,
    };
    let repo = d.git_repo("projects/app");
    d.launch();
    let client = d.client().await;
    let project = d.add_project(&client, &repo).await;
    let id = d.create_agent(&client, &project, profile, false).await;
    let running = d
        .wait_for_terminal(&client, &id, "running", Duration::from_secs(10))
        .await;
    let pane = format!("={}:", running["terminalId"].as_str().expect("terminal"));
    support::bounded(async {
        while !d
            .tmux(&["capture-pane", "-p", "-J", "-t", &pane])
            .contains(last_row)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // The fake tool ran, never a real Codex or pi.
    assert!(d.home.path().join(format!("fake-{tool}-started")).exists());
    (d, client, id)
}

async fn send(client: &Client, id: &str) -> Result<String, ClientError> {
    client
        .raw_call("agents.send", json!({"id":id,"text":TEXT}), None)
        .await
}

/// The send is refused, nothing was pasted or recorded, and the task gained no instruction.
async fn assert_nothing_sent(d: &TestDaemon, client: &Client, id: &str) {
    assert_eq!(d.paste_count(), 0);
    assert!(!d.home.path().join("received").exists());
    let task: Value = serde_json::from_str(
        &client
            .raw_call("agents.get", json!({"id":id}), None)
            .await
            .expect("task"),
    )
    .expect("task JSON");
    assert_eq!(task["followUps"], json!([]));
}

async fn prompt_refuses_the_send(shown: &str, last_row: &str, custom: Option<(&str, &str)>) {
    let (d, client, id) = showing(shown, last_row, "load-buffer", custom).await;
    let refused = send(&client, &id).await.expect_err("send onto a prompt");
    assert!(
        matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.awaiting_input"),
        "{refused:?}"
    );
    assert_nothing_sent(&d, &client, &id).await;
}

#[tokio::test]
async fn a_send_cannot_answer_the_codex_trust_prompt_before_the_watcher_reports_it() {
    prompt_refuses_the_send(TRUST, "esc back", None).await;
}

#[tokio::test]
async fn a_send_cannot_answer_the_codex_hooks_review_prompt_before_the_watcher_reports_it() {
    prompt_refuses_the_send(HOOKS, "hooks won't run", None).await;
}

#[tokio::test]
async fn a_send_cannot_answer_a_codex_network_approval_before_the_watcher_reports_it() {
    // Enter would pick "Yes, just this once" and let the command reach the host.
    prompt_refuses_the_send(NETWORK, "esc to cancel", None).await;
}

#[tokio::test]
async fn a_send_cannot_answer_a_codex_dialog_drawn_in_the_middle_of_the_screen() {
    // Codex opens it by itself after `codex resume <id>`: the paste is dropped and Enter would
    // resume the paused goal. The pane's last rows show only the composer and the history.
    prompt_refuses_the_send(RESUME_GOAL, "? for shortcuts", None).await;
}

#[tokio::test]
async fn a_reply_beside_a_centered_codex_picker_cannot_let_a_send_through() {
    let picker = concat!(
        "# fixture\n---\n                   Implement this plan?\n",
        "                 › 1. Yes, implement this plan\n                   2. No\n",
        "                   enter select · esc back\n\n────────────\n› Ask\n────────────\n  model · /test\n"
    );
    for marker in ["             › 1.", "               enter select"] {
        let shown = picker.replace(&format!("    {marker}"), &format!("• OK{marker}"));
        assert_ne!(shown, picker);
        prompt_refuses_the_send(&shown, "model · /test", None).await;
    }
}

#[tokio::test]
async fn a_send_cannot_answer_the_pi_trust_question_before_the_watcher_reports_it() {
    // pi said it is ready, so only the pane holds the send back. The selection is still on
    // "Trust", which Enter would save for good.
    let (d, client, id) = showing_as(
        "pi",
        FAKE_PI,
        PI_TRUST,
        "escape/ctrl+c cancel",
        "load-buffer",
        None,
    )
    .await;
    let refused = send(&client, &id)
        .await
        .expect_err("send onto pi's trust question");
    assert!(
        matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.awaiting_input"),
        "{refused:?}"
    );
    assert_nothing_sent(&d, &client, &id).await;
}

async fn partial_prompt_refuses_send(tool: &str, script: &str, shown: &str, last_row: &str) {
    let (d, client, id) = showing_as(tool, script, shown, last_row, "load-buffer", None).await;
    let refused = send(&client, &id).await.expect_err("send during redraw");
    assert!(
        matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.awaiting_input"),
        "{tool}: {refused:?}"
    );
    assert_nothing_sent(&d, &client, &id).await;
}

#[tokio::test]
async fn a_send_cannot_answer_a_partial_pi_trust_picker() {
    let (shown, _) = PI_TRUST
        .split_once("\n   Trust (this session only)")
        .expect("parent folder choice already drawn");
    partial_prompt_refuses_send(
        "pi",
        FAKE_PI,
        shown,
        "Trust parent folder (/tmp/devbox-pi-fixture)",
    )
    .await;
}

#[tokio::test]
async fn a_send_cannot_enter_opencode_before_the_shell_border() {
    let (shown, _) = OPENCODE_SHELL.split_once("\n╹").expect("shell mode");
    partial_prompt_refuses_send("opencode", FAKE_OPENCODE, shown, "┃  Shell").await;
    let first = shown.strip_suffix("hell").expect("first mode letter");
    partial_prompt_refuses_send("opencode", FAKE_OPENCODE, first, "┃  S").await;
}

#[tokio::test]
async fn a_send_cannot_answer_claude_before_the_trust_choice() {
    let (shown, _) = CLAUDE_TRUST.split_once("\n   Yes,").expect("first choice");
    partial_prompt_refuses_send("claude", FAKE_CLAUDE, shown, "❯ No, exit").await;
    let first = shown.strip_suffix(" No, exit").expect("first focus marker");
    partial_prompt_refuses_send("claude", FAKE_CLAUDE, first, "❯").await;
}

#[tokio::test]
async fn a_send_cannot_enter_a_partial_opencode_shell_prompt() {
    let shown = OPENCODE_SHELL
        .trim_end()
        .strip_suffix(" shell mode")
        .expect("pause at esc exit");
    partial_prompt_refuses_send("opencode", FAKE_OPENCODE, shown, "esc exit").await;
}

#[tokio::test]
async fn an_early_partial_pi_trust_choice_refuses_send() {
    let (first, _) = PI_TRUST
        .split_once("\n   Trust parent folder")
        .expect("first choice");
    let shown = first.strip_suffix('t').expect("pause at → Trus");
    partial_prompt_refuses_send("pi", FAKE_PI, shown, "→ Trus").await;
}

#[tokio::test]
async fn an_early_partial_opencode_shell_hint_refuses_send() {
    let shown = OPENCODE_SHELL
        .trim_end()
        .strip_suffix("t shell mode")
        .expect("pause at esc exi");
    partial_prompt_refuses_send("opencode", FAKE_OPENCODE, shown, "esc exi").await;
}

#[tokio::test]
async fn a_working_screen_does_not_hold_a_send_back() {
    let (d, client, id) = showing(WORKING, "context left", "load-buffer", None).await;
    let sent: Value = serde_json::from_str(&send(&client, &id).await.expect("send while working"))
        .expect("task JSON");
    assert_eq!(sent["followUps"].as_array().expect("history").len(), 1);
    assert_eq!(d.paste_count(), 1);
    let received = d.home.path().join("received");
    support::bounded(async {
        while std::fs::read_to_string(&received).unwrap_or_default() != format!("{TEXT}\n") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_pane_that_cannot_be_read_refuses_the_send_instead_of_skipping_the_check() {
    // This screen would be delivered; a failing read must not be taken for "no prompt".
    let (d, client, id) = showing(WORKING, "context left", "capture-pane", None).await;
    std::fs::write(d.home.path().join("fail-tmux"), "owned failure").expect("marker");
    let refused = send(&client, &id)
        .await
        .expect_err("send onto an unreadable pane");
    assert!(
        matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.pane_capture_unavailable"),
        "{refused:?}"
    );
    assert_nothing_sent(&d, &client, &id).await;
}

#[tokio::test]
async fn a_send_with_a_control_character_is_refused_before_the_pane_is_read() {
    // In the pane each is a key: ESC [201~ ends the bracketed paste, so what follows is typed;
    // Ctrl-U erases the prompt box; DEL and Ctrl-H erase; 0x9b starts a CSI as ESC [ does.
    let (d, client, id) = showing(WORKING, "context left", "capture-pane", None).await;
    // A send that reached the pane check would fail on this unreadable pane instead.
    let unreadable = d.home.path().join("fail-tmux");
    std::fs::write(&unreadable, "owned failure").expect("marker");
    for control in ["\x1b[201~", "\x15", "\x7f", "\x08", "\u{9b}"] {
        // Nor does the check wait for the task: an unknown one is refused the same way.
        for task in [id.as_str(), "missing"] {
            let text = format!("owned{control}!ls");
            let refused = client
                .raw_call("agents.send", json!({"id":task,"text":text}), None)
                .await
                .expect_err("send with a control character");
            assert!(
                matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.control_characters"),
                "{control:?} to {task}: {refused:?}"
            );
        }
    }
    assert_nothing_sent(&d, &client, &id).await;
    std::fs::remove_file(&unreadable).expect("marker");
    // Tab and line breaks are text, sent as before.
    for (before, text) in ["owned\ttab", "owned\nline", "owned\r\nline"]
        .into_iter()
        .enumerate()
    {
        let body = client
            .raw_call("agents.send", json!({"id":id,"text":text}), None)
            .await
            .expect("send with a tab or line break");
        let sent: Value = serde_json::from_str(&body).expect("task JSON");
        let follow_ups = sent["followUps"].as_array().expect("history");
        assert_eq!(follow_ups.len(), before + 1, "{text:?}");
        assert_eq!(follow_ups[before]["text"], text);
    }
    assert_eq!(d.paste_count(), 3);
}

#[tokio::test]
async fn a_custom_profile_is_checked_with_its_own_patterns() {
    // The send reads the patterns the watcher compiled from the configured profiles.
    let patterns = concat!(
        "hooks='none'\n",
        r"waitingPatterns=['(?m)^\s*2\. Back to Agent Command Center\s*$']"
    );
    prompt_refuses_the_send(TRUST, "esc back", Some(("mine", patterns))).await;
}

#[tokio::test]
async fn a_custom_codex_profile_without_patterns_keeps_the_builtin_check() {
    // A configured `codex` replaces the builtin label, command and hooks. The patterns of the
    // Codex family stay, for the watcher and the send alike.
    prompt_refuses_the_send(TRUST, "esc back", Some(("codex", "hooks='codex'"))).await;
}

#[tokio::test]
async fn another_profile_of_the_codex_family_cannot_answer_a_codex_approval() {
    // Enter would pick "Yes, just this once" under this profile as well.
    let fast = Some(("codex-fast", "hooks='codex'"));
    prompt_refuses_the_send(NETWORK, "esc to cancel", fast).await;
}

async fn task(client: &Client, id: &str) -> Value {
    let body = client
        .raw_call("agents.get", json!({"id":id}), None)
        .await
        .expect("task");
    serde_json::from_str(&body).expect("task JSON")
}

/// One Claude hook of the task's current launch, as `devbox agent event --from claude` sends it.
async fn claude_hook(d: &TestDaemon, client: &Client, id: &str, payload: Value) {
    let launch = d.agent_launch(id).await;
    let params =
        json!({"agentId":id,"launchId":launch,"source":"claude","payload":payload.to_string()});
    client
        .raw_call("agents.event", params, None)
        .await
        .expect("Claude hook");
}

#[tokio::test]
async fn a_send_cannot_answer_the_claude_folder_trust_dialog() {
    // No Claude hook reports this dialog: only the pane shows the wait.
    let (d, client, id) = showing_as(
        "claude",
        FAKE_CLAUDE,
        CLAUDE_TRUST,
        "Esc to cancel",
        "load-buffer",
        None,
    )
    .await;
    let refused = send(&client, &id)
        .await
        .expect_err("send onto Claude's trust dialog");
    assert!(
        matches!(&refused, ClientError::Rpc { code, .. } if code == "agents.awaiting_input"),
        "{refused:?}"
    );
    assert_nothing_sent(&d, &client, &id).await;
}

#[tokio::test]
async fn claude_waits_on_its_trust_dialog_and_follows_its_hooks_once_the_dialog_is_gone() {
    let (d, client, id) = showing_as(
        "claude",
        FAKE_CLAUDE,
        CLAUDE_TRUST,
        "Esc to cancel",
        "load-buffer",
        None,
    )
    .await;
    std::fs::write(d.home.path().join("after.txt"), screen(CLAUDE_WORKING)).expect("owned screen");
    // The watcher reports the dialog as a wait of its own.
    let waiting = d
        .wait_for(&client, &id, "waiting", Duration::from_secs(12))
        .await;
    assert_eq!(waiting["attention"]["kind"], "output");
    send(&client, &id)
        .await
        .expect_err("send while Claude asks");
    assert_eq!(d.paste_count(), 0);
    // The user answers in the terminal: the dialog leaves the screen, and the wait ends.
    std::fs::write(d.home.path().join("decided"), "owned answer").expect("owned answer");
    d.wait_for(&client, &id, "running", Duration::from_secs(12))
        .await;
    send(&client, &id)
        .await
        .expect("send once the dialog is gone");
    assert_eq!(d.paste_count(), 1);
    // The hooks decide again: a permission request waits for input, which the watcher leaves
    // alone over two of its polls of the unchanged screen, and the turn's end makes it idle.
    let request = json!({"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls"}});
    claude_hook(&d, &client, &id, request).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let asked = task(&client, &id).await;
    assert_eq!(asked["state"], "waiting");
    assert_eq!(asked["attention"]["kind"], "input");
    let stop = json!({"hook_event_name":"Stop","last_assistant_message":"done"});
    claude_hook(&d, &client, &id, stop).await;
    let idle = d
        .wait_for(&client, &id, "idle", Duration::from_secs(5))
        .await;
    assert_eq!(idle["attention"]["kind"], "idle");
}

#[tokio::test]
async fn a_dismissed_idle_dialog_in_tmux_history_neither_keeps_the_wait_nor_blocks_a_send() {
    let tool = r#"#!/usr/bin/env bash
touch "$HOME/fake-claude-started"
printf 'ready\n'
while [ ! -e "$HOME/open-dialog" ]; do sleep 0.05; done
printf '\033[2J\033[Hchoose a fixture option\n'
while [ ! -e "$HOME/decided" ]; do sleep 0.05; done
printf '\033[2J\033[Hdialog closed\n'
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;
    let (d, client, id) = showing_as(
        "claude",
        tool,
        "# fixture\n---\nready\n",
        "ready",
        "load-buffer",
        Some((
            "idle-screen",
            "hooks='claude'\nwaitingPatterns=['choose a fixture option']",
        )),
    )
    .await;
    claude_hook(
        &d,
        &client,
        &id,
        json!({"hook_event_name":"Stop","last_assistant_message":"fixture finished"}),
    )
    .await;
    let original = d
        .wait_for(&client, &id, "idle", Duration::from_secs(5))
        .await;
    let target = format!(
        "={}:",
        original["terminalId"].as_str().expect("owned terminal")
    );
    std::fs::write(d.home.path().join("open-dialog"), "").expect("show dialog");
    let waiting = d
        .wait_for(&client, &id, "waiting", Duration::from_secs(16))
        .await;
    assert_eq!(waiting["attention"]["kind"], "output");
    assert!(
        matches!(send(&client, &id).await, Err(ClientError::Rpc { code, .. }) if code == "agents.awaiting_input")
    );
    assert_eq!(d.paste_count(), 0);

    std::fs::write(d.home.path().join("decided"), "").expect("dismiss dialog");
    let visible = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let pane = d.tmux(&["capture-pane", "-p", "-J", "-t", &target]);
            if pane.contains("dialog closed") {
                break pane;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("fixture repainted");
    assert!(!visible.contains("choose a fixture option"));
    assert!(
        d.tmux(&["capture-pane", "-p", "-J", "-S", "-15", "-t", &target])
            .contains("choose a fixture option")
    );
    let idle = d
        .wait_for(&client, &id, "idle", Duration::from_secs(12))
        .await;
    assert_eq!(idle["attention"], original["attention"]);
    assert_eq!(idle["sessionId"], original["sessionId"]);
    assert_eq!(idle["followUps"], original["followUps"]);
    send(&client, &id)
        .await
        .expect("send past a dismissed dialog");
    assert_eq!(d.paste_count(), 1);
}

#[tokio::test]
async fn an_answered_approval_left_in_scrollback_does_not_keep_a_running_task_waiting() {
    const APPROVE: &str = "Yes, proceed";
    let tool = r#"#!/usr/bin/env bash
touch "$HOME/fake-codex-started"
cat "$HOME/screen.txt"
while [ ! -e "$HOME/decided" ]; do sleep 0.05; done
printf '\033[2J\033[H'
cat "$HOME/after.txt"
while IFS= read -r line; do printf '%s\n' "$line" >> "$HOME/received"; done
"#;
    let (d, client, id) = showing_as(
        "codex",
        tool,
        "# fixture\n---\n  1. Yes, proceed (y)\n",
        APPROVE,
        "load-buffer",
        None,
    )
    .await;
    let waiting = d
        .wait_for(&client, &id, "waiting", Duration::from_secs(12))
        .await;
    assert_eq!(waiting["attention"]["kind"], "output");
    let target = format!("={}:", waiting["terminalId"].as_str().expect("terminal"));
    std::fs::write(d.home.path().join("after.txt"), screen(WORKING)).expect("working");
    std::fs::write(d.home.path().join("decided"), "").expect("answered");
    support::bounded(async {
        loop {
            let visible = d.tmux(&["capture-pane", "-p", "-J", "-t", &target]);
            if visible.contains("context left") {
                assert!(!visible.contains(APPROVE));
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(
        d.tmux(&["capture-pane", "-p", "-J", "-S", "-15", "-t", &target])
            .contains(APPROVE)
    );
    d.wait_for(&client, &id, "running", Duration::from_secs(12))
        .await;
    send(&client, &id).await.expect("send after approval");
    assert_eq!(d.paste_count(), 1);
}
