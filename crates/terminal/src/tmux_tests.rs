use super::*;

/// An owned server on its own socket; killed and its socket file removed even on failure.
struct Owned {
    tmux: Tmux,
    home: tempfile::TempDir,
}
impl Owned {
    fn new() -> Self {
        let home = tempfile::tempdir().expect("fixture directory");
        let conf = home.path().join("tmux.conf");
        std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
        let socket = format!("devbox-test-{}", uuid::Uuid::new_v4().simple());
        Self {
            tmux: Tmux::with(socket, conf),
            home,
        }
    }
    /// A session whose shell writes what it sees of the variable, now and every 50 ms.
    async fn session(&self, name: &str) {
        self.session_with_env(name, &[]).await;
    }
    async fn session_with_env(&self, name: &str, env: &[(String, String)]) {
        let file = self.home.path().join(name);
        let record = format!(
            "while :; do printf '%s' \"${{DEVBOX_S76_FIXTURE-unset}}\" > {0}.tmp && mv {0}.tmp {0}; sleep 0.05; done",
            devbox_core::sh_quote(&file.to_string_lossy())
        );
        self.tmux
            .new_session(name, self.home.path(), Some(&record), env)
            .await
            .expect("owned fixture session");
    }
    async fn seen(&self, name: &str) -> String {
        let file = self.home.path().join(name);
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(text) = std::fs::read_to_string(&file) {
                    return text;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("owned session wrote its environment")
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        devbox_test_support::kill_tmux_server(self.tmux.socket());
    }
}

#[tokio::test]
async fn set_global_env_reaches_new_sessions_only() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    owned.session("before").await;
    assert_eq!(owned.seen("before").await, "unset");
    // A trailing `;` would end a tmux command; quotes and spaces are plain text.
    let value = "/new bin:it's \"quoted\";";
    owned
        .tmux
        .set_global_env("DEVBOX_S76_FIXTURE", Some(value))
        .await
        .expect("set owned global variable");
    owned.session("after").await;
    assert_eq!(owned.seen("after").await, value);
    // The pane that was already running keeps the environment it started with.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(owned.seen("before").await, "unset");
    owned
        .tmux
        .set_global_env("DEVBOX_S76_FIXTURE", None)
        .await
        .expect("unset owned global variable");
    owned.session("removed").await;
    assert_eq!(owned.seen("removed").await, "unset");
    assert_eq!(owned.seen("after").await, value);
}

#[tokio::test]
async fn new_session_preserves_trailing_semicolon_env_and_rejects_invalid_keys() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let value = "val-with-trailing;";
    owned
        .session_with_env("semicolon", &[("DEVBOX_S76_FIXTURE".into(), value.into())])
        .await;
    assert_eq!(owned.seen("semicolon").await, value);
    assert!(
        owned
            .tmux
            .new_session(
                "badenv",
                owned.home.path(),
                Some("true"),
                &[("BAD-KEY".into(), "x".into())]
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn managed_server_readiness_waits_for_the_socket_without_spawning_a_second_server() {
    let home = tempfile::tempdir().expect("fixture directory");
    let conf = home.path().join("tmux.conf");
    std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
    let tmux = Tmux::with(
        format!("devbox-test-{}", uuid::Uuid::new_v4().simple()),
        conf,
    );
    let _cleanup = devbox_test_support::TmuxCleanup(tmux.socket().to_owned());
    let delayed = tmux.clone();
    let start = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        delayed.start_direct().await
    });
    let ready = tmux.wait_ready(Duration::from_secs(2)).await;
    let started = start.await.expect("fixture startup");
    started.expect("start owned fixture server");
    ready.expect("wait for managed server readiness");
}

#[tokio::test]
async fn managed_server_readiness_timeout_does_not_start_an_unmanaged_server() {
    let home = tempfile::tempdir().expect("fixture directory");
    let conf = home.path().join("tmux.conf");
    std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
    let tmux = Tmux::with(
        format!("devbox-test-{}", uuid::Uuid::new_v4().simple()),
        conf,
    );
    assert!(matches!(
        tmux.wait_ready(Duration::from_millis(30)).await,
        Err(TmuxError::Timeout)
    ));
    assert!(tmux.list().await.expect("no unmanaged server").is_empty());
}

#[tokio::test]
async fn current_path_strips_only_the_newline_tmux_adds() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let folder = owned
        .home
        .path()
        .canonicalize()
        .expect("canonical fixture directory")
        .join("ends in a newline\n");
    std::fs::create_dir(&folder).expect("fixture folder");
    owned
        .tmux
        .new_session("newline", &folder, Some("sleep 30"), &[])
        .await
        .expect("owned fixture session");
    let path = owned.tmux.current_path("newline").await.expect("query");
    assert_eq!(path.as_ref(), Some(&folder));
    let missing = owned.tmux.current_path("missing").await.expect("query");
    assert_eq!(missing, None);
}

/// Means something only with a systemd user bus (`XDG_RUNTIME_DIR` set): tmux then moves each
/// new pane into a scope of its own first, and until that is done reports its own folder.
#[tokio::test]
async fn a_new_session_reports_its_folder_as_soon_as_it_is_answered() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let folder = owned
        .home
        .path()
        .canonicalize()
        .expect("canonical fixture directory");
    for index in 0..10 {
        let name = format!("fresh{index}");
        let begun = std::time::Instant::now();
        owned
            .tmux
            .new_session(&name, &folder, Some("sleep 30"), &[])
            .await
            .expect("owned fixture session");
        // A creation this slow may have used up `wait_started`'s limit: wait for the program then.
        // A quicker one has to show it at once, which is what this test is about.
        if begun.elapsed() >= Duration::from_millis(500) {
            tokio::time::timeout(Duration::from_secs(5), async {
                while owned
                    .tmux
                    .list()
                    .await
                    .expect("list")
                    .iter()
                    .any(|row| row.name == name && row.command == "tmux")
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the program starts");
        }
        let listed = owned.tmux.list().await.expect("list");
        let row = listed.iter().find(|row| row.name == name).expect("new row");
        assert_eq!(row.path, folder, "{row:?}");
        assert_ne!(row.command, "tmux", "{row:?}");
        let path = owned.tmux.current_path(&name).await.expect("query");
        assert_eq!(path.as_ref(), Some(&folder));
    }
}

#[tokio::test]
async fn a_program_called_tmux_does_not_fail_a_creation() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let command = format!("exec tmux -L {} wait-for never", owned.tmux.socket());
    tokio::time::timeout(
        Duration::from_secs(5),
        owned
            .tmux
            .new_session("nested", owned.home.path(), Some(&command), &[]),
    )
    .await
    .expect("bounded wait")
    .expect("a creation running tmux");
    // Until the shell that tmux starts has run `exec`, the row names that shell.
    tokio::time::timeout(Duration::from_secs(5), async {
        while owned.tmux.list().await.expect("list")[0].command != "tmux" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the program's own name");
}

#[tokio::test]
async fn line_breaks_in_folder_names_change_no_row() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let home = owned
        .home
        .path()
        .canonicalize()
        .expect("canonical fixture directory");
    // The second line looks like a row of its own.
    let folders = [home.join("a\nforged\t0\tsh\t\n\nb\n"), home.join("plain")];
    for (name, folder) in ["broken", "plain"].iter().zip(&folders) {
        std::fs::create_dir(folder).expect("fixture folder");
        owned
            .tmux
            .new_session(name, folder, Some("sleep 30"), &[])
            .await
            .expect("owned fixture session");
    }
    let mut listed = owned.tmux.list().await.expect("list");
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    let seen: Vec<_> = listed
        .iter()
        .map(|row| (row.name.as_str(), row.path.as_path()))
        .collect();
    assert_eq!(
        seen,
        [
            ("broken", folders[0].as_path()),
            ("plain", folders[1].as_path())
        ]
    );
}

#[tokio::test]
async fn a_folder_name_is_never_read_as_a_tmux_format() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let home = owned
        .home
        .path()
        .canonicalize()
        .expect("canonical fixture directory");
    let names = [
        "a#Sb",
        "a##b",
        "a#[b",
        "a##[b",
        "a#{session_name}b",
        "j#(exit 1)k",
    ];
    let mut wrong = vec![];
    for (index, name) in names.iter().enumerate() {
        let folder = home.join(name);
        std::fs::create_dir(&folder).expect("fixture folder");
        let session = format!("format{index}");
        owned
            .tmux
            .new_session(&session, &folder, Some("sleep 30"), &[])
            .await
            .expect("owned fixture session");
        let path = owned.tmux.current_path(&session).await.expect("query");
        if path.as_ref() != Some(&folder) {
            wrong.push((name, path));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[tokio::test]
async fn a_creation_in_a_folder_that_is_gone_fails_without_a_session() {
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let gone = owned.home.path().join("gone");
    let result = owned
        .tmux
        .new_session("gone", &gone, Some("sleep 30"), &[])
        .await;
    assert!(result.is_err(), "{result:?}");
    assert!(!owned.tmux.session_present("gone").await.expect("query"));
}

#[tokio::test]
async fn a_creation_never_starts_the_server() {
    // The server would keep the folder of the shell that happened to start it.
    let owned = Owned::new();
    let result = owned
        .tmux
        .new_session("first", owned.home.path(), Some("sleep 30"), &[])
        .await;
    assert!(result.is_err(), "{result:?}");
    assert!(!owned.tmux.session_present("first").await.expect("query"));
}

/// tmux 3.2 knows neither option, and CI has no 3.2 to notice an error from them.
#[test]
fn options_newer_than_the_oldest_tmux_are_set_quietly() {
    for option in ["allow-passthrough", "extended-keys-format"] {
        let lines: Vec<_> = crate::TMUX_CONF
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .filter(|words| words.first() == Some(&"set") && words.get(2) == Some(&option))
            .collect();
        assert_eq!(lines.len(), 1, "{option}");
        assert!(lines[0][1].contains('q'), "{option}: {lines:?}");
    }
}

#[tokio::test]
async fn a_dead_pane_has_no_folder_though_its_number_names_a_process() {
    // The process of a pane: one without a terminal, as this test's own in CI, has no folder.
    let owned = Owned::new();
    owned
        .tmux
        .start_direct()
        .await
        .expect("start owned fixture server");
    let folder = owned
        .home
        .path()
        .canonicalize()
        .expect("canonical fixture directory");
    owned
        .tmux
        .new_session("live", &folder, Some("sleep 30"), &[])
        .await
        .expect("owned fixture session");
    // On a slow machine the pane may not stand in its folder yet: wait for the program.
    tokio::time::timeout(Duration::from_secs(5), async {
        while owned
            .tmux
            .list()
            .await
            .expect("list")
            .iter()
            .any(|row| row.name == "live" && row.command == "tmux")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the program starts");
    let pid = owned
        .tmux
        .run_utf8(&["display-message", "-p", "-t", "=live:", "#{pane_pid}"])
        .await
        .expect("query");
    let pid = pid.trim_end();
    assert_eq!(pane_folder("1", pid), std::path::PathBuf::new());
    assert_eq!(pane_folder("0", pid), folder);
}

/// A client that reaches a server on its way out can get this, on tmux 3.2 and on 3.6 alike
/// (`list-sessions` on 3.6 in 6 of 25 tries).
#[test]
fn a_server_that_just_ended_counts_as_no_server() {
    let error = TmuxError::Failed {
        operation: "display-message".into(),
        stderr: "server exited unexpectedly".into(),
    };
    assert!(error.missing());
}
