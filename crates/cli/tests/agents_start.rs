//! `agents.start` in a folder of its own or in one the user chose: no project and no Git needed.
#[path = "mcp_cases/support.rs"]
mod mcp_support;
mod support;
use devbox_cli::client::{Client, ClientError};
use mcp_support::Mcp;
use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use support::TestDaemon;

/// Every hook family's tool: it holds its pane and writes nothing where it runs.
const HOLD: &str = "while IFS= read -r line; do :; done\n";
const FAMILIES: [&str; 4] = ["claude", "codex", "opencode", "pi"];

/// One profile per hook family, named after it, plus Antigravity and a tool that is not there.
/// `before` runs on the fixture before its daemon starts.
fn fixture_with(before: impl FnOnce(&mut TestDaemon)) -> TestDaemon {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux config");
    let tool = d.home.path().join("hold.sh");
    std::fs::write(&tool, HOLD).expect("owned fake tool");
    let command = serde_json::to_string(&format!(
        "bash {}",
        devbox_core::sh_quote(tool.to_str().expect("path"))
    ))
    .expect("TOML quoted string");
    let mut config = String::new();
    for hooks in FAMILIES.into_iter().chain(["antigravity"]) {
        config += &format!(
            "[[agents.profiles]]\nid='{hooks}-fixture'\nlabel='{hooks} fixture'\ncommand={command}\nhooks='{hooks}'\n"
        );
    }
    config += "[[agents.profiles]]\nid='missing'\nlabel='Missing'\ncommand='devbox-owned-missing-tool'\nhooks='none'\n";
    d.write_config(&config);
    // pi's folder is the one under this fixture's home, whatever the test run has set.
    for key in ["PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR"] {
        d.extra_env.push((key.into(), String::new()));
    }
    before(&mut d);
    d.launch();
    d
}

fn fixture() -> TestDaemon {
    fixture_with(|_| {})
}

async fn call(c: &Client, method: &str, params: Value) -> Value {
    serde_json::from_str(&c.raw_call(method, params, None).await.expect(method)).expect("JSON")
}

/// The wire code and detail of a refused call.
async fn refused(c: &Client, method: &str, params: Value) -> (String, Value) {
    match c.raw_call(method, params, None).await {
        Err(ClientError::Rpc { code, detail, .. }) => (code, json!(detail)),
        other => panic!("{method} was not refused: {other:?}"),
    }
}

fn request(target: Value, profile: &str, title: &str) -> Value {
    json!({"requestId":uuid::Uuid::new_v4().simple().to_string(),"target":target,"title":title,"profile":profile,"prompt":""})
}

fn directory(path: &Path) -> Value {
    json!({"kind":"directory","path":path,"projectId":null})
}

fn managed() -> Value {
    json!({"kind":"managed","projectId":null})
}

async fn start(c: &Client, target: Value, profile: &str, title: &str) -> Value {
    call(c, "agents.start", request(target, profile, title)).await
}

async fn running(d: &TestDaemon, c: &Client, task: &Value) -> Value {
    d.wait_for(
        c,
        task["id"].as_str().expect("id"),
        "running",
        Duration::from_secs(10),
    )
    .await
}

fn folder(d: &TestDaemon, relative: &str) -> PathBuf {
    let path = d.home.path().join(relative);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize().expect("owned folder")
}

/// The names in a folder; a folder that is not there has none.
fn entries(path: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

async fn project_count(c: &Client) -> usize {
    call(c, "projects.list", json!({})).await["items"]
        .as_array()
        .expect("projects")
        .len()
}

#[tokio::test]
async fn a_task_starts_in_a_folder_without_git_or_a_project() {
    // A `git` that leaves a mark, ahead of the real one for the daemon and everything it starts.
    let d = fixture_with(|d| {
        let bin = d.home.path().join("bin");
        std::fs::create_dir(&bin).expect("owned bin");
        let git = bin.join("git");
        devbox_test_support::write_executable(
            &git,
            "#!/bin/sh\ntouch \"$HOME/git-was-run\"\nexit 1\n",
        );
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let mut path = vec![bin];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").expect("PATH"),
        ));
        let path = std::env::join_paths(path).expect("PATH");
        d.extra_env
            .push(("PATH".into(), path.to_str().expect("UTF-8 PATH").into()));
    });
    let c = d.client().await;
    let plain = folder(&d, "plain");
    std::fs::write(plain.join("notes.txt"), "mine\n").expect("owned file");
    let before = entries(&plain);
    assert_eq!(project_count(&c).await, 0);
    let mut ids = Vec::new();
    for family in FAMILIES {
        let task = start(&c, directory(&plain), &format!("{family}-fixture"), family).await;
        let task = running(&d, &c, &task).await;
        assert_eq!(task["workdir"], plain.to_str().expect("path"), "{family}");
        assert_eq!(task["location"], "directory", "{family}");
        ids.push(task["id"].clone());
    }
    let mut mcp = Mcp::start(&d);
    let reply = mcp.tool("devbox_agents", json!({}));
    mcp.finish();
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .expect("MCP text");
    let listed: Value = serde_json::from_str(text).expect("MCP JSON");
    let items = listed["items"].as_array().expect("items");
    for id in ids {
        let item = items.iter().find(|item| item["id"] == id).expect("listed");
        assert_eq!(item.get("projectId"), Some(&Value::Null), "{item}");
    }
    assert_eq!(project_count(&c).await, 0);
    assert!(!plain.join(".git").exists());
    assert_eq!(entries(&plain), before);
    assert!(!d.home.path().join("git-was-run").exists());
}

#[tokio::test]
async fn a_managed_task_gets_its_own_private_folder() {
    let d = fixture();
    let c = d.client().await;
    let root = d.paths.work_dir.clone();
    assert!(!root.exists(), "made with the first task only");
    let mut names = Vec::new();
    for (title, slug) in [
        ("Fix login", "fix-login"),
        ("Fix login", "fix-login"),
        ("로그인 고치기", "task"),
    ] {
        let task = start(&c, managed(), "claude-fixture", title).await;
        let task = running(&d, &c, &task).await;
        let id = task["id"].as_str().expect("id");
        let name = format!("{slug}-{}", &id[1..9]);
        let workdir = root.canonicalize().expect("work root").join(&name);
        assert_eq!(task["workdir"], workdir.to_str().expect("path"));
        assert_eq!(task["location"], "managed");
        assert_eq!(task["worktreePath"], Value::Null);
        assert_eq!(task["branch"], Value::Null);
        for folder in [&root, &workdir] {
            let mode = std::fs::metadata(folder).expect("folder").permissions();
            assert_eq!(mode.mode() & 0o777, 0o700, "{}", folder.display());
        }
        names.push(name);
    }
    names.sort();
    assert_eq!(entries(&root), names);
}

#[tokio::test]
async fn a_link_reads_no_project_configuration() {
    let d = fixture();
    let repo = d.git_repo("projects/linked");
    let config = Path::new(&repo).join(".devbox");
    std::fs::create_dir(&config).expect("config folder");
    std::fs::write(
        config.join("devbox.toml"),
        "[agent]\ncopy=['secret.txt']\nsetup=['touch \"$HOME/setup-ran\"']\nteardown=['touch \"$HOME/teardown-ran\"']\n[[task]]\nid='build'\ncommand='touch \"$HOME/task-ran\"'\n",
    )
    .expect("project config");
    std::fs::write(Path::new(&repo).join("secret.txt"), "secret\n").expect("copy source");
    let c = d.client().await;
    let project = d.add_project(&c, &repo).await;
    let task = start(
        &c,
        json!({"kind":"managed","projectId":project}),
        "claude-fixture",
        "Linked",
    )
    .await;
    let task = running(&d, &c, &task).await;
    let id = task["id"].as_str().expect("id");
    assert_eq!(task["projectId"], project.as_str());
    let workdir = PathBuf::from(task["workdir"].as_str().expect("workdir"));
    assert_eq!(entries(&workdir), Vec::<String>::new(), "nothing is copied");
    assert!(!d.home.path().join("setup-ran").exists());

    let run = json!({"projectId":project,"id":"build","worktree":id});
    let test = json!({"id":project,"operation":"test","agentId":id,"worktrees":[],"worktree":null});
    let status = json!({"target":{"projectId":project,"worktreeId":id}});
    refused(&c, "runtime.start", run.clone()).await;
    let (code, _) = refused(&c, "projects.trust_preview", test).await;
    assert_eq!(code, "projects.trust_context_invalid");
    let (code, _) = refused(&c, "git.status", status).await;
    assert_eq!(code, "git.invalid_target");
    let summary = call(&c, "projects.summary", json!({})).await;
    assert_eq!(summary["items"][0]["id"], project.as_str());
    assert_eq!(summary["items"][0]["agents"]["open"], 1);

    // With the project trusted and a fixed run environment, only the task's location still
    // refuses a run in its folder.
    let env = devbox_cli::setup::capture_env(b"PATH=/usr/local/bin:/usr/bin:/bin\0LANG=C.UTF-8\0");
    std::fs::write(d.paths.instance_config_dir.join("env"), env).expect("fixture env");
    d.approve_project(&c, &project).await;
    let (code, detail) = refused(&c, "runtime.start", run).await;
    assert_eq!(code, "runtime.def_invalid");
    assert!(detail.to_string().contains("agent worktree"), "{detail}");
    for marker in ["setup-ran", "teardown-ran", "task-ran"] {
        assert!(!d.home.path().join(marker).exists(), "{marker}");
    }
}

#[tokio::test]
async fn an_antigravity_task_starts_in_a_folder_of_its_own_with_nothing_of_devboxs() {
    let d = fixture();
    let c = d.client().await;
    let mut params = request(managed(), "antigravity-fixture", "No hooks");
    params["prompt"] = json!("fix it");
    let task = call(&c, "agents.start", params).await;
    let task = running(&d, &c, &task).await;
    // The user types the instruction into agy: devbox neither sends it nor waits to.
    assert_eq!(task["firstInstruction"]["delivery"], "notSent");
    let workdir = PathBuf::from(task["workdir"].as_str().expect("workdir"));
    assert_eq!(entries(&workdir), Vec::<String>::new());
    assert_eq!(
        entries(&d.paths.work_dir).len(),
        1,
        "no hooks folder beside it"
    );
}

#[tokio::test]
async fn refused_starts_leave_no_folder() {
    let d = fixture();
    let c = d.client().await;
    let root = d.paths.work_dir.clone();
    let mut long = request(managed(), "claude-fixture", "Long");
    long["prompt"] = json!("x".repeat(64 * 1024 + 1));
    let gone = json!({"kind":"managed","projectId":"gone"});
    for (params, code) in [
        (request(managed(), "nope", "t"), "agents.profile_not_found"),
        (request(managed(), "missing", "t"), "agents.tool_missing"),
        (
            request(gone, "claude-fixture", "t"),
            "agents.project_not_found",
        ),
        (long, "agents.input_too_large"),
    ] {
        assert_eq!(refused(&c, "agents.start", params).await.0, code);
        assert_eq!(entries(&root), Vec::<String>::new(), "{code}");
    }
    // A work folder root that cannot hold a task: a file, then a link into Devbox's own data.
    std::fs::write(&root, "mine\n").expect("owned file");
    let params = request(managed(), "claude-fixture", "t");
    assert_eq!(
        refused(&c, "agents.start", params).await.0,
        "agents.folder_invalid"
    );
    std::fs::remove_file(&root).expect("owned file");
    std::os::unix::fs::symlink(&d.paths.data_dir, &root).expect("owned link");
    let before = entries(&d.paths.data_dir);
    let params = request(managed(), "claude-fixture", "t");
    assert_eq!(
        refused(&c, "agents.start", params).await.0,
        "agents.folder_private"
    );
    assert_eq!(entries(&d.paths.data_dir), before);
    assert_eq!(call(&c, "agents.list", json!({})).await["items"], json!([]));
}

#[tokio::test]
async fn a_repeated_managed_start_makes_one_folder() {
    let d = fixture();
    let (a, b) = (d.client().await, d.client().await);
    let params = request(managed(), "claude-fixture", "Once");
    let (first, second) = tokio::join!(
        call(&a, "agents.start", params.clone()),
        call(&b, "agents.start", params.clone()),
    );
    assert_eq!(first["id"], second["id"]);
    running(&d, &a, &first).await;
    assert_eq!(entries(&d.paths.work_dir).len(), 1);
    call(
        &a,
        "agents.set_title",
        json!({"id":first["id"],"title":"Renamed","expect":{"title":"Once"}}),
    )
    .await;
    let again = call(&a, "agents.start", params).await;
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["title"], "Renamed");
    assert_eq!(entries(&d.paths.work_dir).len(), 1);
    let listed = call(&a, "agents.list", json!({})).await;
    assert_eq!(listed["items"].as_array().expect("items").len(), 1);
}

#[tokio::test]
async fn a_chosen_folder_is_checked_like_a_terminal_folder() {
    let d = fixture();
    let c = d.client().await;
    let home = d.home.path().canonicalize().expect("home");
    let plain = folder(&d, "plain");
    let file = home.join("file");
    std::fs::write(&file, "mine\n").expect("owned file");
    let broken = folder(&d, "two\nlines");
    let closed = folder(&d, "closed");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).expect("mode");
    for path in [
        Path::new("plain"),
        &home.join("gone"),
        &file,
        &broken,
        &closed,
    ] {
        let params = request(directory(path), "claude-fixture", "t");
        let (code, detail) = refused(&c, "agents.start", params).await;
        assert_eq!(code, "agents.folder_invalid", "{}", path.display());
        assert_eq!(detail["path"], path.to_str().expect("path"));
    }
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).expect("mode");

    let into = home.join("into-data");
    std::os::unix::fs::symlink(&d.paths.backups_dir, &into).expect("owned link");
    for path in [&d.paths.data_dir, &into] {
        let params = request(directory(path), "claude-fixture", "t");
        let (code, detail) = refused(&c, "agents.start", params).await;
        assert_eq!(code, "agents.folder_private", "{}", path.display());
        assert_eq!(detail["path"], path.to_str().expect("path"));
    }
    assert_eq!(call(&c, "agents.list", json!({})).await["items"], json!([]));

    let link = home.join("link");
    std::os::unix::fs::symlink(&plain, &link).expect("owned link");
    for (path, stored) in [(&home, &home), (&link, &plain)] {
        let task = start(&c, directory(path), "claude-fixture", "t").await;
        let task = running(&d, &c, &task).await;
        assert_eq!(task["workdir"], stored.to_str().expect("path"));
    }
}

/// Deliver a Claude hook the way the hook CLI does, for the task's current launch.
async fn claude_session(d: &TestDaemon, c: &Client, id: &str, cwd: &Path, session: &str) {
    let payload = json!({"hook_event_name":"SessionStart","session_id":session,"cwd":cwd});
    call(
        c,
        "agents.event",
        json!({"agentId":id,"launchId":d.agent_launch(id).await,"source":"claude","payload":payload.to_string()}),
    )
    .await;
}

#[tokio::test]
async fn two_tasks_share_a_folder() {
    let d = fixture();
    let c = d.client().await;
    let shared = folder(&d, "shared");
    let mut ids = Vec::new();
    for title in ["one", "two"] {
        let task = start(&c, directory(&shared), "claude-fixture", title).await;
        running(&d, &c, &task).await;
        ids.push(task["id"].as_str().expect("id").to_owned());
    }
    claude_session(&d, &c, &ids[0], &shared, "first-conversation").await;
    let other = call(&c, "agents.get", json!({"id":ids[1]})).await;
    assert_eq!(other["sessionId"], Value::Null);
    claude_session(&d, &c, &ids[1], &shared, "second-conversation").await;
    for (id, session) in ids
        .iter()
        .zip(["first-conversation", "second-conversation"])
    {
        let task = call(&c, "agents.get", json!({"id":id})).await;
        assert_eq!(task["sessionId"], session);
    }
}

/// A Codex rollout of `thread` in `cwd`, with one turn under way.
fn rollout(d: &TestDaemon, cwd: &str, thread: &str, turn: &str) {
    let time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let dir = d
        .home
        .path()
        .join(".codex/sessions")
        .join(time[..10].replace('-', "/"));
    std::fs::create_dir_all(&dir).expect("owned rollout dir");
    let body: String = [
        (
            "session_meta",
            json!({"id":thread,"timestamp":time,"cwd":cwd,"source":"cli","thread_source":"user"}),
        ),
        (
            "event_msg",
            json!({"type":"task_started","turn_id":turn,"started_at":time}),
        ),
        ("turn_context", json!({"turn_id":turn,"cwd":cwd})),
    ]
    .into_iter()
    .map(|(kind, payload)| {
        json!({"timestamp":time,"type":kind,"payload":payload}).to_string() + "\n"
    })
    .collect();
    std::fs::write(dir.join(format!("rollout-{thread}.jsonl")), body).expect("owned rollout");
}

/// A task row whose body no reader can parse. Closed with no close time, so no list reads it.
async fn insert_broken_row(d: &TestDaemon) {
    let migrations: Vec<devbox_core::Migration> = devbox_projects::MIGRATIONS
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
        .collect();
    let db = devbox_core::Db::open(
        &d.paths.db_path,
        &d.paths.backups_dir,
        env!("CARGO_PKG_VERSION"),
        &migrations,
    )
    .expect("owned DB");
    db.write(|tx| {
        tx.execute(
            "INSERT INTO agents_tasks(rowid,id,state,updated_ms,body) VALUES(-1,'broken','closed',0,'{')",
            [],
        )
    })
    .await
    .expect("broken row");
}

#[tokio::test]
async fn a_codex_task_waits_for_its_own_report_when_another_task_works_in_its_folder() {
    let d = fixture();
    let repo = d.git_repo("projects/codex");
    let c = d.client().await;
    let project = d.add_project(&c, &repo).await;
    let a = d.create_agent(&c, &project, "codex-fixture", true).await;
    let task = d.wait_for(&c, &a, "running", Duration::from_secs(10)).await;
    let shared = task["workdir"].as_str().expect("workdir").to_owned();
    let b = start(&c, directory(Path::new(&shared)), "codex-fixture", "B").await;
    running(&d, &c, &b).await;
    insert_broken_row(&d).await;

    rollout(&d, &shared, "b-thread", "b-turn");
    // The background read of Codex's metadata comes back at least every two seconds.
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until {
        let task = call(&c, "agents.get", json!({"id":a})).await;
        assert_eq!(task["sessionId"], Value::Null, "{task}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    rollout(&d, &shared, "a-thread", "a-turn");
    let notify = json!({"type":"agent-turn-complete","thread-id":"a-thread","turn-id":"a-turn","cwd":shared,"last-assistant-message":"done"});
    call(
        &c,
        "agents.event",
        json!({"agentId":a,"launchId":d.agent_launch(&a).await,"source":"codex","payload":notify.to_string()}),
    )
    .await;
    let task = d.wait_for(&c, &a, "idle", Duration::from_secs(5)).await;
    assert_eq!(task["sessionId"], "a-thread");

    // A task alone in its work folder still takes the one conversation there, so the question
    // about the folder is answered with the broken row in the table.
    let alone = d.create_agent(&c, &project, "codex-fixture", true).await;
    let task = d
        .wait_for(&c, &alone, "running", Duration::from_secs(10))
        .await;
    let own = task["workdir"].as_str().expect("workdir").to_owned();
    rollout(&d, &own, "alone-thread", "alone-turn");
    support::bounded(async {
        while call(&c, "agents.get", json!({"id":alone})).await["sessionId"] != "alone-thread" {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
}
