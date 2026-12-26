//! Personal tasks and services on a real user manager, without a project or beside one.
mod support;
use devbox_cli::client::{Client, ClientError, Subscription};
use devbox_core::notify::{Notification, NotificationReason};
use devbox_runtime::*;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use support::{TestDaemon, bounded, runtime::RuntimeFixture};

/// A folder in the fixture's home, by its real path.
fn folder(f: &RuntimeFixture, name: &str) -> PathBuf {
    let path = f.daemon.home.path().join(name);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize().expect("fixture folder")
}

fn task(id: &str, command: &str, cwd: &Path, dependencies: &[&str]) -> RunDef {
    RunDef::Task(TaskDef {
        id: id.into(),
        command: command.into(),
        cwd: Some(cwd.display().to_string()),
        depends_on: dependencies.iter().map(|id| (*id).to_owned()).collect(),
        ..Default::default()
    })
}

fn service(id: &str, command: &str, cwd: &Path, dependencies: &[&str]) -> RunDef {
    RunDef::Service(ServiceDef {
        id: id.into(),
        command: command.into(),
        cwd: Some(cwd.display().to_string()),
        depends_on: dependencies.iter().map(|id| (*id).to_owned()).collect(),
        ..Default::default()
    })
}

async fn define(c: &Client, def: RunDef) {
    bounded(c.call::<RuntimeDefine>(&DefineRun {
        expected: None,
        owner: Some(RunOwner::Personal),
        project_id: None,
        def,
        save_to: SaveTo::ThisPc,
        expect: None,
    }))
    .await
    .expect("personal definition");
}

fn request(id: &str) -> StartRun {
    StartRun {
        owner: Some(RunOwner::Personal),
        project_id: None,
        id: id.into(),
        worktree: None,
    }
}

async fn start(f: &RuntimeFixture, c: &Client, id: &str) -> Run {
    bounded(c.call::<RuntimeStart>(&request(id)))
        .await
        .unwrap_or_else(|error| {
            panic!(
                "start {id}: {error:?}; daemon={}",
                std::fs::read_to_string(f.daemon.home.path().join("stderr.log"))
                    .unwrap_or_default()
            )
        })
}

/// The step a refused start names.
fn changed_step(error: ClientError) -> String {
    match error {
        ClientError::Rpc { code, detail, .. } => {
            assert_eq!(code, "runtime.folder_changed");
            let detail: Value = serde_json::from_str(detail.expect("detail").get()).expect("JSON");
            detail["id"].as_str().expect("step").to_owned()
        }
        other => panic!("not a domain error: {other}"),
    }
}

async fn runs(c: &Client, owner: RunOwner) -> Vec<Run> {
    bounded(c.call::<RuntimeRuns>(&RunsQuery {
        owner: Some(owner),
        limit: 100,
        ..Default::default()
    }))
    .await
    .expect("runs")
    .items
}

async fn find(c: &Client, id: &str) -> Run {
    bounded(c.call::<RuntimeGet>(&RunId { run_id: id.into() }))
        .await
        .expect("run")
        .run
}

async fn wait(c: &Client, id: &str, expected: RunState) -> Run {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let run = find(c, id).await;
        if run.state == expected {
            return run;
        }
        assert!(Instant::now() < deadline, "expected {expected:?}: {run:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A file a command writes once it runs.
async fn written(path: &Path, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let found = std::fs::read_to_string(path).unwrap_or_default();
        if found == expected {
            return;
        }
        assert!(Instant::now() < deadline, "{path:?}: {found:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn active(f: &RuntimeFixture, run: &Run) -> bool {
    f.show(&run.unit).get("ActiveState").map(String::as_str) == Some("active")
}

async fn stop(c: &Client, run: &Run) {
    bounded(c.call::<RuntimeStop>(&RunId {
        run_id: run.id.clone(),
    }))
    .await
    .expect("stop");
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_personal_task_runs_in_its_folder() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    // A name that the unit's properties have to quote, byte for byte.
    let work = folder(&f, "my work 100% $HOME \"q\"");
    define(&c, task("where", "pwd", &work, &[])).await;
    let started = start(&f, &c, "where").await;
    let run = wait(&c, &started.id, RunState::Exited).await;
    assert_eq!(run.exit.as_ref().and_then(|exit| exit.code), Some(0));
    assert_eq!(run.project_id, None);
    assert_eq!(runs(&c, RunOwner::Personal).await[0].id, run.id);

    let found = bounded(c.raw_call(
        "logs.search",
        json!({"sources":[{"kind":"run","runId":run.id}],"query":"work","limit":10}),
        None,
    ))
    .await
    .expect("the log opens");
    let found: Value = serde_json::from_str(&found).expect("JSON");
    assert_eq!(found["items"][0]["text"], json!(work), "{found}");
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_folder_replaced_during_an_earlier_step_is_refused() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let (first, second) = (folder(&f, "first"), folder(&f, "second"));
    let other = folder(&f, "other");
    let swap = "mv ../second ../second-old && ln -s other ../second";
    define(&c, task("first", swap, &first, &[])).await;
    define(&c, task("second", "touch ran", &second, &["first"])).await;
    let error = bounded(c.call::<RuntimeStart>(&request("second")))
        .await
        .expect_err("the folder changed");
    assert_eq!(changed_step(error), "second");
    let recorded = runs(&c, RunOwner::Personal).await;
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert_eq!(recorded[0].def_id, "first");
    // The finished first step may still be listed; nothing else is.
    assert!(f.units().iter().all(|unit| *unit == recorded[0].unit));
    assert!(!other.join("ran").exists());
    assert!(!f.daemon.home.path().join("second-old/ran").exists());

    // A restart whose own dependency moves the folder: the running service stays.
    let server = folder(&f, "server");
    let swap =
        "if [ -f seen ]; then mv ../server ../server-old && ln -s other ../server; fi; touch seen";
    define(&c, task("swap", swap, &first, &[])).await;
    define(&c, service("server", "exec sleep 60", &server, &["swap"])).await;
    let run = start(&f, &c, "server").await;
    let before = wait(&c, &run.id, RunState::Running).await;
    let error = bounded(c.call::<RuntimeRestart>(&RunId {
        run_id: run.id.clone(),
    }))
    .await
    .expect_err("the folder changed");
    assert_eq!(changed_step(error), "server");
    let after = find(&c, &run.id).await;
    assert_eq!((after.state, after.pid), (RunState::Running, before.pid));
    assert!(active(&f, &after));
}

/// The log of a run, once it says that its folder changed.
async fn refusal(f: &RuntimeFixture, id: &str) {
    let log = f.daemon.paths.data_dir.join(format!("runs/{id}.log"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("저장한 폴더가 없거나 다른 곳을 가리켜 명령을 시작하지 않았습니다.")
        {
            return;
        }
        assert!(Instant::now() < deadline, "no refusal: {text}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_service_restarted_by_systemd_stays_out_of_a_replaced_folder() {
    for link in [true, false] {
        restart_after_replacement(link).await;
    }
}

async fn restart_after_replacement(link: bool) {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let (server, other) = (folder(&f, "server"), folder(&f, "other"));
    let home = f.daemon.home.path().canonicalize().expect("fixture home");
    let script = format!(
        "echo x >> {count}; touch here; while [ ! -f {crash} ]; do sleep 0.05; done; exit 1",
        count = home.join("count").display(),
        crash = home.join("crash").display()
    );
    let mut def = service("server", &script, &server, &[]);
    if let RunDef::Service(def) = &mut def {
        def.restart = RestartPolicy::OnFailure;
        def.restart_sec = 1;
    }
    define(&c, def).await;
    let run = start(&f, &c, "server").await;
    written(&home.join("count"), "x\n").await;

    std::fs::rename(&server, home.join("server-old")).expect("owned folder");
    if link {
        std::os::unix::fs::symlink(&other, &server).expect("owned link");
    } else {
        std::fs::create_dir(&server).expect("new directory at the same path");
    }
    std::fs::write(home.join("crash"), "").expect("let the command fail");
    refusal(&f, &run.id).await;
    let failed = wait(&c, &run.id, RunState::Failed).await;
    assert_eq!(failed.exit.as_ref().and_then(|exit| exit.code), Some(79));
    // Long enough for the next automatic restart, had there been one.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let state = f.show(&failed.unit);
    assert_eq!(state.get("NRestarts").map(String::as_str), Some("1"));
    assert_eq!(state.get("ActiveState").map(String::as_str), Some("failed"));
    assert_eq!(find(&c, &run.id).await.state, RunState::Failed);
    written(&home.join("count"), "x\n").await;
    assert!(!server.join("here").exists());
}

async fn notices(c: &Client) -> Subscription {
    bounded(c.subscribe("notify.raised"))
        .await
        .expect("notice subscription")
}

/// Another look at an ended run tells nothing again.
async fn quiet(c: &Client, alerts: &mut Subscription, ended: &Run) {
    bounded(c.call::<RuntimeExited>(&exit_record::Exited {
        run_id: ended.id.clone(),
        attempt_id: ended.attempt_id.clone().expect("attempt"),
    }))
    .await
    .expect("another look");
    let again = tokio::time::timeout(Duration::from_millis(400), alerts.next_event()).await;
    assert!(again.is_err(), "a second notice");
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_service_whose_folder_is_gone_is_not_restarted_over_and_over() {
    let mut f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let server = folder(&f, "server");
    let home = f.daemon.home.path().canonicalize().expect("fixture home");
    let script = format!(
        "echo ready > started; while [ ! -f {crash} ]; do sleep 0.05; done; exit 1",
        crash = home.join("crash").display()
    );
    let mut def = service("server", &script, &server, &[]);
    if let RunDef::Service(def) = &mut def {
        def.restart = RestartPolicy::OnFailure;
        def.restart_sec = 1;
    }
    define(&c, def).await;
    let mut alerts = notices(&c).await;
    let run = start(&f, &c, "server").await;
    wait(&c, &run.id, RunState::Running).await;
    // The unit can be running before the wrapper checks its folder. Remove
    // it only once the first command has started, so the restart sees CHDIR.
    written(&server.join("started"), "ready\n").await;

    std::fs::rename(&server, home.join("server-old")).expect("owned folder");
    std::fs::write(home.join("crash"), "").expect("let the command fail");
    let value = |key: &str| f.show(&run.unit).get(key).cloned();
    let deadline = Instant::now() + Duration::from_secs(10);
    while value("ExecMainStatus").as_deref() != Some("200") {
        assert!(Instant::now() < deadline, "systemd did not try again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Long enough for the next automatic restart, had there been one.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(value("NRestarts").as_deref(), Some("1"));
    assert_eq!(value("ActiveState").as_deref(), Some("failed"));

    // The daemon learns of it by its look every ten seconds.
    let ended = wait(&c, &run.id, RunState::Failed).await;
    let exit = ended.exit.clone().expect("an end of its own");
    assert_eq!(exit.code, Some(200), "the command before it ended with 1");
    assert_eq!(ended.attempt_id.as_deref(), Some(&*exit.attempt_id));
    assert_eq!(ended.attempt_id, value("InvocationID"));
    refusal(&f, &run.id).await;
    // Nobody else says that the service is no longer started again.
    let event = bounded(alerts.next_event()).await.expect("notice");
    let told: Notification = serde_json::from_str(&event.payload).expect("typed notice");
    assert!(matches!(told.reason, NotificationReason::FolderChanged));
    assert_eq!(
        (told.project_id, told.run_id, told.task.as_deref()),
        (None, Some(run.id.clone()), Some("server"))
    );
    quiet(&c, &mut alerts, &ended).await;

    // The next daemon finds the same unit and has nothing to add.
    f.daemon.restart();
    let c = f.daemon.client().await;
    let mut alerts = notices(&c).await;
    let again = find(&c, &run.id).await;
    quiet(&c, &mut alerts, &again).await;
    assert_eq!((again.state, again.exit), (RunState::Failed, Some(exit)));
    let log = f.daemon.paths.data_dir.join(format!("runs/{}.log", run.id));
    let log = std::fs::read_to_string(log).expect("log");
    assert_eq!(log.matches("저장한 폴더가").count(), 1, "{log}");
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_folder_replaced_while_a_restart_stops_the_old_run_starts_nothing() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let (server, other) = (folder(&f, "server"), folder(&f, "other"));
    // The stop comes after the daemon's last check: the folder changes exactly in between.
    let script = "trap 'mv ../server ../server-old && ln -s other ../server; exit 0' TERM; \
                  touch here; while :; do sleep 0.05; done";
    define(&c, service("server", script, &server, &[])).await;
    let run = start(&f, &c, "server").await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !server.join("here").exists() {
        assert!(Instant::now() < deadline, "the command did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    bounded(c.call::<RuntimeRestart>(&RunId {
        run_id: run.id.clone(),
    }))
    .await
    .expect("the unit starts");
    refusal(&f, &run.id).await;
    wait(&c, &run.id, RunState::Failed).await;
    assert!(
        server.is_symlink(),
        "the folder was replaced during the stop"
    );
    assert!(!other.join("here").exists());
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn same_named_tasks_start_their_own_command() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let own = folder(&f, "own");
    let command = |name: &str| format!("echo {name} > mark; exec sleep 60");
    define(&c, service("web", &command("personal"), &own, &[])).await;
    define(&c, service("api", "exec sleep 60", &own, &["web"])).await;

    let mut projects = Vec::new();
    for name in ["one", "two"] {
        let repo = f.daemon.git_repo(name);
        let project = f.daemon.add_project(&c, &repo).await;
        let def = support::runtime::service("web", &command(name), RestartPolicy::No);
        f.define(&c, &project, def, SaveTo::ThisPc).await;
        let run = f.start(&c, &project, "web").await;
        written(&Path::new(&repo).join("mark"), &format!("{name}\n")).await;
        projects.push((project, run));
    }

    // Neither project's running `web` serves the personal `api`.
    let api = start(&f, &c, "api").await;
    written(&own.join("mark"), "personal\n").await;
    let personal = runs(&c, RunOwner::Personal).await;
    assert_eq!(personal.len(), 2, "{personal:?}");
    let web = personal
        .iter()
        .find(|run| run.def_id == "web")
        .expect("web");
    for (project, run) in &projects {
        assert_ne!(run.id, web.id);
        let listed = f.runs(&c, project).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, run.id);
    }
    stop(&c, web).await;
    for (_, run) in &projects {
        assert!(active(&f, run));
    }
    assert!(active(&f, &api));
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn removing_a_project_leaves_a_personal_service_running() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let project = f.project(&c).await;
    let inside = folder(&f, "project/inside");
    define(&c, service("own", "exec sleep 60", &inside, &[])).await;
    let run = start(&f, &c, "own").await;
    bounded(c.raw_call("projects.remove", json!({"id":project}), None))
        .await
        .expect("remove the project");
    let listed = runs(&c, RunOwner::Personal).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, run.id);
    assert!(active(&f, &run));
    stop(&c, &run).await;
    wait(&c, &run.id, RunState::Stopped).await;
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_personal_service_is_found_again_after_a_restart() {
    let mut f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    let work = folder(&f, "PRIVATE_FOLDER");
    let mut def = service(
        "own",
        r#"test "$DEST" = PRIVATE_ENV && echo x >> count; exec sleep 60 # PRIVATE_COMMAND"#,
        &work,
        &[],
    );
    let RunDef::Service(settings) = &mut def else {
        unreachable!()
    };
    settings.env.insert("DEST".into(), "PRIVATE_ENV".into());
    define(&c, def).await;
    let run = start(&f, &c, "own").await;
    written(&work.join("count"), "x\n").await;
    let before = wait(&c, &run.id, RunState::Running).await;
    assert!(before.port.is_some());
    let properties = f.show(&run.unit);
    assert_eq!(properties["Description"], format!("Devbox {}", run.id));
    assert!(!properties["Environment"].contains("PRIVATE_ENV"));
    let diagnostic = std::fs::read_to_string(f.daemon.home.path().join("stderr.log"))
        .expect("daemon diagnostics");
    assert!(!diagnostic.contains("PRIVATE_"));
    drop(c);
    f.daemon.restart();
    let c = f.daemon.client().await;
    let after = wait(&c, &run.id, RunState::Running).await;
    assert_eq!(
        (
            &after.unit,
            after.port,
            after.pid,
            after.project_id.as_deref()
        ),
        (&before.unit, before.port, before.pid, None)
    );
    written(&work.join("count"), "x\n").await;
    stop(&c, &after).await;
    wait(&c, &run.id, RunState::Stopped).await;
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_personal_port_is_not_the_folders_project() {
    let f = RuntimeFixture::new();
    let c = f.daemon.client().await;
    f.project(&c).await;
    let inside = folder(&f, "project/inside");
    // Busy, so that it is among the processes a list without a selected project keeps.
    let listen = "exec python3 -I -c 'import os,socket\ns=socket.create_server((\"127.0.0.1\",int(os.environ[\"DEVBOX_PORT\"])))\nwhile True: pass'";
    define(&c, service("own", listen, &inside, &[])).await;
    let run = start(&f, &c, "own").await;
    let port = run.port.expect("assigned port");
    let deadline = Instant::now() + Duration::from_secs(5);
    let row = loop {
        let list = bounded(c.raw_call("observe.port_list", json!({}), None))
            .await
            .expect("ports");
        let list: Value = serde_json::from_str(&list).expect("JSON");
        let found = list["items"]
            .as_array()
            .expect("ports")
            .iter()
            .find(|row| row["port"] == port && row["runId"] == run.id.as_str())
            .cloned();
        if let Some(row) = found {
            break row;
        }
        assert!(Instant::now() < deadline, "no port {port}: {list}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(row["projectId"], Value::Null, "{row}");
    // The CPU share that ranks it is known from the second sample on.
    let deadline = Instant::now() + Duration::from_secs(5);
    let row = loop {
        let list = bounded(c.raw_call("observe.processes", json!({}), None))
            .await
            .expect("processes");
        let list: Value = serde_json::from_str(&list).expect("JSON");
        let found = list
            .as_array()
            .expect("processes")
            .iter()
            .find(|row| row["runId"] == run.id.as_str())
            .cloned();
        if let Some(row) = found {
            break row;
        }
        assert!(Instant::now() < deadline, "no process of the run");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(row["projectId"], Value::Null, "{row}");
    stop(&c, &run).await;
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_folder_with_a_personal_run_is_in_use() {
    let d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned dirs");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("tmux config");
    d.write_config("[[agents.profiles]]\nid='fake'\nlabel='Fixture'\ncommand='bash -c \"while read -r line; do :; done\"'\nhooks='none'\n");
    let repo = d.git_repo("projects/app");
    let f = RuntimeFixture::with_daemon(d);
    let c = f.daemon.client().await;
    let project = f.daemon.add_project(&c, &repo).await;
    let agent = f.daemon.create_agent(&c, &project, "fake", true).await;
    let task = f
        .daemon
        .wait_for(&c, &agent, "running", Duration::from_secs(5))
        .await;
    let worktree = PathBuf::from(task["worktreePath"].as_str().expect("work folder"));
    define(&c, service("own", "exec sleep 60", &worktree, &[])).await;
    let run = start(&f, &c, "own").await;

    let check = bounded(c.raw_call("agents.discard_check", json!({"id":agent}), None))
        .await
        .expect("discard check");
    let check: Value = serde_json::from_str(&check).expect("JSON");
    let refused = bounded(c.raw_call(
        "agents.discard",
        json!({"id":agent,"expect":{"headOid":check["headOid"],
            "unmergedCommits":check["unmergedCommits"],"discardFingerprint":check["fingerprint"]}}),
        None,
    ))
    .await
    .expect_err("a personal service runs inside");
    let ClientError::Rpc { code, detail, .. } = refused else {
        panic!("not a domain error: {refused}");
    };
    assert_eq!(code, "agents.folder_in_use");
    let detail: Value = serde_json::from_str(detail.expect("detail").get()).expect("JSON");
    let users = detail["users"].as_array().expect("users");
    assert!(
        users
            .iter()
            .any(|user| user["kind"] == "run" && user["name"] == "own"),
        "{detail}"
    );
    assert!(worktree.is_dir());
    assert!(active(&f, &run));
    stop(&c, &run).await;
}
