//! `folders.*`: a read-only view of the folder a task or a shell works in.
mod support;
use devbox_cli::client::{Client, ClientError};
use devbox_protocol::message::ClientKind;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use support::{TestDaemon, bounded};

/// No user startup files, and no history written on exit.
const SHELL: &str = "env HISTFILE=/dev/null bash --norc --noprofile";

fn fixture() -> TestDaemon {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned fixture");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("owned fixture");
    d.write_config("[[agents.profiles]]\nid='idle'\nlabel='I'\ncommand='sleep 60'\nhooks='none'\n");
    d.launch();
    d
}

/// A folder that no project has registered.
fn folder(d: &TestDaemon, relative: &str) -> PathBuf {
    let path = d.home.path().join(relative);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize().expect("owned folder")
}

async fn call(c: &Client, method: &str, params: Value) -> Value {
    let body = bounded(c.raw_call(method, params, None))
        .await
        .expect(method);
    serde_json::from_str(&body).expect("JSON")
}

/// The wire code of a refused call.
async fn refused(c: &Client, method: &str, params: Value) -> String {
    match bounded(c.raw_call(method, params, None)).await {
        Err(ClientError::Rpc { code, .. }) => code,
        other => panic!("{method} was not refused: {other:?}"),
    }
}

async fn task_in(c: &Client, path: &Path) -> String {
    let task = call(
        c,
        "agents.start",
        json!({
            "requestId": uuid::Uuid::new_v4().simple().to_string(),
            "target": {"kind": "directory", "path": path, "projectId": null},
            "title": "Look around",
            "profile": "idle",
            "prompt": "",
        }),
    )
    .await;
    task["id"].as_str().expect("id").into()
}

async fn shell_in(c: &Client, path: &Path) -> String {
    let session = call(
        c,
        "terminal.create",
        json!({"projectId":null,"cwd":path,"title":null,"command":SHELL,"attachZellij":null}),
    )
    .await;
    session["id"].as_str().expect("id").into()
}

/// Types `cd` into the shell and waits until it is there.
async fn cd(d: &TestDaemon, c: &Client, session: &str, to: &Path) {
    let line = format!(
        "cd -- {}",
        devbox_core::sh_quote(to.to_str().expect("path"))
    );
    d.tmux(&["send-keys", "-t", session, "-l", &line]);
    d.tmux(&["send-keys", "-t", session, "Enter"]);
    bounded(async {
        while call(c, "terminal.current_directory", json!({"id":session})).await["path"]
            != json!(to)
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
}

async fn open(c: &Client, target: Value) -> Value {
    call(c, "folders.open", target).await
}

fn tree_of(view: &Value) -> Value {
    json!({"view":view["id"],"dir":"","showHidden":false,"cursor":null})
}

async fn names(c: &Client, view: &Value) -> Vec<String> {
    call(c, "folders.tree", tree_of(view)).await["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["name"].as_str().expect("name").into())
        .collect()
}

#[tokio::test]
async fn a_task_folder_and_a_shell_folder_open() {
    let d = fixture();
    let c = d.client().await;
    let work = folder(&d, "loose/task");
    std::fs::write(work.join("notes.txt"), "hello\n").expect("owned file");
    let task = task_in(&c, &work).await;

    let view = open(&c, json!({"task":task})).await;
    assert_eq!(
        (&view["path"], &view["git"]),
        (&json!(work), &json!(false)),
        "{view}"
    );
    assert_eq!(names(&c, &view).await, ["notes.txt"]);
    let file = call(
        &c,
        "folders.read",
        json!({"view":view["id"],"path":"notes.txt"}),
    )
    .await;
    assert_eq!(file, json!({"text":"hello\n","size":6,"unreadable":null}));
    assert_eq!(open(&c, json!({"task":task})).await["id"], view["id"]);

    // A registered project's task has its own folder, also after it is closed.
    let repo = d.git_repo("projects/app");
    let project = d.add_project(&c, &repo).await;
    let owned = d.create_agent(&c, &project, "idle", false).await;
    d.wait_for(&c, &owned, "running", std::time::Duration::from_secs(10))
        .await;
    let view = open(&c, json!({"task":owned})).await;
    assert_eq!((&view["path"], &view["git"]), (&json!(repo), &json!(true)));
    let check = call(&c, "agents.discard_check", json!({"id":owned})).await;
    let expect = json!({"headOid":check["headOid"],"unmergedCommits":check["unmergedCommits"],"discardFingerprint":check["fingerprint"]});
    let closed = call(&c, "agents.discard", json!({"id":owned,"expect":expect})).await;
    assert_eq!(closed["closedHow"], "discarded");
    assert_eq!(open(&c, json!({"task":owned})).await["id"], view["id"]);

    let start = folder(&d, "loose/start");
    let moved = folder(&d, "loose/moved");
    let session = shell_in(&c, &start).await;
    cd(&d, &c, &session, &moved).await;
    let view = open(&c, json!({"session":session})).await;
    assert_eq!(view["path"], json!(moved));
    assert_eq!(open(&c, json!({"session":session})).await["id"], view["id"]);

    for target in [json!({"task":"amissing"}), json!({"session":"tmissing"})] {
        assert_eq!(
            refused(&c, "folders.open", target.clone()).await,
            "folders.source_not_found",
            "{target}"
        );
    }
    std::fs::remove_dir(&moved).expect("remove owned folder");
    assert_eq!(
        refused(&c, "folders.open", json!({"session":session})).await,
        "folders.gone"
    );
    std::fs::remove_dir_all(&work).expect("remove owned folder");
    assert_eq!(
        refused(&c, "folders.open", json!({"task":task})).await,
        "folders.gone"
    );
}

#[tokio::test]
async fn a_worktree_task_opens_when_the_folder_holding_it_is_a_link() {
    let d = fixture();
    let c = d.client().await;
    let repo = d.git_repo("projects/app");
    let elsewhere = folder(&d, "elsewhere");
    let project = d.add_project(&c, &repo).await;
    let task = d.create_agent(&c, &project, "idle", true).await;
    d.wait_for(&c, &task, "running", std::time::Duration::from_secs(10))
        .await;
    // Moved to another place with a link left behind, as to another disk.
    let holder = PathBuf::from(format!("{repo}-agents"));
    let moved = elsewhere.join("app-agents");
    std::fs::rename(&holder, &moved).expect("move owned folder");
    std::os::unix::fs::symlink(&moved, &holder).expect("owned link");
    let stored = call(&c, "agents.get", json!({"id":task})).await["workdir"]
        .as_str()
        .map(PathBuf::from)
        .expect("workdir");
    let real = stored.canonicalize().expect("work folder");
    assert_ne!(stored, real, "the stored path goes through the link");
    std::fs::write(real.join("made.txt"), "").expect("owned file");

    let view = open(&c, json!({"task":task})).await;
    assert_eq!(view["path"], json!(real));
    assert!(names(&c, &view).await.contains(&"made.txt".to_owned()));

    // The work folder itself replaced by a link is still not followed.
    let kept = elsewhere.join("kept");
    std::fs::rename(&real, &kept).expect("move owned folder");
    std::os::unix::fs::symlink(&kept, &real).expect("owned link");
    assert_eq!(
        refused(&c, "folders.open", json!({"task":task})).await,
        "folders.gone"
    );
}

#[tokio::test]
async fn an_open_view_stays_after_the_shell_moves() {
    let d = fixture();
    let c = d.client().await;
    let first = folder(&d, "loose/first");
    let second = folder(&d, "loose/second");
    std::fs::write(first.join("one"), "").expect("owned file");
    std::fs::write(second.join("two"), "").expect("owned file");
    let session = shell_in(&c, &first).await;
    let view = open(&c, json!({"session":session})).await;
    cd(&d, &c, &session, &second).await;
    assert_eq!(names(&c, &view).await, ["one"]);
    assert_eq!(
        names(&c, &open(&c, json!({"session":session})).await).await,
        ["two"]
    );
}

#[tokio::test]
async fn an_unknown_view_is_not_found() {
    let mut d = fixture();
    let c = d.client().await;
    let work = folder(&d, "loose/work");
    let task = task_in(&c, &work).await;
    let view = open(&c, json!({"task":task})).await;
    let unknown = json!({"id":"unknown"});
    assert_eq!(
        refused(&c, "folders.tree", tree_of(&unknown)).await,
        "folders.not_found"
    );
    d.restart();
    let c = d.client().await;
    assert_eq!(
        refused(&c, "folders.tree", tree_of(&view)).await,
        "folders.not_found"
    );
    assert_eq!(
        refused(&c, "folders.read", json!({"view":view["id"],"path":"a"})).await,
        "folders.not_found"
    );
    assert_ne!(open(&c, json!({"task":task})).await["id"], view["id"]);
}

#[tokio::test]
async fn a_view_id_opens_nothing_for_writers() {
    let d = fixture();
    let c = d.client().await;
    let repo = d.git_repo("projects/app");
    let project = d.add_project(&c, &repo).await;
    let work = folder(&d, "loose/work");
    std::fs::write(work.join("a.txt"), "kept\n").expect("owned file");
    let task = task_in(&c, &work).await;
    let view = open(&c, json!({"task":task})).await;
    let id = view["id"].as_str().expect("id");

    let rev = json!({"hash":"0","size":5,"mtimeNs":"0","ino":"0"});
    for root in [format!("project:{id}"), format!("agents:{id}")] {
        let key = json!({"root":root,"path":"a.txt"});
        for (method, params, code) in [
            (
                "documents.claim",
                json!({"key":key,"policy":{"kind":"code"},"windowId":"w1"}),
                "documents.out_of_scope",
            ),
            (
                "files.create",
                json!({"key":{"root":root,"path":"new.txt"}}),
                "files.out_of_scope",
            ),
            (
                "files.delete",
                json!({"key":key,"expect":rev}),
                "files.out_of_scope",
            ),
        ] {
            assert_eq!(refused(&c, method, params).await, code, "{method} {root}");
        }
    }
    // A save names the lease a claim gave; a view is none.
    let save =
        json!({"leaseId":id,"seq":1,"baseRev":rev,"expect":"present","text":"overwritten\n"});
    assert_eq!(
        refused(&c, "documents.save", save).await,
        "documents.lease_lost"
    );
    for target in [
        json!({"projectId":id}),
        json!({"projectId":project,"worktreeId":id}),
    ] {
        let change = json!({"target":target,"path":"a.txt","expect":{"fingerprint":"0"}});
        for method in ["git.stage", "git.discard"] {
            assert_eq!(
                refused(&c, method, change.clone()).await,
                "git.invalid_target",
                "{method} {target}"
            );
        }
    }

    assert_eq!(
        std::fs::read_to_string(work.join("a.txt")).expect("owned file"),
        "kept\n"
    );
    assert_eq!(names(&c, &view).await, ["a.txt"]);
}

#[tokio::test]
async fn the_daemon_keeps_its_own_folders_out_of_a_view() {
    let d = fixture();
    let c = d.client().await;
    let data = d.paths.data_dir.canonicalize().expect("data folder");
    let session = shell_in(&c, &data).await;
    assert_eq!(
        refused(&c, "folders.open", json!({"session":session})).await,
        "folders.private"
    );
    let above = data.parent().expect("parent");
    let session = shell_in(&c, above).await;
    let view = open(&c, json!({"session":session})).await;
    let own = data
        .file_name()
        .and_then(|n| n.to_str())
        .expect("name")
        .to_owned();
    assert!(!names(&c, &view).await.contains(&own));
}

#[tokio::test]
async fn only_the_app_may_open_a_folder() {
    let d = fixture();
    let c = d.client().await;
    let work = folder(&d, "loose/work");
    let task = task_in(&c, &work).await;
    let view = open(&c, json!({"task":task})).await;
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        for (method, params) in [
            ("folders.open", json!({"task":task})),
            ("folders.tree", tree_of(&view)),
            ("folders.read", json!({"view":view["id"],"path":"a"})),
        ] {
            assert_eq!(
                refused(&other, method, params).await,
                "method_not_found",
                "{kind:?} {method}"
            );
        }
    }
}
