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
    assert_eq!(path.as_deref(), folder.to_str());
    let missing = owned.tmux.current_path("missing").await.expect("query");
    assert_eq!(missing, None);
}
