//! The gate's turns, and `only` checks through it. Every shell, tool and environment read here is
//! a fake: nothing starts the user's shell or an installed tool, or reads the saved environment.
use super::*;
use crate::doctor::OsProbe;
use devbox_agents::command_path::{LookupCache, ShellAnswer, ShellProbe};
use devbox_protocol::system::{SignIn, ToolResult};
use futures::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, atomic::AtomicUsize},
    time::Duration,
};
use tokio::{sync::Semaphore, task::JoinHandle};

type Checked = JoinHandle<Result<DoctorReport, Fail<SystemError>>>;
type Refreshed = JoinHandle<Result<RefreshEnvResult, Fail<SystemError>>>;

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    waited.await.unwrap_or_else(|_| panic!("never: {what}"));
}

async fn soon<T>(handle: JoinHandle<T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), handle)
        .await
        .expect("answered")
        .expect("caller task")
}

/// The user's shell as both jobs see it: who is reading it, and a hold on each read.
struct Held {
    active: AtomicUsize,
    most: AtomicUsize,
    log: Mutex<Vec<&'static str>>,
    release: Semaphore,
}
impl Held {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            active: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            log: Mutex::default(),
            release: Semaphore::new(0),
        })
    }
    async fn read(&self, who: &'static str) {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        self.log.lock().expect("owned log").push(who);
        self.release.acquire().await.expect("open hold").forget();
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
    fn count(&self, who: &str) -> usize {
        let log = self.log.lock().expect("owned log");
        log.iter().filter(|name| **name == who).count()
    }
    async fn started(&self, who: &'static str, times: usize) {
        until(who, || self.count(who) == times).await;
    }
    fn release(&self) {
        self.release.add_permits(1);
    }
}

/// What the next environment read ends with.
type Ends = Arc<Mutex<Result<bool, ()>>>;

/// A gate whose checks and environment reads only hold `shell`. A check asked for `boom`
/// panics once it is released.
fn held_gate(shell: &Arc<Held>, ends: &Ends, shutdown: &CancellationToken) -> Arc<DoctorGate> {
    let (checking, reading, ends) = (shell.clone(), shell.clone(), ends.clone());
    Arc::new(DoctorGate::new(
        move |only| {
            let who = if only.is_some() { "only" } else { "full" };
            tokio::runtime::Handle::current().block_on(checking.read(who));
            assert!(
                !only.is_some_and(|ids| ids == ["boom"]),
                "owned check panic"
            );
            Vec::new()
        },
        move || {
            let (shell, ends) = (reading.clone(), ends.clone());
            async move {
                shell.read("env").await;
                *ends.lock().expect("owned result")
            }
        },
        shutdown,
    ))
}

/// Starts a call and waits for it to be at the gate, so calls arrive in the written order.
async fn check(gate: &Arc<DoctorGate>, only: Option<&[&str]>) -> Checked {
    let before = gate.arrivals();
    let (caller, only) = (gate.clone(), ids(only));
    let call = tokio::spawn(async move { caller.check(only).await });
    until("check at the gate", || gate.arrivals() > before).await;
    call
}
async fn refresh(gate: &Arc<DoctorGate>) -> Refreshed {
    let before = gate.arrivals();
    let caller = gate.clone();
    let call = tokio::spawn(async move { caller.refresh().await });
    until("refresh at the gate", || gate.arrivals() > before).await;
    call
}
fn ids(only: Option<&[&str]>) -> Option<Vec<String>> {
    only.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect())
}
fn restarting_error<T>(result: &Result<T, Fail<SystemError>>) -> bool {
    matches!(result, Err(Fail::Domain(SystemError::DaemonRestarting)))
}
fn restarting(result: Result<RefreshEnvResult, Fail<SystemError>>) -> bool {
    result.expect("environment answer").restarting
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_check_and_a_refresh_never_read_the_shell_together() {
    for check_first in [true, false] {
        let (shell, ends) = (Held::new(), Ends::new(Mutex::new(Ok(false))));
        let gate = held_gate(&shell, &ends, &CancellationToken::new());
        let (checked, refreshed) = if check_first {
            let checked = check(&gate, None).await;
            (checked, refresh(&gate).await)
        } else {
            let refreshed = refresh(&gate).await;
            (check(&gate, None).await, refreshed)
        };
        let (first, second) = if check_first {
            ("full", "env")
        } else {
            ("env", "full")
        };
        shell.started(first, 1).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(shell.count(second), 0, "the second waits for the first");
        shell.release();
        shell.started(second, 1).await;
        shell.release();
        soon(checked).await.expect("check");
        assert!(!restarting(soon(refreshed).await));
        assert_eq!(shell.most.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_starts_once_a_restart_is_scheduled() {
    let (shell, ends) = (Held::new(), Ends::new(Mutex::new(Ok(true))));
    let shutdown = CancellationToken::new();
    let gate = held_gate(&shell, &ends, &shutdown);
    let running = check(&gate, Some(&["tool.git"])).await;
    shell.started("only", 1).await;
    let first = refresh(&gate).await;
    let full = check(&gate, None).await;
    let only = check(&gate, Some(&["tool.gh"])).await;
    let second = refresh(&gate).await;
    shell.release();
    soon(running).await.expect("running check");
    shell.started("env", 1).await;
    shell.release();
    assert!(restarting(soon(first).await));
    assert!(restarting_error(&soon(full).await));
    assert!(restarting_error(&soon(only).await));
    assert!(restarting(soon(second).await));
    assert!(restarting_error(&soon(check(&gate, None).await).await));
    assert!(restarting(soon(refresh(&gate).await).await));
    // The daemon stopping afterwards does not turn the answer into an error.
    shutdown.cancel();
    assert!(restarting(soon(refresh(&gate).await).await));
    assert_eq!(
        (shell.count("full"), shell.count("only"), shell.count("env")),
        (0, 1, 1)
    );

    // Nothing restarts: what waited runs, once, in the environment as it is.
    for end in [Ok(false), Err(())] {
        let (shell, ends) = (Held::new(), Ends::new(Mutex::new(end)));
        let gate = held_gate(&shell, &ends, &CancellationToken::new());
        let read = refresh(&gate).await;
        shell.started("env", 1).await;
        let full = check(&gate, None).await;
        shell.release();
        let read = soon(read).await;
        match end {
            Ok(_) => assert!(!restarting(read)),
            Err(()) => assert!(matches!(
                read,
                Err(Fail::Domain(SystemError::EnvRefreshFailed))
            )),
        }
        shell.started("full", 1).await;
        shell.release();
        soon(full).await.expect("waiting check");
        assert_eq!(shell.count("full"), 1);
    }

    // A check that panics gives its turn up.
    let (shell, ends) = (Held::new(), Ends::new(Mutex::new(Ok(false))));
    let gate = held_gate(&shell, &ends, &CancellationToken::new());
    let broken = check(&gate, Some(&["boom"])).await;
    shell.started("only", 1).await;
    let next = check(&gate, None).await;
    shell.release();
    assert!(matches!(soon(broken).await, Err(Fail::Internal(_))));
    shell.started("full", 1).await;
    let joined = check(&gate, None).await;
    shell.release();
    soon(next).await.expect("the next turn");
    soon(joined).await.expect("joined");

    // A plain stop lets every waiting call go at once, while the running job still runs.
    let (shell, ends) = (Held::new(), Ends::new(Mutex::new(Ok(false))));
    let shutdown = CancellationToken::new();
    let gate = held_gate(&shell, &ends, &shutdown);
    let running = check(&gate, Some(&["tool.git"])).await;
    shell.started("only", 1).await;
    let full = check(&gate, None).await;
    let only = check(&gate, Some(&["tool.gh"])).await;
    let read = refresh(&gate).await;
    shutdown.cancel();
    assert!(restarting_error(&soon(full).await));
    assert!(restarting_error(&soon(only).await));
    assert!(restarting_error(&soon(read).await));
    assert!(restarting_error(&soon(refresh(&gate).await).await));
    shell.release();
    soon(running).await.expect("running check");
    assert_eq!((shell.count("full"), shell.count("env")), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_windows_share_one_full_check() {
    let (shell, ends) = (Held::new(), Ends::new(Mutex::new(Ok(false))));
    let gate = held_gate(&shell, &ends, &CancellationToken::new());
    let first = check(&gate, None).await;
    let second = check(&gate, None).await;
    shell.started("full", 1).await;
    shell.release();
    soon(first).await.expect("first window");
    soon(second).await.expect("second window");
    assert_eq!(shell.count("full"), 1);
    // A finished check is not reused.
    let third = check(&gate, None).await;
    shell.started("full", 2).await;
    shell.release();
    soon(third).await.expect("a later check");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_refreshes_restart_the_daemon_once() {
    let shell = Held::new();
    let runtime = crate::system::Runtime::new(true);
    let (reading, restart) = (shell.clone(), runtime.clone());
    let gate = Arc::new(DoctorGate::new(
        |_| Vec::new(),
        move || {
            let (shell, restart) = (reading.clone(), restart.clone());
            async move {
                shell.read("env").await;
                Ok(restart.schedule_restart())
            }
        },
        &runtime.shutdown,
    ));
    let first = refresh(&gate).await;
    let second = refresh(&gate).await;
    shell.started("env", 1).await;
    shell.release();
    assert!(restarting(soon(first).await));
    assert!(restarting(soon(second).await));
    assert_eq!(shell.count("env"), 1);
    assert!(runtime.restart_requested());
}

/// Fake programs in an owned folder `a`, the daemon's `PATH`, and a fake shell that finds what
/// is in it. Every program started writes its name and arguments to `calls`.
struct Pc {
    root: tempfile::TempDir,
    asked: Arc<Mutex<Vec<Vec<String>>>>,
    cache: Arc<LookupCache>,
}
struct Finds {
    bin: PathBuf,
    asked: Arc<Mutex<Vec<Vec<String>>>>,
}
impl ShellProbe for Finds {
    fn command_v<'a>(&'a self, program: &'a str) -> BoxFuture<'a, ShellAnswer> {
        let path = self.bin.join(program);
        let found = path.exists().then_some(path);
        Box::pin(async move { ShellAnswer::Answered(found) })
    }
    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        self.asked
            .lock()
            .expect("owned log")
            .push(programs.iter().map(|p| (*p).to_owned()).collect());
        Box::pin(futures::future::join_all(
            programs.iter().map(|program| self.command_v(program)),
        ))
    }
}
impl Pc {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("owned fixture");
        std::fs::create_dir(root.path().join("a")).expect("owned fixture");
        Self {
            root,
            asked: Arc::default(),
            cache: Arc::new(LookupCache::new()),
        }
    }
    fn bin(&self) -> PathBuf {
        self.root.path().join("a")
    }
    /// A fake program that logs how it was called, then runs `body`.
    fn tool(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin().join(name);
        let calls = self.root.path().join("calls");
        devbox_test_support::write_executable(
            &path,
            &format!(
                "#!/bin/sh\necho \"{name} $*\" >> '{}'\n{body}\n",
                calls.display()
            ),
        );
        path
    }
    fn calls(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.root.path().join("calls")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
    fn forget_calls(&self) {
        let _ = std::fs::remove_file(self.root.path().join("calls"));
        self.asked.lock().expect("owned log").clear();
    }
    fn asked(&self) -> Vec<Vec<String>> {
        self.asked.lock().expect("owned log").clone()
    }
    /// A gate whose checks are the daemon's own, looking at this fixture.
    fn gate(&self) -> Arc<DoctorGate> {
        let (bin, asked, cache) = (self.bin(), self.asked.clone(), self.cache.clone());
        let env_file = self.root.path().join("env");
        let hook = self.root.path().join("unused-hook");
        Arc::new(DoctorGate::new(
            move |only| {
                let mut probe = OsProbe::new(env_file.clone(), hook.clone());
                probe.vars = vec![("PATH".into(), bin.display().to_string())];
                probe.shell = Arc::new(Finds {
                    bin: bin.clone(),
                    asked: asked.clone(),
                });
                probe.lookups = cache.clone();
                rows(&probe, only)
            },
            || async { Ok(false) },
            &CancellationToken::new(),
        ))
    }
}
async fn only(gate: &DoctorGate, wanted: &[&str]) -> Vec<Check> {
    gate.check(ids(Some(wanted))).await.expect("check").checks
}
fn sign_in(checks: &[Check], id: &str) -> Option<SignIn> {
    let row = checks.iter().find(|c| c.id == id).expect("listed row");
    row.tool.as_ref().expect("tool column").sign_in
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_tool_is_checked_alone() {
    let pc = Pc::new();
    pc.tool("git", "echo 'git version 2.43.0'");
    pc.tool(
        "gh",
        "case \"$*\" in\n--version) echo 'gh version 2.60.0';;\n*--help) echo '  -n, --no-refresh';;\nesac",
    );
    for name in [
        "claude",
        "docker",
        "systemctl",
        "loginctl",
        "tmux",
        "cargo",
        "rustc",
        "node",
    ] {
        pc.tool(name, "echo 1.0.0");
    }
    let gate = pc.gate();
    let git = only(&gate, &["tool.git"]).await;
    assert_eq!(git.len(), 1);
    assert_eq!(git[0].id, "tool.git");
    assert_eq!(git[0].tool.as_ref().map(|t| t.result), Some(ToolResult::Ok));
    assert_eq!(pc.calls(), ["git --version"]);
    assert_eq!(pc.asked(), [["git"]]);

    pc.forget_calls();
    let gh = only(&gate, &["tool.gh"]).await;
    assert_eq!(gh.len(), 1);
    assert_eq!(sign_in(&gh, "tool.gh"), Some(SignIn::NotChecked));
    assert_eq!(pc.calls(), ["gh --version"]);

    pc.forget_calls();
    let gh = only(&gate, &["tool.gh", "auth.gh"]).await;
    let listed: Vec<_> = gh.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(listed, ["tool.gh", "auth.gh"]);
    assert_eq!(sign_in(&gh, "tool.gh"), Some(SignIn::SignedIn));

    pc.forget_calls();
    assert!(only(&gate, &["tool.none"]).await.is_empty());
    assert!(only(&gate, &[]).await.is_empty());
    assert!(pc.calls().is_empty());
    assert!(pc.asked().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_install_is_seen_without_a_restart() {
    let pc = Pc::new();
    let gate = pc.gate();
    let shell = Finds {
        bin: pc.bin(),
        asked: Arc::default(),
    };
    let path = pc.bin().into_os_string();
    only(&gate, &["tool.claude"]).await;
    // What a task start asks: the shared cache, with the daemon's `PATH`.
    assert_eq!(pc.cache.resolve("claude", &path, &shell).await, None);
    let claude = pc.tool("claude", "echo 2.1.300");
    assert_eq!(pc.cache.resolve("claude", &path, &shell).await, None);
    only(&gate, &["tool.claude"]).await;
    let next = pc.cache.resolve("claude", &path, &shell).await;
    assert_eq!(next.map(|found| found.program), Some(claude));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn checking_starts_no_server_and_asks_no_model() {
    let pc = Pc::new();
    let harnesses = ["claude", "codex", "opencode", "pi", "agy"];
    for name in harnesses {
        pc.tool(name, "echo 9.9.9");
    }
    let wanted: Vec<String> = harnesses
        .iter()
        .flat_map(|name| ["tool", "hook"].map(|row| format!("{row}.{name}")))
        .collect();
    let report = pc.gate().check(Some(wanted)).await.expect("check");
    assert_eq!(
        report
            .checks
            .iter()
            .filter(|c| c.id.starts_with("tool."))
            .count(),
        5
    );
    let mut calls = pc.calls();
    calls.sort();
    let mut expected: Vec<_> = harnesses.map(|n| format!("{n} --version")).to_vec();
    expected.sort();
    assert_eq!(calls, expected);
}

#[path = "gate_serve_tests.rs"]
mod serve;
