use devbox_terminal::tmux::{Tmux, TmuxError, supports_extended_keys};
use std::time::Duration;
struct Fixture {
    home: tempfile::TempDir,
    tmux: Tmux,
}
impl Fixture {
    fn new() -> Self {
        Self::with_conf(devbox_terminal::TMUX_CONF)
    }
    fn with_conf(config: &str) -> Self {
        let home = tempfile::tempdir().expect("fixture home");
        let conf = home.path().join("tmux.conf");
        std::fs::write(&conf, config).expect("fixture config");
        let socket = format!("devbox-test-{}", uuid::Uuid::new_v4().simple());
        Self {
            home,
            tmux: Tmux::with(socket, conf),
        }
    }
    async fn assert_csi_u_if_supported(&self) {
        let version = self
            .tmux
            .run(&["display-message", "-p", "#{version}"])
            .await
            .expect("server version");
        if supports_extended_keys(&version) {
            let format = self
                .tmux
                .run(&["show", "-sv", "extended-keys-format"])
                .await
                .expect("server key format");
            assert_eq!(format.trim(), "csi-u");
        }
    }
    async fn extended_keys(&self) -> String {
        let shown = self.tmux.run(&["show", "-s", "extended-keys"]).await;
        shown.expect("show extended-keys").trim().to_owned()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        devbox_test_support::kill_tmux_server(self.tmux.socket());
    }
}
#[cfg(unix)]
#[tokio::test]
async fn fixture_cleans_up_a_socket_left_by_a_stopped_server() {
    let fixture = Fixture::new();
    fixture
        .tmux
        .start_direct()
        .await
        .expect("start owned server");
    let path = fixture
        .tmux
        .run(&["display-message", "-p", "#{socket_path}"])
        .await
        .expect("owned socket path");
    let path = std::path::Path::new(path.trim());
    fixture.tmux.kill_server().await;
    drop(fixture);
    assert!(
        !path.exists(),
        "fixture socket remained at {}",
        path.display()
    );
}
#[tokio::test]
async fn a_failed_enter_after_pasting_preserves_the_other_named_buffer() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("owned server");
    for name in ["keep", "target"] {
        t.new_session(name, fixture.home.path(), Some("exec cat"), &[])
            .await
            .expect("owned session");
    }
    t.run(&["set-buffer", "-b", "fixture-keep", "preserved"])
        .await
        .expect("other buffer");
    // The paste consumed its own temporary buffer. The subsequent Enter
    // now fails, so best-effort cleanup no longer has anything to remove.
    t.run(&[
        "set-hook",
        "-g",
        "after-paste-buffer",
        "kill-session -t =target",
    ])
    .await
    .expect("close after paste");
    let failure = t
        .paste_with_delivery("target", "fixture text", true)
        .await
        .expect_err("closed before Enter");
    assert_eq!(
        failure.delivery,
        devbox_terminal::tmux::PasteDelivery::Unknown
    );
    assert!(
        matches!(failure.error, TmuxError::Failed { operation, .. } if operation == "send-keys")
    );
    assert_eq!(
        t.run(&["show-buffer", "-b", "fixture-keep"])
            .await
            .expect("other buffer survived"),
        "preserved"
    );
}
#[tokio::test]
async fn creates_lists_captures_pastes_and_kills_only_owned_sessions() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("start fixture tmux");
    t.new_session(
        "s1",
        fixture.home.path(),
        Some("bash --norc --noprofile"),
        &[("DEVBOX_X".into(), "one ' two".into())],
    )
    .await
    .expect("new session");
    assert!(
        t.capture_history("s1", 2000)
            .await
            .expect("empty history")
            .is_empty(),
        "visible screen must not be replayed as history"
    );
    t.paste(
        "s1",
        "for i in $(seq 1 120); do echo line-$i; done; printf 'value=%s\\n' \"$DEVBOX_X\"",
        true,
    )
    .await
    .expect("paste shell command");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if t.capture_tail("s1", 10)
                .await
                .expect("capture output")
                .contains("value=one ' two")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("shell output deadline");
    let sessions = t.list().await.expect("list sessions");
    let s = sessions
        .iter()
        .find(|s| s.name == "s1")
        .expect("owned session");
    assert_eq!(s.path, fixture.home.path().canonicalize().expect("cwd"));
    let history = String::from_utf8(t.capture_history("s1", 2000).await.expect("history"))
        .expect("UTF8 history");
    // tmux 3.2 pads the rows it joins with blanks.
    assert!(
        history
            .split("\r\n")
            .any(|line| line.trim_end() == "line-1"),
        "{history}"
    );
    t.new_session("s10", fixture.home.path(), Some("bash --norc"), &[])
        .await
        .expect("sibling session");
    t.kill_session("s1")
        .await
        .expect("close exact owned session");
    assert_eq!(
        t.list()
            .await
            .expect("sibling survives")
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["s10"]
    );
    t.kill_session("s10").await.expect("close sibling");
    assert!(t.list().await.expect("empty server").is_empty());
}
#[test]
fn tmux_conf_enables_extended_keys_quietly() {
    let conf = devbox_terminal::TMUX_CONF;
    let lines: Vec<&str> = conf
        .lines()
        .filter(|l| l.contains("extended-keys"))
        .collect();
    // `-q` lets tmux 3.2-3.4, which lack the format option, skip it without an error.
    assert_eq!(
        lines,
        [
            "set -s extended-keys on",
            "set -sq extended-keys-format csi-u"
        ]
    );
    // `always` would hand extended keys to programs that never asked for them.
    assert!(!conf.contains("always"));
}
#[tokio::test]
async fn server_started_from_the_shipped_conf_has_extended_keys_on() {
    let fixture = Fixture::new();
    fixture
        .tmux
        .start_direct()
        .await
        .expect("start fixture tmux");
    assert_eq!(fixture.extended_keys().await, "extended-keys on");
    fixture.assert_csi_u_if_supported().await;
}
#[tokio::test]
async fn applying_extended_keys_reaches_a_server_started_without_them() {
    // A server that outlived an update was started from a config without the two lines
    // and never reads it again.
    let old: String = (devbox_terminal::TMUX_CONF.lines())
        .filter(|line| !line.contains("extended-keys"))
        .map(|line| format!("{line}\n"))
        .collect();
    let fixture = Fixture::with_conf(&old);
    fixture
        .tmux
        .start_direct()
        .await
        .expect("start fixture tmux");
    assert_eq!(fixture.extended_keys().await, "extended-keys off");
    fixture
        .tmux
        .apply_extended_keys()
        .await
        .expect("apply to the running server");
    assert_eq!(fixture.extended_keys().await, "extended-keys on");
    fixture.assert_csi_u_if_supported().await;
    // Every daemon start applies them again.
    fixture
        .tmux
        .apply_extended_keys()
        .await
        .expect("apply again");
    assert_eq!(fixture.extended_keys().await, "extended-keys on");
    fixture.assert_csi_u_if_supported().await;
}
#[tokio::test]
async fn applying_extended_keys_without_a_server_starts_nothing() {
    let fixture = Fixture::new();
    // tmux reports `No such file or directory` only while its socket file does not exist.
    let socket_missing = || async {
        let probe = fixture.tmux.run(&["list-sessions"]).await;
        matches!(probe, Err(TmuxError::Failed { stderr, .. }) if stderr.contains("No such file or directory"))
    };
    assert!(socket_missing().await);
    fixture
        .tmux
        .apply_extended_keys()
        .await
        .expect("no server is not an error");
    assert!(socket_missing().await, "no server or socket was created");
}
#[test]
fn only_tmux_3_5_or_newer_carries_extended_keys() {
    // `tmux -V` prints `tmux 3.6` and a newline; the server's `#{version}` a bare `3.6`.
    for version in [
        "tmux 3.5",
        "tmux 3.5a",
        "tmux 3.6",
        "tmux 3.6\n",
        "tmux next-3.6",
        "tmux 4.0",
        "tmux 10.1",
        "3.5",
        "3.5a",
        "3.6",
        "3.6\n",
        "next-3.6",
        "4.0",
    ] {
        assert!(supports_extended_keys(version), "{version:?}");
    }
    // Unknown counts as older: Shift+Enter then stays a plain Enter. `next-3.5` is a build
    // on the way to 3.5, so it is older than 3.5.
    for version in [
        "tmux 3.4",
        "tmux 3.4\n",
        "tmux 3.3a",
        "tmux 3.2",
        "tmux next-3.4",
        "tmux next-3.5",
        "tmux master",
        "tmux 3.5-rc",
        "tmux openbsd-7.6",
        "3.4",
        "3.4\n",
        "3.3a",
        "next-3.5",
        "master",
        "3.5-rc",
        "garbage 9.9",
        "",
    ] {
        assert!(!supports_extended_keys(version), "{version:?}");
    }
}
/// The one place tmux decides what Shift+Enter becomes for a program that never asked for
/// extended keys. From 3.5, which is when the app sends Shift+Enter as an extended key, that
/// program gets Enter. Below 3.5 the app sends a plain Enter. tmux 3.4 parses `S-Enter` but
/// drops Shift+Enter for a program that never asked for extended keys (the drop
/// `supports_extended_keys` documents), so `send-keys` falls back to typing the name as text
/// and the test does not apply there.
#[tokio::test]
async fn shift_enter_reaches_a_program_that_did_not_ask_for_extended_keys_as_enter() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("start fixture tmux");
    // One hex line per byte the program reads, without line editing or echo.
    let dump = "sh -c 'stty -icanon -icrnl -echo min 1 time 0; echo ready; while :; do dd bs=1 count=1 2>/dev/null | od -An -tx1; done'";
    t.new_session("keys", fixture.home.path(), Some(dump), &[])
        .await
        .expect("byte dump session");
    let read = || async {
        let screen = t.capture_tail("keys", 50).await.expect("capture");
        let (_, after) = screen.split_once("ready")?;
        Some(
            after
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    };
    let until = async |done: &dyn Fn(&[String]) -> bool| {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match read().await {
                    Some(bytes) if done(&bytes) => return bytes,
                    _ => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        })
        .await
        .expect("byte dump deadline")
    };
    until(&|_| true).await;
    let version = t
        .run(&["display-message", "-p", "#{version}"])
        .await
        .expect("server version");
    // The app sends no extended Shift+Enter on this tmux; tmux 3.4 would type `S-Enter` as text.
    if !supports_extended_keys(&version) {
        return;
    }
    let sent = t.run(&["send-keys", "-t", "=keys:", "S-Enter"]).await;
    // `x` marks the end of whatever tmux wrote for Shift+Enter.
    t.run(&["send-keys", "-t", "=keys:", "-l", "x"])
        .await
        .expect("send marker");
    let bytes = until(&|bytes| bytes.iter().any(|byte| byte == "78")).await;
    assert!(
        t.extended_keys("keys").await,
        "extended_keys is false on tmux {version}: {bytes:?}"
    );
    assert_eq!(bytes, ["0d", "78"], "{version} {sent:?}");
}
/// tmux shows the errors of its configuration in the first pane of a new server, and that view
/// takes what is typed: on 3.2 an option it does not know must not be an error.
#[tokio::test]
async fn a_new_shell_is_not_covered_by_an_error_view() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("start fixture tmux");
    let shell = "env HISTFILE=/dev/null bash --norc --noprofile";
    t.new_session("first", fixture.home.path(), Some(shell), &[])
        .await
        .expect("first session");
    let mode = t
        .run(&["display-message", "-p", "-t", "=first:", "#{pane_in_mode}"])
        .await
        .expect("pane mode");
    assert_eq!(mode.trim(), "0");
    t.paste("first", "echo typed-$((40 + 2))", true)
        .await
        .expect("type into the first shell");
    tokio::time::timeout(Duration::from_secs(5), async {
        while !t
            .capture_tail("first", 10)
            .await
            .expect("capture output")
            .contains("typed-42")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("shell output deadline");
}
/// tmux prints a program's name as the program chose it, so a name can carry the two
/// characters that separate the fields and rows of the list.
#[tokio::test]
async fn a_program_name_with_tabs_and_line_breaks_keeps_its_shell_listed() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("start fixture tmux");
    let home = fixture.home.path().canonicalize().expect("cwd");
    // Printed raw, this cuts the real row short of its folder and adds a complete row `forged`.
    let renamed = r#"exec bash -c 'exec -a "$(printf "sh\t/wrong\nforged\t0\tbash")" sleep 30'"#;
    t.new_session("renamed", &home, Some(renamed), &[])
        .await
        .expect("renamed program");
    t.new_session("plain", &home, Some("sleep 30"), &[])
        .await
        .expect("plain session");
    tokio::time::timeout(Duration::from_secs(5), async {
        let query = [
            "display-message",
            "-p",
            "-t",
            "=renamed:",
            "#{pane_current_command}",
        ];
        while !t.run(&query).await.expect("name").contains("forged") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("renamed program deadline");
    let mut sessions = t.list().await.expect("list sessions");
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(
        sessions
            .iter()
            .map(|s| (s.name.as_str(), s.path.as_path()))
            .collect::<Vec<_>>(),
        [("plain", home.as_path()), ("renamed", home.as_path())]
    );
    assert_eq!(sessions[1].command, "sh /wrong forged 0 bash");
}
#[tokio::test]
async fn a_folder_name_that_ends_in_a_carriage_return_is_listed_complete() {
    let fixture = Fixture::new();
    let t = &fixture.tmux;
    t.start_direct().await.expect("start fixture tmux");
    let folder = fixture.home.path().join("ends\r");
    std::fs::create_dir(&folder).expect("fixture folder");
    let folder = folder.canonicalize().expect("cwd");
    t.new_session("s1", &folder, Some("sleep 30"), &[])
        .await
        .expect("new session");
    let sessions = t.list().await.expect("list sessions");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].path, folder);
}
