use super::*;
use devbox_protocol::system::{
    Check, SignIn, Status, ToolCheck, ToolPlace, ToolResult, ToolShell, UnknownReason,
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn at(path: &str) -> ToolPlace {
    ToolPlace::Found { path: path.into() }
}

/// Every tool is where `places` says, or on the service `PATH` alone.
#[derive(Default)]
struct Fake {
    places: Vec<(&'static str, ToolPlace, ToolPlace)>,
    tmux: Option<&'static str>,
    package: Option<&'static str>,
    lookups: AtomicUsize,
    docker_found: bool,
    /// What `look_only` named; like the daemon's probe, nothing else is found after it.
    only: std::sync::Mutex<Option<Vec<String>>>,
}
impl Probe for Fake {
    fn look_only(&self, programs: &[&str]) {
        *self.only.lock().expect("owned log") =
            Some(programs.iter().map(|p| (*p).to_owned()).collect());
    }
    fn pid1(&self) -> Probed<String> {
        Ok("systemd".into())
    }
    fn user_manager_available(&self) -> Probed<bool> {
        Ok(true)
    }
    fn linger(&self) -> Probed<String> {
        Ok("Linger=yes".into())
    }
    fn tmux_version(&self) -> Probed<Option<String>> {
        Ok(Some(self.tmux.unwrap_or("tmux 3.3a").into()))
    }
    fn tmux_package_version(&self) -> Option<String> {
        self.package.map(Into::into)
    }
    fn inotify_instances(&self) -> Probed<String> {
        Ok("1024".into())
    }
    fn env_path_valid(&self) -> Probed<bool> {
        Ok(true)
    }
    fn which(&self, _: &str, _: &str) -> Probed<bool> {
        Ok(true)
    }
    fn daemon_path(&self) -> String {
        "/fixture/bin".into()
    }
    fn hook_executable(&self) -> Probed<bool> {
        Ok(true)
    }
    fn rust_versions(&self) -> Probed<RustVersions> {
        Ok(RustVersions {
            cargo: Some("cargo 1.90.0".into()),
            rustc: Some("rustc 1.90.1".into()),
        })
    }
    fn tool_lookup(&self, program: &str, _: &str) -> Probed<ToolLookup> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        let only = self.only.lock().expect("owned log");
        if only
            .as_ref()
            .is_some_and(|only| !only.iter().any(|p| p == program))
        {
            return Err(ProbeIssue::Unavailable);
        }
        if program == "docker" && !self.docker_found {
            return Err(ProbeIssue::Timeout);
        }
        let (login, interactive) = self
            .places
            .iter()
            .find(|(name, ..)| *name == program)
            .map_or_else(
                || (at("/fixture/bin/tool"), at("/fixture/bin/tool")),
                |(_, login, interactive)| (login.clone(), interactive.clone()),
            );
        Ok(ToolLookup {
            cached: false,
            login,
            interactive,
            version: Some("v22.1.0 fixture-private".into()),
        })
    }
}
fn tool<'a>(checks: &'a [Check], id: &str) -> &'a ToolCheck {
    checks
        .iter()
        .find(|c| c.id == id)
        .and_then(|c| c.tool.as_ref())
        .unwrap_or_else(|| panic!("no tool column on {id}"))
}

#[test]
fn each_row_takes_the_first_result_that_fits() {
    let all = checks(&Fake {
        places: vec![
            ("gh", ToolPlace::Missing, ToolPlace::Missing),
            ("rustc", at("/fixture/bin/rustc"), ToolPlace::NoAnswer),
            ("cargo", ToolPlace::Missing, ToolPlace::NoAnswer),
        ],
        tmux: Some("tmux 3.1c"),
        ..Fake::default()
    });
    let node = tool(&all, "tool.node");
    assert_eq!(node.result, ToolResult::Ok);
    assert_eq!(node.version.as_deref(), Some("22.1.0"));
    assert_eq!(node.runs, Some(ToolShell::Login));
    let pnpm = tool(&all, "tool.pnpm");
    assert_eq!((pnpm.result, pnpm.version.as_ref()), (ToolResult::Ok, None));
    assert_eq!(tool(&all, "tool.gh").result, ToolResult::Missing);
    let rust = tool(&all, "tool.rust");
    assert_eq!(rust.reason, Some(UnknownReason::ShellNoAnswer));
    let tmux = tool(&all, "tool.tmux");
    assert_eq!(tmux.result, ToolResult::Old);
    assert_eq!(tmux.needs.as_deref(), Some("3.2"));
    assert_eq!(tmux.version.as_deref(), Some("3.1c"));
    // A lookup that failed says nothing about the tool.
    let docker = tool(&all, "tool.docker");
    assert_eq!(docker.result, ToolResult::Unknown);
    assert_eq!(docker.reason, Some(UnknownReason::NotChecked));
    assert_eq!(docker.login, ToolPlace::NotAsked);

    let affected = checks(&Fake {
        tmux: Some("tmux 3.6a"),
        package: Some("3.6a-2ubuntu0.1"),
        ..Fake::default()
    });
    assert_eq!(tool(&affected, "tool.tmux").result, ToolResult::Problem);
    let rust = tool(&affected, "tool.rust");
    assert_eq!(rust.version.as_deref(), Some("1.90.1"));
}

/// What these rows said before each got its column, written out from that code.
#[test]
fn the_text_rows_are_unchanged() {
    const FAILED: &str = "확인하지 못함: 읽기 또는 명령 실행에 실패했습니다";
    const REREAD: &str = "설치했다면 셸 환경 다시 읽기";
    const LOGIN: &str =
        "CLI에서 로그인 상태를 확인하세요. 키링·환경 변수 인증은 파일 존재만으로 판단하지 않습니다";
    const HOOK: &str = "devbox가 작업마다 연결합니다";
    use Status::{Ok as Fine, Warn};
    let rows = |checks: &[Check]| -> Vec<_> {
        checks
            .iter()
            .map(|c| (c.id.clone(), c.status, c.message.clone(), c.fix.clone()))
            .collect()
    };
    let expected: Vec<(String, Status, String, Option<String>)> = [
        ("systemd", Fine, "systemd가 켜져 있습니다", None),
        (
            "linger",
            Fine,
            "linger가 켜져 있습니다(사용자 관리자 유지용 보험이며 WSL 종료를 막지는 않습니다)",
            None,
        ),
        ("tool.tmux", Fine, "tmux 3.2 이상을 사용할 수 있습니다", None),
        ("inotify", Fine, "max_user_instances=1024", None),
        ("env", Fine, "사용자 환경을 잡아 두었습니다", None),
        ("tool.git", Fine, "git 사용 가능", None),
        ("tool.claude", Warn, FAILED, Some(REREAD)),
        ("tool.codex", Warn, FAILED, Some(REREAD)),
        ("tool.opencode", Warn, FAILED, Some(REREAD)),
        ("tool.pi", Warn, FAILED, Some(REREAD)),
        ("tool.agy", Warn, FAILED, Some(REREAD)),
        ("tool.omp", Warn, FAILED, Some(REREAD)),
        ("tool.gh", Fine, "gh 사용 가능", None),
        ("tool.node", Fine, "node 사용 가능", None),
        ("tool.pnpm", Fine, "pnpm 사용 가능", None),
        ("hook.binary", Fine, "상태 알림 실행 파일 사용 가능", None),
        (
            "wsl.idle",
            Warn,
            FAILED,
            Some(
                "앱 연결을 유지하세요. 선택적으로 Windows .wslconfig의 [general] instanceIdleTimeout=-1을 검토하세요(자동 변경 안 함)",
            ),
        ),
        ("tool.rust", Fine, "cargo 1.90.0 · rustc 1.90.1", None),
        (
            "tool.docker",
            Warn,
            FAILED,
            Some("Docker Desktop 설치·실행 상태와 이 배포판의 WSL 연동을 확인하세요"),
        ),
        (
            "auth.gh",
            Warn,
            FAILED,
            Some("gh auth login으로 로그인 상태를 확인하세요"),
        ),
        ("auth.claude", Warn, FAILED, Some(LOGIN)),
        ("hook.claude", Fine, HOOK, None),
        ("auth.codex", Warn, FAILED, Some(LOGIN)),
        ("hook.codex", Fine, HOOK, None),
    ]
    .into_iter()
    .map(|(id, status, message, fix)| (id.into(), status, message.into(), fix.map(Into::into)))
    .collect();
    let described = Fake::default();
    let full = checks(&described);
    assert_eq!(rows(&full), expected);
    for check in &full {
        assert_eq!(
            check.tool.is_some(),
            check.id.starts_with("tool."),
            "{}",
            check.id
        );
        let sign_in = check.tool.as_ref().and_then(|tool| tool.sign_in);
        // This probe cannot ask about any sign-in.
        let asked = ["tool.gh", "tool.claude", "tool.codex"].contains(&check.id.as_str());
        assert_eq!(sign_in, asked.then_some(SignIn::NotChecked), "{}", check.id);
    }
    let asked = described.lookups.load(Ordering::SeqCst);
    for scope in [Scope::Startup, Scope::Launch] {
        assert!(
            checks_for(&described, scope)
                .iter()
                .all(|c| c.tool.is_none())
        );
    }
    assert_eq!(described.lookups.load(Ordering::SeqCst), asked);
}

#[test]
fn each_row_checked_alone_is_the_row_of_the_whole_check() {
    let fake = || Fake {
        docker_found: true,
        tmux: Some("tmux 3.6a"),
        ..Fake::default()
    };
    let json = |check: &Check| serde_json::to_value(check).expect("row");
    let all = checks(&fake());
    assert!(all.iter().any(|check| check.id == "tool.docker"));
    for row in &all {
        let alone = crate::doctor::checks_only(&fake(), std::slice::from_ref(&row.id));
        assert_eq!(
            alone.iter().map(json).collect::<Vec<_>>(),
            [json(row)],
            "{}",
            row.id
        );
    }
}
