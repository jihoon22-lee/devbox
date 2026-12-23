//! A work folder that another task, a shell or a run is inside stays, whichever way it would be
//! removed.
mod support;
use devbox_cli::client::{Client, ClientError};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use support::{TestDaemon, runtime::RuntimeFixture};

const IN_USE: &str = "agents.folder_in_use";

struct Setup {
    f: RuntimeFixture,
    c: Client,
    repo: PathBuf,
    project: String,
    /// The teardown appends one byte here each time it runs.
    marker: PathBuf,
}

/// A project with a committed teardown and one tool that holds its pane. `after` is run by the
/// teardown once it has left its mark.
async fn setup(cleanup_after_close: bool, after: impl FnOnce(&Path) -> String) -> Setup {
    let d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux config");
    d.write_config(&format!(
        "[agents]\ncleanup_after_close={cleanup_after_close}\n[[agents.profiles]]\nid='fake'\nlabel='Fixture'\ncommand='bash -c \"while read -r line; do :; done\"'\nhooks='none'\n"
    ));
    let repo = PathBuf::from(d.git_repo("projects/app"));
    let marker = d.home.path().join("teardown-ran");
    let teardown = format!(
        "printf x >> {}{}",
        devbox_core::sh_quote(marker.to_str().expect("path")),
        after(d.home.path())
    );
    std::fs::create_dir_all(repo.join(".devbox")).expect("owned config");
    std::fs::write(
        repo.join(".devbox/devbox.toml"),
        format!(
            "[agent]\nteardown=[{}]\n",
            serde_json::to_string(&teardown).expect("TOML string")
        ),
    )
    .expect("owned config");
    d.git(&repo, &["add", ".devbox/devbox.toml"]);
    d.git(&repo, &["commit", "-qm", "teardown"]);
    let f = RuntimeFixture::with_daemon(d);
    let c = f.daemon.client().await;
    let project = f.daemon.add_project(&c, repo.to_str().expect("path")).await;
    Setup {
        f,
        c,
        repo,
        project,
        marker,
    }
}

impl Setup {
    async fn call(&self, method: &str, params: Value) -> Value {
        serde_json::from_str(&self.c.raw_call(method, params, None).await.expect(method))
            .expect("JSON")
    }
    /// The wire code and detail of a refused call.
    async fn refused(&self, method: &str, params: Value) -> (String, Value) {
        match self.c.raw_call(method, params, None).await {
            Err(ClientError::Rpc { code, detail, .. }) => (code, json!(detail)),
            other => panic!("{method} was not refused: {other:?}"),
        }
    }
    async fn running(&self, id: &str) -> Value {
        self.f
            .daemon
            .wait_for_terminal(&self.c, id, "running", Duration::from_secs(10))
            .await
    }
    /// A task with a work folder of its own.
    async fn task(&self) -> (Value, PathBuf) {
        let id = self
            .f
            .daemon
            .create_agent(&self.c, &self.project, "fake", true)
            .await;
        let task = self.running(&id).await;
        let wt = PathBuf::from(task["worktreePath"].as_str().expect("work folder"));
        (task, wt)
    }
    async fn directory_task(&self, path: &Path, title: &str) -> Value {
        let task = self
            .call(
                "agents.start",
                json!({"requestId":uuid::Uuid::new_v4().simple().to_string(),
                    "target":{"kind":"directory","path":path,"projectId":null},
                    "title":title,"profile":"fake","prompt":""}),
            )
            .await;
        self.running(task["id"].as_str().expect("id")).await
    }
    async fn shell(&self, cwd: &Path) -> String {
        let shell = self
            .call(
                "terminal.create",
                json!({"projectId":null,"cwd":cwd,"title":"zsh"}),
            )
            .await;
        shell["id"].as_str().expect("shell").into()
    }
    async fn leave(&self, shell: &str) {
        self.call("terminal.close", json!({"id":shell})).await;
    }
    /// Types `cd` into the shell and waits until the daemon sees it there.
    async fn enter(&self, shell: &str, folder: &Path) {
        let line = format!(
            "cd {}",
            devbox_core::sh_quote(folder.to_str().expect("path"))
        );
        self.f.daemon.tmux(&["send-keys", "-t", shell, "-l", &line]);
        self.f.daemon.tmux(&["send-keys", "-t", shell, "Enter"]);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let list = self.call("terminal.list", json!({"projectId":null})).await;
            let there = list["items"]
                .as_array()
                .expect("sessions")
                .iter()
                .any(|item| item["id"] == shell && item["currentPath"] == json!(folder));
            if there {
                return;
            }
            assert!(Instant::now() < deadline, "the shell did not enter: {list}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    async fn confirmed(&self, task: &Value) -> Value {
        let check = self
            .call("agents.discard_check", json!({"id":task["id"]}))
            .await;
        json!({"id":task["id"],"expect":{"headOid":check["headOid"],
            "unmergedCommits":check["unmergedCommits"],"discardFingerprint":check["fingerprint"]}})
    }
    async fn merge(&self, task: &Value) -> Value {
        let changes = self.call("agents.changes", json!({"id":task["id"]})).await;
        self.call(
            "agents.merge",
            json!({"id":task["id"],"strategy":"merge",
                "expect":{"headOid":changes["headOid"],"baseOid":changes["baseOid"]}}),
        )
        .await
    }
    async fn candidates(&self) -> Value {
        self.call(
            "agents.cleanup_candidates",
            json!({"projectId":self.project}),
        )
        .await
    }
    fn teardowns(&self) -> usize {
        std::fs::read_to_string(&self.marker)
            .map(|text| text.len())
            .unwrap_or_default()
    }
    fn has_branch(&self, task: &Value) {
        self.f.daemon.git(
            &self.repo,
            &[
                "show-ref",
                "--verify",
                &format!("refs/heads/{}", task["branch"].as_str().expect("branch")),
            ],
        );
    }
}

fn users(detail: &Value) -> Vec<(&str, &str)> {
    detail["users"]
        .as_array()
        .expect("users")
        .iter()
        .map(|user| {
            (
                user["kind"].as_str().expect("kind"),
                user["name"].as_str().expect("name"),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_discard_names_who_uses_the_folder() {
    let s = setup(true, |_| String::new()).await;
    let (task, wt) = s.task().await;
    let shell = s.shell(s.f.daemon.home.path()).await;
    s.enter(&shell, &wt).await;
    std::fs::create_dir(wt.join("sub")).expect("owned folder");
    let other = s.directory_task(&wt.join("sub"), "로그인 고치기").await;
    s.f.define(
        &s.c,
        &s.project,
        support::runtime::service("keeper", "sleep 600", devbox_runtime::RestartPolicy::No),
        devbox_runtime::SaveTo::ThisPc,
    )
    .await;
    let run = s
        .call(
            "runtime.start",
            json!({"projectId":s.project,"id":"keeper","worktree":task["id"]}),
        )
        .await;
    let terminal = task["terminalId"].as_str().expect("terminal");
    let pane = || {
        s.f.daemon
            .tmux(&["display-message", "-p", "-t", terminal, "#{pane_pid}"])
    };
    let before = pane();
    let discard = s.confirmed(&task).await;

    let (code, detail) = s.refused("agents.discard", discard.clone()).await;
    assert_eq!(code, IN_USE);
    assert_eq!(
        users(&detail),
        [
            ("agent", "로그인 고치기"),
            ("terminal", "zsh"),
            ("run", "keeper")
        ]
    );
    assert_eq!(detail["total"], 3);
    assert_eq!(s.teardowns(), 0);
    assert_eq!(pane(), before);
    assert!(wt.exists());

    s.leave(&shell).await;
    let (_, detail) = s.refused("agents.discard", discard.clone()).await;
    assert_eq!(
        users(&detail),
        [("agent", "로그인 고치기"), ("run", "keeper")]
    );
    s.call("agents.close", json!({"id":other["id"],"stopRunning":true}))
        .await;
    let (_, detail) = s.refused("agents.discard", discard.clone()).await;
    assert_eq!(users(&detail), [("run", "keeper")]);
    s.call("runtime.stop", json!({"runId":run["id"]})).await;
    s.f.wait(
        &s.c,
        &s.project,
        run["id"].as_str().expect("run"),
        devbox_runtime::RunState::Stopped,
        Duration::from_secs(10),
    )
    .await;
    // The empty folder of the directory task is no change of the work folder.
    let closed = s.call("agents.discard", s.confirmed(&task).await).await;
    assert_eq!(closed["closedHow"], "discarded");
    assert_eq!(s.teardowns(), 1);
    assert!(!wt.exists());
}

#[tokio::test]
async fn a_merge_goes_through_and_keeps_a_used_folder() {
    let s = setup(true, |_| String::new()).await;
    let (task, wt) = s.task().await;
    std::fs::write(wt.join("work.txt"), "done\n").expect("owned file");
    s.f.daemon.git(&wt, &["add", "work.txt"]);
    s.f.daemon.git(&wt, &["commit", "-qm", "work"]);
    let shell = s.shell(&wt).await;
    let closed = s.merge(&task).await;
    assert_eq!(closed["closedHow"], "merged");
    assert!(s.repo.join("work.txt").exists(), "merged into the base");
    let note: Value = serde_json::from_str(closed["cleanupError"].as_str().expect("a note"))
        .expect("an error's JSON");
    assert_eq!(note["code"], IN_USE);
    assert_eq!(s.teardowns(), 0);
    assert!(wt.exists());
    s.has_branch(&task);

    s.leave(&shell).await;
    let options = s.candidates().await;
    s.call(
        "agents.cleanup",
        json!({"projectId":s.project,"worktrees":options["worktrees"],"branches":options["branches"]}),
    )
    .await;
    assert_eq!(s.teardowns(), 1);
    assert!(!wt.exists());
}

#[tokio::test]
async fn a_shell_that_enters_during_teardown_keeps_the_task_open() {
    let s = setup(true, |home| {
        format!(
            "; while [ ! -e {} ]; do sleep 0.05; done",
            devbox_core::sh_quote(home.join("go").to_str().expect("path"))
        )
    })
    .await;
    let (task, wt) = s.task().await;
    let shell = s.shell(s.f.daemon.home.path()).await;
    let discard = s.confirmed(&task).await;
    let enter = async {
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.teardowns() == 0 {
            assert!(Instant::now() < deadline, "teardown did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        s.enter(&shell, &wt).await;
        std::fs::write(s.f.daemon.home.path().join("go"), "").expect("release the teardown");
    };
    let ((code, detail), ()) = tokio::join!(s.refused("agents.discard", discard.clone()), enter);
    assert_eq!(code, IN_USE);
    assert_eq!(users(&detail), [("terminal", "zsh")]);
    let open = s.call("agents.get", json!({"id":task["id"]})).await;
    assert_ne!(open["state"], "closed");
    assert!(wt.exists());
    s.has_branch(&task);

    s.leave(&shell).await;
    let closed = s.call("agents.discard", discard).await;
    assert_eq!(closed["closedHow"], "discarded");
    assert_eq!(s.teardowns(), 1);
    assert!(!wt.exists());
}

#[tokio::test]
async fn cleanup_lists_used_folders_apart_and_refuses_them() {
    let s = setup(false, |_| String::new()).await;
    let (task, wt) = s.task().await;
    s.merge(&task).await;
    let free = s.candidates().await;
    assert_eq!(free["worktrees"], json!([wt]));
    assert_eq!(free.get("inUse"), None);
    let shell = s.shell(&wt).await;

    let used = s.candidates().await;
    assert_eq!(used["worktrees"], json!([]));
    assert_eq!(used["branches"], json!([]));
    assert_eq!(
        used["inUse"],
        json!([{"path":wt,"users":[{"kind":"terminal","id":shell,"name":"zsh"}],"total":1}])
    );
    let source = s
        .call(
            "git.cleanup_candidates",
            json!({"target":{"projectId":s.project}}),
        )
        .await;
    assert_eq!(source, json!([]));
    let (code, detail) = s
        .refused(
            "agents.cleanup",
            json!({"projectId":s.project,"worktrees":[wt],"branches":[task["branch"]]}),
        )
        .await;
    assert_eq!(code, IN_USE);
    assert_eq!(users(&detail), [("terminal", "zsh")]);
    assert_eq!(s.teardowns(), 0);
    assert!(wt.exists());
    s.has_branch(&task);

    s.leave(&shell).await;
    assert_eq!(s.candidates().await, free);
}

#[tokio::test]
async fn own_terminal_and_sibling_folders_do_not_count() {
    let s = setup(true, |_| String::new()).await;
    let (task, wt) = s.task().await;
    std::fs::create_dir(wt.join("sub")).expect("owned folder");
    let closed = s.directory_task(&wt.join("sub"), "끝난 작업").await;
    s.call(
        "agents.close",
        json!({"id":closed["id"],"stopRunning":true}),
    )
    .await;
    let mut sibling = wt.clone().into_os_string();
    sibling.push("-2");
    let sibling = PathBuf::from(sibling);
    std::fs::create_dir(&sibling).expect("owned folder");
    s.shell(&sibling).await;
    // The task's own tool is still alive in the folder.
    let closed = s.call("agents.discard", s.confirmed(&task).await).await;
    assert_eq!(closed["closedHow"], "discarded");
    assert!(!wt.exists());
}

#[tokio::test]
async fn twenty_users_are_named_and_all_are_counted() {
    let s = setup(true, |_| String::new()).await;
    let (task, wt) = s.task().await;
    for _ in 0..21 {
        s.shell(&wt).await;
    }
    let (code, detail) = s.refused("agents.discard", s.confirmed(&task).await).await;
    assert_eq!(code, IN_USE);
    assert_eq!(users(&detail).len(), 20);
    assert_eq!(detail["total"], 21);
}
