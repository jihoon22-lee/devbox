use super::TestDaemon;
use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};
impl TestDaemon {
    /// Read only this fixture's persisted launch, never bypass hook correlation.
    pub async fn agent_launch(&self, id: &str) -> String {
        let migrations = devbox_projects::MIGRATIONS
            .iter()
            .chain(devbox_terminal::MIGRATIONS)
            .chain(devbox_agents::MIGRATIONS)
            .chain(devbox_runtime::MIGRATIONS)
            .chain(devbox_secrets::MIGRATIONS)
            .chain(devbox_api::MIGRATIONS)
            .chain(devbox_webhooks::MIGRATIONS)
            .chain(devbox_search::MIGRATIONS)
            .chain(devbox_activity::MIGRATIONS)
            .copied()
            .collect::<Vec<_>>();
        let db = devbox_core::Db::open(
            &self.paths.db_path,
            &self.paths.backups_dir,
            env!("CARGO_PKG_VERSION"),
            &migrations,
        )
        .expect("owned DB");
        let id = id.to_owned();
        db.read(move |connection| {
            connection.query_row(
                "SELECT json_extract(body,'$.launch_id') FROM agents_runtime WHERE id=?1",
                [id],
                |row| row.get(0),
            )
        })
        .await
        .expect("owned launch")
    }
    pub fn start_with_env(env: &[(&str, &str)]) -> Self {
        let mut daemon = Self::fixture();
        daemon
            .extra_env
            .extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        daemon.launch();
        daemon
    }
    /// Configure a fixture before `launch`; production config is loaded once at startup.
    pub fn write_config(&self, text: &str) {
        assert!(self.child.is_none(), "write config before launch");
        std::fs::create_dir_all(&self.paths.config_dir).expect("create owned config");
        std::fs::write(self.paths.config_dir.join("config.toml"), text)
            .expect("write owned config");
    }
    pub fn git_repo(&self, relative: &str) -> String {
        let path = self.home.path().join(relative);
        assert!(path.starts_with(self.home.path()));
        assert!(!Path::new(relative).components().any(|c| matches!(
            c,
            std::path::Component::ParentDir | std::path::Component::RootDir
        )));
        std::fs::create_dir_all(&path).expect("create owned repository");
        self.git(&path, &["init", "-q", "-b", "main"]);
        std::fs::write(path.join("initial.txt"), "initial\n").expect("write initial file");
        self.git(&path, &["add", "initial.txt"]);
        self.git(&path, &["commit", "-qm", "initial"]);
        path.to_str().expect("fixture UTF-8").into()
    }
    pub fn git(&self, path: &Path, args: &[&str]) {
        let output = self
            .environment("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .expect("fixture git");
        assert!(
            output.status.success(),
            "fixture git: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    pub async fn add_project(&self, client: &Client, path: &str) -> String {
        let body = client
            .raw_call("projects.add", json!({"path":path}), None)
            .await
            .expect("add fixture project");
        serde_json::from_str::<Value>(&body).expect("project")["id"]
            .as_str()
            .expect("id")
            .into()
    }
    pub async fn create_agent(
        &self,
        client: &Client,
        project: &str,
        profile: &str,
        worktree: bool,
    ) -> String {
        self.approve_project(client, project).await;
        let body = client.raw_call("agents.create", json!({"projectId":project,"title":"Fix login","profile":profile,"worktree":worktree,"prompt":"fix it"}), None).await.expect("create fixture agent");
        serde_json::from_str::<Value>(&body).expect("task")["id"]
            .as_str()
            .expect("id")
            .into()
    }

    /// Explicitly consent to commands belonging to this test's owned repository.
    /// Trust-denial regressions call raw RPC instead of this convenience helper.
    pub async fn approve_project(&self, client: &Client, project: &str) {
        let raw=client.raw_call("projects.trust_preview",json!({"id":project,"operation":"create","agentId":null,"worktrees":[],"worktree":true}),None).await.expect("owned fixture preview");
        let preview: Value = serde_json::from_str(&raw).expect("preview");
        assert!(
            Path::new(preview["canonicalPath"].as_str().expect("path"))
                .starts_with(self.home.path()),
            "only consent to fixture commands"
        );
        client.raw_call("projects.trust_approve",json!({"id":project,"expectedCanonicalPath":preview["canonicalPath"],"expectedDigest":preview["digest"],"expectedScopeVersion":preview["scopeVersion"]}),None).await.expect("explicit owned-fixture command consent");
    }
    pub async fn wait_for(
        &self,
        client: &Client,
        id: &str,
        state: &str,
        timeout: Duration,
    ) -> Value {
        self.wait_until(client, id, state, false, timeout).await
    }
    /// As [`Self::wait_for`], and until the task names its terminal: the daemon stores that once
    /// the creation has answered, while the program it started may already have reported.
    pub async fn wait_for_terminal(
        &self,
        client: &Client,
        id: &str,
        state: &str,
        timeout: Duration,
    ) -> Value {
        self.wait_until(client, id, state, true, timeout).await
    }
    async fn wait_until(
        &self,
        client: &Client,
        id: &str,
        state: &str,
        with_terminal: bool,
        timeout: Duration,
    ) -> Value {
        let deadline = Instant::now() + timeout;
        loop {
            let body = client
                .raw_call("agents.get", json!({"id":id}), None)
                .await
                .expect("get fixture agent");
            let task: Value = serde_json::from_str(&body).expect("task");
            if task["state"] == state && (!with_terminal || task["terminalId"].is_string()) {
                return task;
            }
            assert!(
                Instant::now() < deadline,
                "expected {state}, got {task}; {}",
                std::fs::read_to_string(self.home.path().join("stderr.log")).unwrap_or_default()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    /// Query this fixture's own tmux server (`-L devbox-<test instance>`), never the default one.
    pub fn tmux(&self, args: &[&str]) -> String {
        let output = self
            .environment("tmux")
            .args(["-L", &format!("devbox-{}", self.instance)])
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .expect("owned tmux");
        assert!(
            output.status.success(),
            "owned tmux {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
    pub fn kill_tmux_server(&self) {
        devbox_test_support::kill_tmux_server(&format!("devbox-{}", self.instance));
    }
    /// Put a `tmux` wrapper first on this daemon's PATH. It appends a byte to `paste-count` for
    /// every `paste-buffer` call and, while `fail-tmux` exists, fails the given `operation`.
    /// Only this fixture daemon sees it; the real owned tmux server remains unchanged.
    pub fn tmux_failure_wrapper(&mut self, operation: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = self.home.path().join("bin");
        std::fs::create_dir(&bin).expect("owned wrapper directory");
        let wrapper = bin.join("tmux");
        let marker = self.home.path().join("fail-tmux");
        let count = self.home.path().join("paste-count");
        devbox_test_support::write_executable(
            &wrapper,
            &format!(
                "#!/bin/sh\nfor arg in \"$@\"; do if [ \"$arg\" = paste-buffer ]; then printf x >>{}; fi; done\nif [ -f {} ]; then\n for arg in \"$@\"; do\n  if [ \"$arg\" = '{}' ]; then cat >/dev/null; exit 1; fi\n done\nfi\nexec /usr/bin/tmux \"$@\"\n",
                devbox_core::sh_quote(count.to_str().expect("counter")),
                devbox_core::sh_quote(marker.to_str().expect("marker")),
                operation,
            ),
        );
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
            .expect("wrapper permissions");
        let mut path = vec![bin];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").expect("PATH"),
        ));
        self.extra_env.push((
            "PATH".into(),
            std::env::join_paths(path)
                .expect("fixture PATH")
                .to_str()
                .expect("UTF-8 PATH")
                .into(),
        ));
    }
    /// How many `paste-buffer` calls the wrapper has seen.
    pub fn paste_count(&self) -> usize {
        std::fs::read_to_string(self.home.path().join("paste-count")).map_or(0, |bytes| bytes.len())
    }
}
