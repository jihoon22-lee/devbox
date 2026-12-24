use super::*;
use devbox_protocol::system::{
    Check, SignIn, ToolCheck, ToolPlace, ToolResult, ToolShell, UnknownReason,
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
}
impl Probe for Fake {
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
        if program == "docker" {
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

#[test]
fn the_text_rows_are_unchanged() {
    let rows = |checks: &[Check]| -> Vec<_> {
        checks
            .iter()
            .map(|c| (c.id.clone(), c.status, c.message.clone(), c.fix.clone()))
            .collect()
    };
    /// The same probe without the lookup: what the rows said before the column.
    struct Plain(Fake);
    impl Probe for Plain {
        fn pid1(&self) -> Probed<String> {
            self.0.pid1()
        }
        fn user_manager_available(&self) -> Probed<bool> {
            self.0.user_manager_available()
        }
        fn linger(&self) -> Probed<String> {
            self.0.linger()
        }
        fn tmux_version(&self) -> Probed<Option<String>> {
            self.0.tmux_version()
        }
        fn inotify_instances(&self) -> Probed<String> {
            self.0.inotify_instances()
        }
        fn env_path_valid(&self) -> Probed<bool> {
            self.0.env_path_valid()
        }
        fn which(&self, tool: &str, path: &str) -> Probed<bool> {
            self.0.which(tool, path)
        }
        fn daemon_path(&self) -> String {
            self.0.daemon_path()
        }
        fn hook_executable(&self) -> Probed<bool> {
            self.0.hook_executable()
        }
        fn rust_versions(&self) -> Probed<RustVersions> {
            self.0.rust_versions()
        }
    }
    let described = Fake::default();
    let full = checks(&described);
    assert_eq!(rows(&full), rows(&checks(&Plain(Fake::default()))));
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
