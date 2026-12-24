//! The restart step: setup restarts the daemon unit only when its install changed, when the
//! unit is not running this install, or when asked to. A fake user manager answers every
//! `systemctl` call; `/proc` is either a fake root or the real entry of this test process.
use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::Duration;

const ENV: &[u8] = b"PATH=/usr/bin\0";
const SHOW: &str =
    "systemctl --user show --property=ActiveState,MainPID -- devbox@test-restart.service";
const SHOW_ALL: &str = "systemctl --user show --property=ActiveState,MainPID,UnitFileState,NeedDaemonReload -- devbox@test-restart.socket devbox@test-restart.service devbox-tmux@test-restart.service";
const RELOAD: &str = "systemctl --user daemon-reload";
const RESTART: &str = "systemctl --user restart devbox@test-restart.service";
const START: &str = "systemctl --user start devbox@test-restart.service";

struct FakeEnv(PathBuf);
impl devbox_core::paths::Env for FakeEnv {
    fn var(&self, key: &str) -> Option<String> {
        (key == "HOME").then(|| self.0.display().to_string())
    }
    fn uid(&self) -> u32 {
        12345
    }
}
/// The user manager as setup sees it: the captured login environment, the answer to
/// `systemctl show` (`None` fails the call) and the `/proc` root of the daemon's `exe` link.
struct Manager {
    env: &'static [u8],
    show: Option<String>,
    show_all: Option<String>,
    proc: PathBuf,
    calls: std::sync::Mutex<Vec<String>>,
    /// The calls made with their own limit; they are in `calls` too.
    long: std::sync::Mutex<Vec<(String, Duration)>>,
    fail: Option<&'static str>,
}
impl Manager {
    fn new(show: Option<String>) -> Self {
        Self {
            env: ENV,
            show,
            show_all: None,
            proc: "/proc".into(),
            calls: Default::default(),
            long: Default::default(),
            fail: None,
        }
    }
    fn with_all(show: Option<String>, show_all: Option<String>) -> Self {
        Self {
            show_all,
            ..Self::new(show)
        }
    }
}
impl Runner for Manager {
    async fn run(&self, cmd: &str, args: &[&str]) -> Result<Vec<u8>, String> {
        let call = format!("{cmd} {}", args.join(" "));
        self.calls.lock().expect("calls").push(call.clone());
        if self.fail == Some(call.as_str()) {
            return Err("fixture interruption".into());
        }
        match cmd {
            "bash" => Ok(self.env.to_vec()),
            _ if call == SHOW => self
                .show
                .clone()
                .map(String::into_bytes)
                .ok_or_else(|| "fixture failure".into()),
            _ if call == SHOW_ALL => self
                .show_all
                .clone()
                .map(String::into_bytes)
                .ok_or_else(|| "fixture failure".into()),
            _ => Ok(vec![]),
        }
    }
    async fn run_within(
        &self,
        cmd: &str,
        args: &[&str],
        limit: Duration,
    ) -> Result<Vec<u8>, String> {
        let call = format!("{cmd} {}", args.join(" "));
        self.long.lock().expect("long calls").push((call, limit));
        self.run(cmd, args).await
    }
    fn proc(&self) -> &Path {
        &self.proc
    }
}
/// `systemctl show` for an active unit whose main process is `pid`.
fn active(pid: u32) -> Option<String> {
    Some(format!("MainPID={pid}\nActiveState=active\n"))
}
/// `systemctl show` across socket, service, and tmux units when all three are ready.
fn all_ready(pid: u32) -> Option<String> {
    Some(format!(
        "MainPID=0\nActiveState=active\nUnitFileState=enabled\nNeedDaemonReload=no\n\n\
         MainPID={pid}\nActiveState=active\nUnitFileState=enabled\nNeedDaemonReload=no\n\n\
         MainPID=100\nActiveState=active\nUnitFileState=enabled\nNeedDaemonReload=no\n"
    ))
}
/// This test process stands in for a daemon that runs this very executable.
fn current() -> Manager {
    let pid = std::process::id();
    Manager::with_all(active(pid), all_ready(pid))
}
/// A fake `/proc` whose process 4242 runs `target`, linked the way the kernel shows it.
fn running(home: &Path, target: &Path) -> Manager {
    let root = home.join("proc");
    std::fs::create_dir_all(root.join("4242")).expect("owned fake proc");
    symlink(target, root.join("4242/exe")).expect("owned exe link");
    Manager {
        proc: root,
        ..Manager::new(active(4242))
    }
}
/// A first install in an owned HOME. Everything is new, so it restarts without asking.
async fn installed(home: &Path) -> devbox_core::Paths {
    let paths = devbox_core::Paths::resolve(
        devbox_core::Instance::parse("test-restart").expect("owned instance"),
        &FakeEnv(home.into()),
    )
    .expect("owned paths");
    let first = Manager::new(None);
    let report = install(&paths, &first, false).await;
    assert!(report.steps.iter().all(|step| step.ok), "{report:?}");
    let calls = first.calls.into_inner().expect("calls");
    assert_eq!(calls.last().map(String::as_str), Some(RESTART));
    paths
}
/// Installs again; returns the restart step and every call made.
async fn reinstall(
    paths: &devbox_core::Paths,
    manager: Manager,
    force: bool,
) -> (Step, Vec<String>) {
    let mut report = install(paths, &manager, force).await;
    assert_eq!(report.steps.len(), 5, "{report:?}");
    let step = report.steps.pop().expect("restart step");
    (step, manager.calls.into_inner().expect("calls"))
}
fn skipped(step: &Step) -> bool {
    step.id == "restart" && step.ok && step.message == "건너뜀(변경 없음)"
}
fn restarted(step: &Step, calls: &[String]) -> bool {
    step.id == "restart"
        && step.ok
        && step.message.is_empty()
        && calls.last().map(String::as_str) == Some(RESTART)
}
fn stamp(path: &Path) -> (u64, i64, i64) {
    let meta = std::fs::metadata(path).expect("owned file");
    (meta.ino(), meta.mtime(), meta.mtime_nsec())
}
fn asked(calls: &[String]) -> bool {
    calls.iter().any(|call| call == SHOW || call == SHOW_ALL)
}

#[tokio::test]
async fn unchanged_install_skips_reload_enable_and_restart_when_units_are_current() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let unit = paths.xdg_config_home.join("systemd/user/devbox@.service");
    let env = paths.instance_config_dir.join("env");
    let before = [stamp(&unit), stamp(&env)];
    let manager = current();
    let report = install(&paths, &manager, false).await;
    let calls = manager.calls.into_inner().expect("calls");
    assert_eq!(report.steps.len(), 5, "{report:?}");
    for id in ["reload", "enable", "restart"] {
        let step = report.steps.iter().find(|s| s.id == id).expect(id);
        assert!(step.ok && step.message == SKIPPED, "{step:?}");
    }
    // Single combined `systemctl show` proves all 3 units are enabled, active, and current.
    assert_eq!(calls, ["bash -lc env -0", SHOW_ALL]);
    // Identical files are left as they are.
    assert_eq!([stamp(&unit), stamp(&env)], before);
}

#[tokio::test]
async fn unchanged_install_falls_back_to_reload_and_enable_when_units_need_attention() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let pid = std::process::id();
    let ready = all_ready(pid).expect("ready output");
    for degraded in [
        None,
        Some(ready.replacen("NeedDaemonReload=no", "NeedDaemonReload=yes", 1)),
        Some(ready.replacen("UnitFileState=enabled", "UnitFileState=disabled", 1)),
        Some(ready.replacen(
            "MainPID=100\nActiveState=active",
            "MainPID=0\nActiveState=inactive",
            1,
        )),
    ] {
        let (step, calls) = reinstall(
            &paths,
            Manager::with_all(active(pid), degraded.clone()),
            false,
        )
        .await;
        assert!(skipped(&step), "{degraded:?} {step:?}");
        assert_eq!(
            calls[..3],
            ["bash -lc env -0", SHOW_ALL, RELOAD],
            "{degraded:?} {calls:?}"
        );
        assert!(
            calls[3].starts_with("systemctl --user enable --now "),
            "{degraded:?} {calls:?}"
        );
        assert_eq!(calls[4..], [SHOW], "{degraded:?} {calls:?}");
    }
}

#[tokio::test]
async fn changed_binary_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    // The daemon still runs the file an earlier install placed; setup runs from another one.
    let older = home.path().join("devbox-older");
    std::fs::write(&older, "older build").expect("owned binary");
    let (step, calls) = reinstall(&paths, running(home.path(), &older), false).await;
    assert!(asked(&calls), "{calls:?}");
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
}

#[tokio::test]
async fn deleted_or_replaced_daemon_binary_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    // The file the daemon started from was replaced at this same path: the kernel marks it.
    let mut deleted = std::env::current_exe()
        .expect("this executable")
        .into_os_string();
    deleted.push(" (deleted)");
    let (step, calls) = reinstall(&paths, running(home.path(), Path::new(&deleted)), false).await;
    assert!(asked(&calls), "{calls:?}");
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
}

#[tokio::test]
async fn unknown_main_pid_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    for show in [
        Some("MainPID=0\nActiveState=active\n"),
        Some("ActiveState=active\n"),
        Some("MainPID=abc\nActiveState=active\n"),
        Some(""),
        None,
    ] {
        let manager = Manager::new(show.map(str::to_owned));
        let (step, calls) = reinstall(&paths, manager, false).await;
        assert!(asked(&calls), "{show:?} {calls:?}");
        assert!(restarted(&step, &calls), "{show:?} {step:?}");
    }
    // A MainPID whose `/proc` entry cannot be read: gone, or not ours.
    let manager = Manager {
        proc: home.path().join("empty-proc"),
        ..Manager::new(active(4242))
    };
    let (step, calls) = reinstall(&paths, manager, false).await;
    assert!(asked(&calls), "{calls:?}");
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
}

#[tokio::test]
async fn inactive_daemon_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let pid = std::process::id();
    for show in [
        "MainPID=0\nActiveState=inactive\n".to_owned(),
        "MainPID=0\nActiveState=failed\n".to_owned(),
        // Only `active` is current, even with a main process that runs this executable.
        format!("MainPID={pid}\nActiveState=deactivating\n"),
    ] {
        let (step, calls) = reinstall(&paths, Manager::new(Some(show.clone())), false).await;
        assert!(asked(&calls), "{show:?} {calls:?}");
        assert!(restarted(&step, &calls), "{show:?} {step:?}");
    }
}

#[tokio::test]
async fn changed_unit_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let (step, _) = reinstall(&paths, current(), false).await;
    assert!(skipped(&step), "unchanged control: {step:?}");
    // A managed unit on disk differs from what setup writes now: it is rewritten and applied.
    let unit = paths.xdg_config_home.join("systemd/user/devbox@.service");
    let body = std::fs::read_to_string(&unit).expect("owned unit");
    std::fs::write(&unit, body.replace("RestartSec=1", "RestartSec=9")).expect("owned unit");
    let (step, calls) = reinstall(&paths, current(), false).await;
    assert_eq!(std::fs::read_to_string(&unit).expect("owned unit"), body);
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
    // daemon-reload loads the new unit first; the state is asked even for a known change.
    let index = |wanted: &str| calls.iter().position(|call| call == wanted).expect(wanted);
    assert!(index(RELOAD) < index(RESTART), "{calls:?}");
    assert!(asked(&calls), "{calls:?}");
}

#[tokio::test]
async fn changed_env_restarts() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let (step, _) = reinstall(&paths, current(), false).await;
    assert!(skipped(&step), "unchanged control: {step:?}");
    // The login shell now has another PATH: the env file changes and the daemon must read it.
    let manager = Manager {
        env: b"PATH=/opt/tool/bin:/usr/bin\0",
        ..current()
    };
    let (step, calls) = reinstall(&paths, manager, false).await;
    assert_eq!(
        std::fs::read_to_string(paths.instance_config_dir.join("env")).expect("owned env"),
        "PATH=\"/opt/tool/bin:/usr/bin\"\n"
    );
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
    assert!(asked(&calls), "{calls:?}");
}

#[tokio::test]
async fn forced_restart_restarts_even_when_nothing_changed() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let (step, _) = reinstall(&paths, current(), false).await;
    assert!(skipped(&step), "unchanged control: {step:?}");
    // [다시 설정] and [다시 시도] run `setup --restart`: the same current daemon is restarted.
    let (step, calls) = reinstall(&paths, current(), true).await;
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
    assert_eq!(calls[1], RELOAD);
    assert!(asked(&calls), "{calls:?}");
}

#[test]
fn publication_reports_whether_the_file_changed() {
    let temp = tempfile::tempdir().expect("owned directory");
    let file = temp.path().join("env");
    assert!(publish(&file, "PATH=\"/usr/bin\"\n", false).expect("first publication"));
    let before = stamp(&file);
    assert!(!publish(&file, "PATH=\"/usr/bin\"\n", false).expect("same body"));
    assert_eq!(stamp(&file), before, "an identical file is not rewritten");
    assert!(publish(&file, "PATH=\"/bin\"\n", false).expect("new body"));
    assert_eq!(
        std::fs::read_to_string(&file).expect("owned file"),
        "PATH=\"/bin\"\n"
    );
    // The same bytes in a file others can read are made private again, which is a change.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).expect("owned file");
    assert!(publish(&file, "PATH=\"/bin\"\n", false).expect("private again"));
    let mode = std::fs::metadata(&file)
        .expect("owned file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // A foreign file is still refused before any comparison, even with the same bytes.
    let foreign = temp.path().join("foreign.service");
    std::fs::write(&foreign, "PATH=\"/bin\"\n").expect("owned file");
    assert!(publish(&foreign, "PATH=\"/bin\"\n", true).is_err());
}

#[tokio::test]
async fn interrupted_install_retries_restart_even_if_all_files_and_units_now_match() {
    for failure in [RELOAD, RESTART] {
        let home = tempfile::tempdir().expect("owned home");
        let paths = installed(home.path()).await;
        let update = || Manager {
            env: b"PATH=/new/path:/usr/bin\0",
            ..current()
        };
        let failed = Manager {
            fail: Some(failure),
            ..update()
        };
        let report = install(&paths, &failed, false).await;
        assert!(!report.steps.last().expect("failed setup step").ok);
        let path = paths.instance_config_dir.join("env");
        let written = stamp(&path);
        let (step, calls) = reinstall(&paths, update(), false).await;
        assert_eq!(stamp(&path), written);
        assert!(restarted(&step, &calls), "{failure}: {calls:?}");
        let (step, _) = reinstall(&paths, update(), false).await;
        assert!(skipped(&step));
    }
}

#[tokio::test]
async fn first_install_starts_the_daemon_once_and_preserves_tmux() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = devbox_core::Paths::resolve(
        devbox_core::Instance::parse("test-restart").expect("owned setup instance"),
        &FakeEnv(home.path().into()),
    )
    .expect("owned setup paths");
    let manager = Manager::new(None);
    let report = install(&paths, &manager, false).await;
    assert!(report.steps.iter().all(|step| step.ok));
    let calls = manager.calls.into_inner().expect("recorded manager calls");
    let starts = calls
        .iter()
        .filter(|call| {
            call.contains("devbox@test-restart.service")
                && (call.contains("enable --now")
                    || call.contains(" start ")
                    || call.contains(" restart "))
        })
        .count();
    assert_eq!(starts, 1, "{calls:?}");
    assert!(
        calls
            .iter()
            .any(|call| call.contains(" start ")
                && call.contains("devbox-tmux@test-restart.service"))
    );
    assert!(
        !calls
            .iter()
            .any(|call| call.contains("restart devbox-tmux"))
    );
}

/// This test process stands in for a daemon of this install that is still starting.
fn activating() -> Manager {
    let pid = std::process::id();
    Manager::new(Some(format!("MainPID={pid}\nActiveState=activating\n")))
}
fn new_env(manager: Manager) -> Manager {
    Manager {
        env: b"PATH=/opt/tool/bin:/usr/bin\0",
        ..manager
    }
}

#[tokio::test]
async fn calls_that_start_the_daemon_wait_longer() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let limit = Duration::from_secs(100);
    let inactive = || Manager::new(Some("MainPID=0\nActiveState=inactive\n".into()));
    let enable_now = "systemctl --user enable --now devbox@test-restart.socket \
                      devbox@test-restart.service devbox-tmux@test-restart.service";
    for (manager, expected) in [
        (inactive(), vec![enable_now, RESTART]),
        (activating(), vec![enable_now, START]),
    ] {
        let report = install(&paths, &manager, false).await;
        assert!(report.steps.iter().all(|step| step.ok), "{report:?}");
        let long = manager.long.into_inner().expect("long calls");
        let expected: Vec<_> = expected
            .into_iter()
            .map(|call| (call.to_owned(), limit))
            .collect();
        assert_eq!(long, expected);
    }
}

#[tokio::test]
async fn an_activating_daemon_of_this_install_is_not_restarted() {
    let home = tempfile::tempdir().expect("owned home");
    let paths = installed(home.path()).await;
    let of = |calls: &[String], wanted: &str| calls.iter().filter(|c| *c == wanted).count();

    // Forced, nothing changed: setup only waits for the start that is under way.
    let (step, calls) = reinstall(&paths, activating(), true).await;
    assert!(step.ok, "{step:?}");
    assert_eq!(
        (of(&calls, START), of(&calls, RESTART)),
        (1, 0),
        "{calls:?}"
    );

    // The environment changed: wait first, then restart once so the daemon reads it.
    let (step, calls) = reinstall(&paths, new_env(activating()), false).await;
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");
    assert_eq!(
        (of(&calls, START), of(&calls, RESTART)),
        (1, 1),
        "{calls:?}"
    );
    assert_eq!(calls[calls.len() - 2], START, "{calls:?}");

    // The wait fails (the login environment is the first one again, so it changed): nothing
    // is restarted and the change stays for the next setup.
    let failing = Manager {
        fail: Some(START),
        ..activating()
    };
    let (step, calls) = reinstall(&paths, failing, false).await;
    assert!(!step.ok, "{step:?}");
    assert_eq!(of(&calls, RESTART), 0, "{calls:?}");
    let (step, calls) = reinstall(&paths, current(), false).await;
    assert!(restarted(&step, &calls), "{step:?} {calls:?}");

    // Starting from another file, or without a main process, is not this install's start.
    let older = home.path().join("devbox-older");
    std::fs::write(&older, "older build").expect("owned binary");
    let other = Manager {
        show: Some("MainPID=4242\nActiveState=activating\n".into()),
        ..running(home.path(), &older)
    };
    let none = Manager::new(Some("MainPID=0\nActiveState=activating\n".into()));
    for manager in [other, none] {
        let (step, calls) = reinstall(&paths, manager, false).await;
        assert!(restarted(&step, &calls), "{step:?} {calls:?}");
        assert_eq!(of(&calls, START), 0, "{calls:?}");
    }
}
