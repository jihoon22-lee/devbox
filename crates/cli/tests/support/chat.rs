//! Conversations with the scripted tool (`crates/harness/fixtures/synthetic/tool.py`).

use super::TestDaemon;
use devbox_cli::client::{Client, ClientError};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Far above what anything here takes, so that a loaded machine does not fail a test.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Every probe has its own working folder. Its owner removes it before answering.
pub fn check_probe_folder(cwd: &Value, root: &Path) {
    let path = Path::new(cwd.as_str().expect("probe working folder"));
    assert_eq!(path.parent(), Some(root));
    assert!(!path.exists());
}

pub struct Chat {
    pub daemon: TestDaemon,
    /// The folder of a task in a folder of the user's own.
    pub folder: PathBuf,
    /// The script of the profile `synth`; each profile has its own.
    pub script: PathBuf,
}

fn quoted(path: &Path) -> String {
    devbox_core::sh_quote(path.to_str().expect("UTF-8 path"))
}

/// The line of a profile that runs the scripted tool with `script`.
pub fn profile(id: &str, script: &Path) -> String {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../harness/fixtures/synthetic/tool.py")
        .canonicalize()
        .expect("scripted tool");
    let command = format!("python3 {} {}", quoted(&tool), quoted(script));
    let command = serde_json::to_string(&command).expect("TOML string");
    format!("[[agents.profiles]]\nid='{id}'\nlabel='{id}'\ncommand={command}\nhooks='synthetic'\n")
}

impl Chat {
    /// A daemon that is not launched yet, with the profile `synth`.
    pub fn new() -> Self {
        let daemon = TestDaemon::fixture();
        daemon.paths.ensure_dirs().expect("owned fixture");
        std::fs::write(
            daemon.paths.instance_config_dir.join("tmux.conf"),
            devbox_terminal::TMUX_CONF,
        )
        .expect("owned fixture");
        let folder = daemon.home.path().join("work");
        std::fs::create_dir(&folder).expect("work folder");
        let folder = folder.canonicalize().expect("work folder");
        let script = daemon.home.path().join("synth.json");
        std::fs::write(&script, "[]").expect("script");
        daemon.write_config(&profile("synth", &script));
        Self {
            daemon,
            folder,
            script,
        }
    }

    pub fn launched() -> Self {
        let mut chat = Self::new();
        chat.daemon.launch();
        chat
    }

    pub fn write_script(&self, script: Value) {
        std::fs::write(&self.script, script.to_string()).expect("script");
    }

    /// What the tool of `synth` was started with and received, one JSON value each.
    pub fn received(&self) -> Vec<Value> {
        received(&self.script)
    }

    pub fn request(&self, prompt: &str) -> Value {
        request(
            json!({"kind":"directory","path":self.folder,"projectId":null}),
            "synth",
            prompt,
        )
    }

    pub async fn start(&self, client: &Client, prompt: &str) -> String {
        start(client, self.request(prompt)).await
    }

    pub fn log(&self) -> String {
        let mut log =
            std::fs::read_to_string(self.daemon.home.path().join("stderr.log")).unwrap_or_default();
        for entry in std::fs::read_dir(&self.daemon.paths.log_dir)
            .into_iter()
            .flatten()
        {
            let path = entry.expect("log entry").path();
            log += &std::fs::read_to_string(path).unwrap_or_default();
        }
        log
    }
}

impl Chat {
    /// Bind ordinary agents.start conversations while their hosts wait for the next daemon.
    pub async fn delegated(&mut self, parent: &str, children: &[&str]) -> Client {
        self.terminate(PATIENCE).await;
        let parent = parent.to_owned();
        let children: Vec<_> = children.iter().map(|id| id.to_string()).collect();
        self.database().write(move |tx| {
            tx.execute("INSERT INTO agents_lines VALUES ('line',?1)", [children.len()])?;
            tx.execute(
                r#"INSERT INTO agents_delegation VALUES (?1,'line',1,1,'{"next":1,"pairs":[],"refused":null}')"#,
                [&parent],
            )?;
            for (i, id) in children.iter().enumerate() {
                tx.execute("INSERT INTO agents_children(parent,number,line,state,task,request,body)
                    VALUES (?1,?2,'line','bound',?3,?3,'{}')", (&parent, i+1, id))?;
                tx.execute("UPDATE agents_tasks SET body=json_set(body,'$.delegatedBy',?1)
                    WHERE id=?2", (&parent, id))?;
            }
            Ok(())
        }).await.expect("bind conversations");
        self.relaunch();
        self.daemon.client().await
    }

    /// Changes this daemon's database.
    pub async fn execute(&self, sql: &str) {
        let sql = sql.to_owned();
        self.database()
            .write(move |tx| tx.execute_batch(&sql))
            .await
            .expect("owned write");
    }

    fn database(&self) -> devbox_core::Db {
        let migrations: Vec<_> = devbox_projects::MIGRATIONS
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
        devbox_core::Db::open(
            &self.daemon.paths.db_path,
            &self.daemon.paths.backups_dir,
            env!("CARGO_PKG_VERSION"),
            &migrations,
        )
        .expect("owned DB")
    }

    /// Every text value of `sql` in this daemon's database.
    pub async fn query(&self, sql: &str) -> Vec<String> {
        let sql = sql.to_owned();
        self.database()
            .read(move |connection| {
                let mut statement = connection.prepare(&sql)?;
                statement.query_map([], |row| row.get(0))?.collect()
            })
            .await
            .expect("owned query")
    }

    /// The stored body of the only conversation.
    pub async fn record(&self) -> Value {
        let bodies = self.query("SELECT body FROM agents_chats").await;
        serde_json::from_str(&bodies[0]).expect("record")
    }

    /// The processes of this instance whose command line has `argument`.
    pub fn processes(&self, argument: &str) -> Vec<i32> {
        let mine = format!("DEVBOX_INSTANCE={}", self.daemon.instance);
        let parts = |pid: i32, file: &str| {
            let all = std::fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default();
            all.split(|byte| *byte == 0)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        };
        std::fs::read_dir("/proc")
            .expect("processes")
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .filter(|&pid| {
                parts(pid, "environ")
                    .iter()
                    .any(|var| var == mine.as_bytes())
                    && parts(pid, "cmdline")
                        .iter()
                        .any(|part| part == argument.as_bytes())
            })
            .collect()
    }

    pub fn hosts(&self) -> Vec<i32> {
        self.processes("agent-host")
    }

    /// The processes the tools of `synth` started apart, in their order.
    pub fn spawned(&self) -> Vec<i32> {
        let received = self.received();
        let pids = received.iter().filter_map(|line| line["spawned"].as_i64());
        pids.map(|pid| pid as i32).collect()
    }

    /// The scripted tools of `synth`, without the shells around them.
    pub fn tools(&self) -> Vec<i32> {
        let script = self.script.to_str().expect("path").to_owned();
        self.processes(&script)
    }

    /// Ends the daemon as systemd would and waits for it.
    pub async fn terminate(&mut self, within: Duration) {
        let mut child = self.daemon.child.take().expect("daemon");
        let pid = nix::unistd::Pid::from_raw(child.0.id() as i32);
        nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGTERM).expect("signal");
        let deadline = Instant::now() + within;
        while child.0.try_wait().expect("daemon").is_none() {
            assert!(Instant::now() < deadline, "the daemon does not end in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Has the daemon look for programs in the folder of the fakes and the system's alone: an
    /// installed tool may be on the `PATH` of this test.
    pub fn without_installed_tools(&mut self) {
        let user = self.daemon.home.path();
        let path = format!("{}:/usr/bin:/bin", user.join("bin").display());
        // The login shell that looks a tool up sets `PATH` anew.
        std::fs::write(user.join(".profile"), format!("PATH=\"{path}\"\n")).expect("profile");
        self.daemon.extra_env.push(("PATH".into(), path));
    }

    /// Puts a fake program ahead of the real ones for the daemon.
    pub fn fake(&mut self, name: &str, body: &str) {
        let bin = self.daemon.home.path().join("bin");
        std::fs::create_dir_all(&bin).expect("owned folder");
        devbox_test_support::write_executable(&bin.join(name), body);
        if !self.daemon.extra_env.iter().any(|(key, _)| key == "PATH") {
            let path = format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH"));
            self.daemon.extra_env.push(("PATH".into(), path));
        }
    }
}

pub fn received(script: &Path) -> Vec<Value> {
    let mut path = script.as_os_str().to_owned();
    path.push(".received.jsonl");
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn request(target: Value, profile: &str, prompt: &str) -> Value {
    json!({"requestId":uuid::Uuid::new_v4().simple().to_string(),"target":target,
        "title":"Chat","profile":profile,"prompt":prompt,"mode":"chat"})
}

pub async fn call(client: &Client, method: &str, params: Value) -> Value {
    let body = client.raw_call(method, params, None).await.expect(method);
    serde_json::from_str(&body).expect("JSON")
}

pub async fn start(client: &Client, request: Value) -> String {
    let task = call(client, "agents.start", request).await;
    task["id"].as_str().expect("id").to_owned()
}

pub async fn get(client: &Client, id: &str) -> Value {
    call(client, "agents.get", json!({"id":id})).await
}

/// Every item, oldest first. A page holds 1 MiB, so long answers come page by page.
pub async fn items(client: &Client, id: &str) -> Vec<Value> {
    let mut items: Vec<Value> = Vec::new();
    loop {
        let before = items.first().map(|item| item["position"].clone());
        let mut params = json!({"id":id});
        if let Some(before) = before {
            params["before"] = before;
        }
        let page = call(client, "agents.timeline", params).await;
        let older = page["items"].as_array().expect("items");
        if older.is_empty() {
            return items;
        }
        items.splice(0..0, older.iter().cloned());
    }
}

/// The task once `ready` holds.
pub async fn task_when(client: &Client, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let task = get(client, id).await;
        if ready(&task) {
            return task;
        }
        assert!(Instant::now() < deadline, "not in time: {task}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn state(client: &Client, id: &str, state: &str) -> Value {
    task_when(client, id, |task| task["state"] == state).await
}

/// The items once `ready` holds.
pub async fn items_when(client: &Client, id: &str, ready: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let items = items(client, id).await;
        if ready(&items) {
            return items;
        }
        assert!(Instant::now() < deadline, "not in time: {items:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The bodies of the items of a kind.
pub fn of_kind<'a>(items: &'a [Value], kind: &str) -> Vec<&'a Value> {
    items
        .iter()
        .map(|item| &item["body"])
        .filter(|body| body["kind"] == kind)
        .collect()
}

pub async fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < deadline, "{what} in time");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub fn event(kind: &str, value: Value) -> Value {
    json!({"event":{"type":kind,"value":value}})
}

pub fn accepted() -> Value {
    event("accepted", json!({"instruction":"$id"}))
}

pub fn turn_started() -> Value {
    event(
        "turnStarted",
        json!({"turn":"$turn","by":"user","quiet":false}),
    )
}

pub fn turn_ended() -> Value {
    event(
        "turnEnded",
        json!({"turn":"$turn","end":{"type":"completed"}}),
    )
}

pub fn on(line: &str, actions: Vec<Value>) -> Value {
    json!([{"on":line,"do":actions}])
}

pub async fn refused(client: &Client, method: &str, params: Value) -> (String, Value) {
    match client.raw_call(method, params, None).await {
        Err(ClientError::Rpc { code, detail, .. }) => (code, json!(detail)),
        other => panic!("{method} was not refused: {other:?}"),
    }
}

/// A project with the given files committed and its setup commands approved.
pub async fn project(chat: &Chat, client: &Client, files: &[(&str, &str)]) -> String {
    let repo = chat.daemon.git_repo("projects/app");
    for (name, body) in files {
        let path = Path::new(&repo).join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, body).expect("file");
        chat.daemon.git(Path::new(&repo), &["add", name]);
    }
    if !files.is_empty() {
        chat.daemon
            .git(Path::new(&repo), &["commit", "-qm", "files"]);
    }
    let id = chat.daemon.add_project(client, &repo).await;
    chat.daemon.approve_project(client, &id).await;
    id
}

/// The stored output of a preparation, without a line end.
pub fn output(preparation: &Value) -> &str {
    preparation["output"]["text"]
        .as_str()
        .expect("output")
        .trim_end()
}

pub fn in_worktree(project: &str) -> Value {
    request(
        json!({"kind":"worktree","projectId":project,"baseBranch":null,"branch":null}),
        "synth",
        "hi",
    )
}

pub fn open_line(received: &[Value]) -> &Value {
    received
        .iter()
        .find_map(|line| line.get("open"))
        .expect("open")
}

pub fn instructs(received: &[Value]) -> usize {
    received
        .iter()
        .filter(|line| line["command"]["type"] == "instruct")
        .count()
}

impl Chat {
    /// A conversation whose tool is open and was told nothing.
    pub async fn opened(&self, client: &Client) -> String {
        let id = self.start(client, "").await;
        task_when(client, &id, |task| task["chat"]["process"] == "on").await;
        id
    }

    /// The text of each instruction the tool was given, in their order.
    pub fn told(&self) -> Vec<String> {
        self.received()
            .iter()
            .map(|line| &line["command"])
            .filter(|command| command["type"] == "instruct" || command["type"] == "steer")
            .filter_map(|command| command["content"]["text"].as_str().map(str::to_owned))
            .collect()
    }

    /// `id:state` of the stored instructions, in their order.
    pub async fn rows(&self) -> Vec<String> {
        self.query("SELECT id||':'||state FROM agents_instructions ORDER BY place")
            .await
    }

    /// The rows once `ready` holds.
    pub async fn rows_when(&self, ready: impl Fn(&[String]) -> bool) -> Vec<String> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let rows = self.rows().await;
            if ready(&rows) {
                return rows;
            }
            assert!(Instant::now() < deadline, "not in time: {rows:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

pub fn text(text: &str) -> Value {
    json!({"type":"text","text":text})
}

/// The parameters of `agents.submit` in the first generation.
pub fn submission(id: &str, request: &str, content: Value, how: &str) -> Value {
    let how = match how.strip_prefix("steer:") {
        Some(turn) => json!({"type":"steer","turn":turn}),
        None => json!({"type":how}),
    };
    json!({"id":id,"requestId":request,"generation":1,"content":content,"how":how})
}

/// Submits `words` under a request number of the same name.
pub async fn submit(client: &Client, id: &str, words: &str, how: &str) -> Value {
    let params = submission(id, words, text(words), how);
    call(client, "agents.submit", params).await
}

pub async fn change(client: &Client, id: &str, change: Value) -> Value {
    let params = json!({"id":id,"generation":1,"change":change});
    call(client, "agents.queue", params).await
}

/// The events that make a turn of the instruction and keep it open until `gate` is there.
pub fn held_turn(gate: &Path) -> Vec<Value> {
    vec![accepted(), turn_started(), json!({"waitFor":gate})]
}

impl Chat {
    /// A daemon that ends itself at `point`, launched.
    pub fn faulted(point: &str) -> Self {
        let mut chat = Self::new();
        chat.daemon
            .extra_env
            .push(("DEVBOX_TEST_FAULT".into(), point.into()));
        chat.daemon.launch();
        chat
    }

    /// Waits until the daemon has ended by itself.
    pub async fn dies(&mut self) {
        let mut child = self.daemon.child.take().expect("daemon");
        let deadline = Instant::now() + PATIENCE;
        while child.0.try_wait().expect("daemon").is_none() {
            assert!(Instant::now() < deadline, "the daemon stops");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Launches again, without a fault.
    pub fn relaunch(&mut self) {
        self.daemon
            .extra_env
            .retain(|(key, _)| key != "DEVBOX_TEST_FAULT");
        self.daemon.launch();
    }
}

/// Accepts, opens a turn and holds it until `gate` is there, then answers and ends it `ends`
/// times.
pub fn held(gate: &Path, ends: usize) -> Value {
    let answer = json!({"key":"$turn-answer","turn":"$turn","open":false,
        "body":{"kind":"answer","text":"done","questions":[]}});
    let mut actions = held_turn(gate);
    actions.push(event("item", answer));
    actions.extend(std::iter::repeat_n(turn_ended(), ends));
    let done = gate.with_extension("done");
    actions.push(json!({"spawn":["touch", done]}));
    on("instruct", actions)
}

/// Until the record has an open turn.
pub async fn turn_open(chat: &Chat) {
    let deadline = Instant::now() + PATIENCE;
    while chat.record().await["turn"].is_null() {
        assert!(Instant::now() < deadline, "no turn in time");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub fn notices<'a>(items: &'a [Value], code: &str) -> Vec<&'a Value> {
    of_kind(items, "notice")
        .into_iter()
        .filter(|body| body["code"] == code)
        .collect()
}

/// `params` once the user has confirmed what `method` was refused for: with the `state` of that
/// refusal.
pub async fn confirmed(client: &Client, method: &str, mut params: Value) -> Value {
    let (code, detail) = refused(client, method, params.clone()).await;
    assert_eq!(code, "agents.work_running", "{method}: {detail}");
    params["stopRunning"] = json!(true);
    params["confirmed"] = detail["state"].clone();
    params
}

/// The parameters of an ending of the task as the user sees it now. With `stop_running` something
/// still runs, and the user has confirmed that it ends.
pub async fn ending(client: &Client, method: &str, id: &str, stop_running: bool) -> Value {
    let mut params = json!({"id":id,"stopRunning":false});
    if !matches!(method, "agents.close" | "agents.rebase") {
        let check = call(client, "agents.discard_check", json!({"id":id})).await;
        params["expect"] = json!({"headOid":check["headOid"],
            "unmergedCommits":check["unmergedCommits"],
            "discardFingerprint":check["fingerprint"]});
    }
    if matches!(method, "agents.merge" | "agents.pr") {
        let changes = call(client, "agents.changes", json!({"id":id})).await;
        params["expect"]["baseOid"] = changes["baseOid"].clone();
    }
    if method == "agents.merge" {
        params["strategy"] = json!("squash");
    }
    if stop_running {
        params = confirmed(client, method, params).await;
    }
    params
}

/// What an ending without a confirmation says still runs, without the `state` a yes to it names.
pub async fn still_runs(client: &Client, method: &str, id: &str) -> Value {
    let params = ending(client, method, id, false).await;
    let (code, mut detail) = refused(client, method, params).await;
    assert_eq!(code, "agents.work_running", "{method}: {detail}");
    let state = detail.as_object_mut().and_then(|it| it.remove("state"));
    assert!(state.is_some_and(|state| state.is_string()), "{method}");
    detail
}

/// Ends the task with `method`; `stop_running` as the user confirmed.
pub async fn ends(client: &Client, method: &str, id: &str, stop_running: bool) -> Value {
    let params = ending(client, method, id, stop_running).await;
    call(client, method, params).await
}
