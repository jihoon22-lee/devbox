//! The `tool.*` rows of a whole check, made by [`OsProbe`] from fake programs in an owned folder
//! and a fake shell. Nothing here starts the user's shell or an installed tool.
use super::*;
use devbox_agents::command_path::ShellAnswer;
use devbox_protocol::system::{Check, SignIn, ToolPlace, ToolResult, ToolShell, UnknownReason};
use devbox_tools::doctor::{
    AgentAuth, AgentCommand, AgentTool, DockerProbe, Probed, RustVersions, ToolLookup,
};
use futures::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// The interactive shell: what it finds, or no answer at all. It keeps what each start was asked.
#[derive(Default)]
struct Shell {
    silent: bool,
    finds: Vec<(&'static str, PathBuf)>,
    started: Mutex<Vec<Vec<String>>>,
}
impl ShellProbe for Shell {
    fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
        panic!("one shell answers for every program")
    }
    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        self.started
            .lock()
            .expect("owned log")
            .push(programs.iter().map(|p| (*p).to_owned()).collect());
        let answers = programs
            .iter()
            .map(|program| {
                if self.silent {
                    return ShellAnswer::NoAnswer;
                }
                let found = self.finds.iter().find(|(name, _)| name == program);
                ShellAnswer::Answered(found.map(|(_, path)| path.clone()))
            })
            .collect();
        Box::pin(async move { answers })
    }
}

/// [`OsProbe`] for everything about tools; the rest of the PC and the sign-in files are fixed.
struct Rows {
    os: OsProbe,
    /// Whether an agent's sign-in file is there.
    file: bool,
    auth_asked: Mutex<Vec<&'static str>>,
}
impl Probe for Rows {
    fn pid1(&self) -> Probed<String> {
        Ok("systemd".into())
    }
    fn user_manager_available(&self) -> Probed<bool> {
        Ok(true)
    }
    fn linger(&self) -> Probed<String> {
        Ok("Linger=yes".into())
    }
    fn inotify_instances(&self) -> Probed<String> {
        Ok("1024".into())
    }
    fn env_path_valid(&self) -> Probed<bool> {
        Ok(true)
    }
    fn hook_executable(&self) -> Probed<bool> {
        Ok(true)
    }
    fn tmux_version(&self) -> Probed<Option<String>> {
        self.os.tmux_version()
    }
    fn which(&self, tool: &str, path: &str) -> Probed<bool> {
        self.os.which(tool, path)
    }
    fn daemon_path(&self) -> String {
        self.os.daemon_path()
    }
    fn rust_versions(&self) -> Probed<RustVersions> {
        self.os.rust_versions()
    }
    fn docker(&self) -> Probed<DockerProbe> {
        self.os.docker()
    }
    fn gh_authenticated(&self) -> Probed<bool> {
        self.os.gh_authenticated()
    }
    fn agent_auth(&self, agent: AgentTool) -> Probed<AgentAuth> {
        self.auth_asked
            .lock()
            .expect("owned log")
            .push(agent.binary());
        Ok(AgentAuth {
            version: None,
            file_present: self.file,
        })
    }
    fn agent_command(&self, agent: AgentTool, path: &str) -> Probed<Option<AgentCommand>> {
        self.os.agent_command(agent, path)
    }
    fn tool_lookup(&self, program: &str, path: &str) -> Probed<ToolLookup> {
        self.os.tool_lookup(program, path)
    }
}

struct Fixture {
    root: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("owned fixture");
        std::fs::create_dir(root.path().join("a")).expect("owned fixture");
        Self { root }
    }
    /// A fake program in folder `dir`; `a` is the daemon's `PATH`.
    fn tool(&self, dir: &str, name: &str, body: &str) -> PathBuf {
        let dir = self.root.path().join(dir);
        std::fs::create_dir_all(&dir).expect("owned fixture folder");
        let path = dir.join(name);
        devbox_test_support::write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
        path
    }
    fn says(&self, dir: &str, name: &str, line: &str) -> PathBuf {
        self.tool(dir, name, &format!("echo '{line}'"))
    }
    fn rows(&self, shell: Arc<Shell>) -> Rows {
        let path = self.root.path().join("a").display().to_string();
        let mut os = OsProbe::new(
            self.root.path().join("env"),
            self.root.path().join("unused-hook"),
        )
        .looking_in(environment::Lookup::Instance(vec![("PATH".into(), path)]));
        os.shell = shell;
        os.lookups = Arc::new(LookupCache::new());
        Rows {
            os,
            file: true,
            auth_asked: Mutex::default(),
        }
    }
}
fn row<'a>(checks: &'a [Check], id: &str) -> &'a Check {
    checks.iter().find(|c| c.id == id).expect("listed row")
}
fn tool<'a>(checks: &'a [Check], id: &str) -> &'a devbox_protocol::system::ToolCheck {
    row(checks, id).tool.as_ref().expect("tool column")
}
fn place(path: &Path) -> ToolPlace {
    ToolPlace::Found {
        path: path.display().to_string(),
    }
}

#[test]
fn two_shells_with_different_programs_show_the_one_that_runs() {
    let fixture = Fixture::new();
    let login = fixture.says("a", "claude", "1.0.0 (Claude Code)");
    let interactive = fixture.says("b", "claude", "2.1.300 (Claude Code)");
    let git = fixture.says("a", "git", "git version 2.43.0");
    let other_git = fixture.says("b", "git", "git version 2.50.0");
    fixture.says("a", "pi", "pi 1.2.0");
    let shell = Arc::new(Shell {
        finds: vec![("claude", interactive.clone()), ("git", other_git.clone())],
        ..Shell::default()
    });
    let all = checks(&fixture.rows(shell));
    let pi = tool(&all, "tool.pi");
    assert_eq!(pi.result, ToolResult::Old);
    assert_eq!(pi.needs.as_deref(), Some("1.3.0"));
    let claude = tool(&all, "tool.claude");
    assert_eq!(claude.result, ToolResult::Ok);
    assert_eq!(claude.runs, Some(ToolShell::Interactive));
    assert_eq!(claude.version.as_deref(), Some("2.1.300"));
    assert_eq!(claude.login, place(&login));
    assert_eq!(claude.interactive, place(&interactive));
    let row = tool(&all, "tool.git");
    assert_eq!(row.runs, Some(ToolShell::Login));
    assert_eq!(row.version.as_deref(), Some("2.43.0"));
    assert_eq!(row.login, place(&git));
    assert_eq!(row.interactive, place(&other_git));
}

#[test]
fn one_file_under_two_names_is_written_as_the_one_that_runs() {
    let fixture = Fixture::new();
    let real = fixture.says("b", "claude", "2.1.300");
    let git = fixture.says("a", "git", "git version 2.43.0");
    std::os::unix::fs::symlink(&real, fixture.root.path().join("a/claude")).expect("owned link");
    let link = fixture.root.path().join("b/git");
    std::os::unix::fs::symlink(&git, &link).expect("owned link");
    let shell = Arc::new(Shell {
        finds: vec![("claude", real.clone()), ("git", link)],
        ..Shell::default()
    });
    let all = checks(&fixture.rows(shell));
    let claude = tool(&all, "tool.claude");
    assert_eq!(
        (&claude.login, &claude.interactive),
        (&place(&real), &place(&real))
    );
    let row = tool(&all, "tool.git");
    assert_eq!((&row.login, &row.interactive), (&place(&git), &place(&git)));
}

#[test]
fn a_shell_that_does_not_answer_is_unknown_not_missing() {
    let fixture = Fixture::new();
    fixture.says("a", "codex", "codex-cli 0.164.0");
    let shell = Arc::new(Shell {
        silent: true,
        ..Shell::default()
    });
    let all = checks(&fixture.rows(shell));
    let codex = tool(&all, "tool.codex");
    assert_eq!(codex.result, ToolResult::Ok);
    assert_eq!(codex.interactive, ToolPlace::NoAnswer);
    let claude = tool(&all, "tool.claude");
    assert_eq!(claude.result, ToolResult::Unknown);
    assert_eq!(claude.reason, Some(UnknownReason::ShellNoAnswer));
    let text = row(&all, "tool.claude");
    assert_eq!(text.status, Status::Warn);
    assert_eq!(
        text.message,
        "claude: 대화형 셸이 시한을 초과했거나 답하지 않아 확인하지 못했습니다"
    );
}

#[test]
fn an_unreadable_version_is_unknown_and_keeps_its_path() {
    let fixture = Fixture::new();
    let codex = fixture.says("a", "codex", "no version here");
    let node = fixture.tool("a", "node", "exit 3");
    let all = checks(&fixture.rows(Arc::default()));
    for (id, path) in [("tool.codex", codex), ("tool.node", node)] {
        let found = tool(&all, id);
        assert_eq!(found.result, ToolResult::Unknown, "{id}");
        assert_eq!(found.reason, Some(UnknownReason::VersionNoAnswer), "{id}");
        assert_eq!(found.login, place(&path), "{id}");
    }
}

#[test]
fn a_tool_found_only_in_the_interactive_shell_is_a_problem() {
    let fixture = Fixture::new();
    let pnpm = fixture.tool("b", "pnpm", ": > \"$0.invoked\"");
    let cargo = fixture.says("a", "cargo", "cargo 1.90.0");
    let rustc = fixture.says("b", "rustc", "rustc 1.90.0");
    let shell = Arc::new(Shell {
        finds: vec![
            ("pnpm", pnpm.clone()),
            ("cargo", cargo.clone()),
            ("rustc", rustc),
        ],
        ..Shell::default()
    });
    let all = checks(&fixture.rows(shell));
    let found = tool(&all, "tool.pnpm");
    assert_eq!(found.result, ToolResult::Problem);
    assert_eq!(found.runs, None);
    assert_eq!(found.login, ToolPlace::Missing);
    assert_eq!(found.interactive, place(&pnpm));
    assert_eq!(tool(&all, "tool.rust").result, ToolResult::Problem);
    assert_eq!(tool(&all, "tool.gh").result, ToolResult::Missing);
}

#[test]
fn a_silent_docker_is_a_problem_not_a_missing_tool() {
    let run = |body: &str| {
        let fixture = Fixture::new();
        let docker = fixture.tool("a", "docker", body);
        let rows = fixture.rows(Arc::default());
        let started = Instant::now();
        let all = checks(&rows);
        (all, docker, started.elapsed())
    };
    let version = "[ \"$1\" = --version ] && { echo 'Docker version 29.0.1, build x'; exit 0; }";
    let (all, docker, took) = run(&format!("{version}\nexec /bin/sleep 30"));
    assert!(took < Duration::from_secs(6), "{took:?}");
    let found = tool(&all, "tool.docker");
    assert_eq!(found.result, ToolResult::Problem);
    assert_eq!(found.version.as_deref(), Some("29.0.1"));
    assert_eq!(found.login, place(&docker));
    assert_eq!(
        row(&all, "tool.docker").message,
        "확인하지 못함: 2초 시한을 초과했습니다"
    );

    let (all, ..) = run(&format!("{version}\nexit 1"));
    assert_eq!(tool(&all, "tool.docker").result, ToolResult::Problem);
    assert_eq!(
        row(&all, "tool.docker").message,
        "Docker CLI 또는 데몬 응답을 확인하지 못했습니다"
    );

    let (all, docker, _) = run("exec /bin/sleep 30");
    let found = tool(&all, "tool.docker");
    assert_eq!(found.result, ToolResult::Unknown);
    assert_eq!(found.reason, Some(UnknownReason::VersionNoAnswer));
    assert_eq!(found.login, place(&docker));
}

#[test]
fn the_two_docker_commands_share_one_deadline() {
    let fixture = Fixture::new();
    // Each answers within two seconds, the two together do not. Judged by the outcome, so that a
    // loaded machine does not fail it by being slow elsewhere.
    fixture.tool(
        "a",
        "docker",
        "if [ \"$1\" = --version ]; then /bin/sleep 0.3; echo 'Docker version 29.0.1, build x'; else /bin/sleep 1.8; fi",
    );
    let all = checks(&fixture.rows(Arc::default()));
    assert_eq!(tool(&all, "tool.docker").version.as_deref(), Some("29.0.1"));
    assert_eq!(
        row(&all, "tool.docker").message,
        "확인하지 못함: 2초 시한을 초과했습니다"
    );
}

#[test]
fn sign_in_comes_from_the_auth_row_and_is_asked_once() {
    for (supported, status, file, gh, agents) in [
        (true, 0, true, SignIn::SignedIn, SignIn::File),
        (true, 1, false, SignIn::SignedOut, SignIn::NoFile),
        (false, 0, true, SignIn::NotChecked, SignIn::File),
    ] {
        let fixture = Fixture::new();
        let calls = fixture.root.path().join("calls");
        let help = if supported {
            "      --no-refresh   Do not refresh"
        } else {
            "      --active"
        };
        fixture.tool(
            "a",
            "gh",
            &format!(
                "echo \"$*\" >> {}\ncase \"$*\" in\n--version) echo 'gh version 2.80.0';;\n'auth status --help') echo '{help}';;\n*) exit {status};;\nesac",
                devbox_core::sh_quote(calls.to_str().expect("fixture path")),
            ),
        );
        let mut rows = fixture.rows(Arc::default());
        rows.file = file;
        let all = checks(&rows);
        assert_eq!(tool(&all, "tool.gh").sign_in, Some(gh));
        assert_eq!(tool(&all, "tool.claude").sign_in, Some(agents));
        assert_eq!(tool(&all, "tool.codex").sign_in, Some(agents));
        for id in ["tool.opencode", "tool.pi", "tool.agy", "tool.git"] {
            assert_eq!(tool(&all, id).sign_in, None, "{id}");
        }
        let calls = std::fs::read_to_string(calls).expect("owned calls");
        let asked = calls
            .lines()
            .filter(|l| *l == "auth status --no-refresh")
            .count();
        assert_eq!(asked, usize::from(supported), "{calls}");
        assert_eq!(
            *rows.auth_asked.lock().expect("owned log"),
            ["claude", "codex"]
        );
    }
}

#[test]
fn one_shell_answers_for_every_tool() {
    let fixture = Fixture::new();
    let pnpm = fixture.tool("a", "pnpm", ": > \"$0.invoked\"");
    let shell = Arc::new(Shell {
        finds: vec![("pnpm", pnpm.clone())],
        ..Shell::default()
    });
    let all = checks(&fixture.rows(shell.clone()));
    assert_eq!(tool(&all, "tool.pnpm").result, ToolResult::Ok);
    assert_eq!(
        *shell.started.lock().expect("owned log"),
        [AgentTool::ALL
            .into_iter()
            .map(AgentTool::binary)
            .chain([
                "git", "gh", "node", "pnpm", "tmux", "cargo", "rustc", "docker"
            ])
            .collect::<Vec<_>>()]
    );
    assert!(!pnpm.with_extension("invoked").exists());
}

#[test]
fn review_silent_recheck_reports_and_probes_the_cached_cli_and_miss() {
    let fixture = Fixture::new();
    let interactive = fixture.says("b", "pi", "pi 1.3.0");
    fixture.says("a", "pi", "pi 1.2.0");
    let first = fixture.rows(Arc::new(Shell {
        finds: vec![("pi", interactive.clone())],
        ..Default::default()
    }));
    checks(&first);
    fixture.says("a", "codex", "codex 1.4.0");
    let mut second = fixture.rows(Arc::new(Shell {
        silent: true,
        ..Default::default()
    }));
    second.os.lookups = first.os.lookups.clone();
    let rows = checks(&second);
    let pi = tool(&rows, "tool.pi");
    assert_eq!(pi.runs, Some(ToolShell::Interactive));
    assert_eq!(pi.interactive, place(&interactive));
    assert_eq!(pi.version.as_deref(), Some("1.3.0"));
    assert_eq!(tool(&rows, "tool.codex").runs, None);
    assert_eq!(tool(&rows, "tool.codex").result, ToolResult::Unknown);
    for id in ["tool.pi", "tool.codex"] {
        assert!(row(&rows, id).message.contains("캐시"));
    }
}

#[test]
fn review_one_unreadable_tool_does_not_hide_the_others() {
    let fixture = Fixture::new();
    let bad = fixture.root.path().join("a/pi");
    std::os::unix::fs::symlink(&bad, &bad).expect("loop");
    fixture.says("a", "codex", "codex 1.4.0");
    let rows = checks(&fixture.rows(Arc::default()));
    assert_eq!(tool(&rows, "tool.pi").result, ToolResult::Unknown);
    assert_eq!(tool(&rows, "tool.codex").version.as_deref(), Some("1.4.0"));
}
