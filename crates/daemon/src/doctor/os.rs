use super::{OsProbe, runner};
use devbox_protocol::system::ToolPlace;
use devbox_tools::doctor::{
    AgentAuth, AgentCommand, AgentTool, DockerProbe, Probe, ProbeIssue, Probed, RustVersions,
    ToolLookup,
};
use std::path::{Path, PathBuf};
const GH_AUTH_ARGS: &[&str] = &["auth", "status", "--no-refresh"];
// Fixed read-only PowerShell, no profiles and no caller-provided script fragments.
const WSL_CONFIG: &str = r#"$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); $p=Join-Path $env:USERPROFILE '.wslconfig'; if(-not (Test-Path -LiteralPath $p -PathType Leaf)){exit 3}; $r=[System.IO.File]::OpenText($p); try { $b=[char[]]::new(65537); $n=$r.ReadBlock($b,0,$b.Length); if($n -gt 65536){exit 4}; [Console]::Write([string]::new($b,0,$n)) } finally { $r.Dispose() }"#;
fn config_root(agent: AgentTool) -> Probed<PathBuf> {
    let home = std::env::var("HOME")
        .ok()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or(ProbeIssue::Unavailable)?;
    let (key, default) = match agent {
        AgentTool::Claude => ("CLAUDE_CONFIG_DIR", ".claude"),
        AgentTool::Codex => ("CODEX_HOME", ".codex"),
        // Their sign-in files are not checked.
        AgentTool::Opencode | AgentTool::Pi | AgentTool::Antigravity | AgentTool::Omp => {
            return Err(ProbeIssue::Unavailable);
        }
    };
    config_root_from(&home, std::env::var_os(key).map(PathBuf::from), default)
}
fn config_root_from(home: &Path, override_path: Option<PathBuf>, default: &str) -> Probed<PathBuf> {
    match override_path {
        Some(path) if path.is_absolute() => Ok(path),
        Some(_) => Err(ProbeIssue::InvalidData),
        None => Ok(home.join(default)),
    }
}
impl OsProbe {
    /// A bounded probe whose commands are found and run in this check's environment.
    fn run<T>(&self, future: impl std::future::Future<Output = Probed<T>>) -> Probed<T> {
        runner::run(runner::with_vars(self.vars.clone(), future))
    }
}
impl Probe for OsProbe {
    fn look_only(&self, programs: &[&str]) {
        self.only_look_for(programs);
    }
    fn daemon_path(&self) -> String {
        match self.vars.iter().find(|(key, _)| key == "PATH") {
            Some((_, path)) => path.clone(),
            None => std::env::var("PATH").unwrap_or_default(),
        }
    }
    fn hook_executable(&self) -> Probed<bool> {
        runner::run(runner::is_executable(self.hook_binary.clone()))
    }
    fn which(&self, tool: &str, path: &str) -> Probed<bool> {
        runner::run(runner::which(tool.into(), path.into()))
    }
    fn pid1(&self) -> Probed<String> {
        runner::run(runner::read_text("/proc/1/comm".into()))
    }
    fn user_manager_available(&self) -> Probed<bool> {
        self.run(async {
            Ok(runner::command(
                "systemctl",
                &["--user", "show", "--property=Version", "--value"],
                false,
            )
            .await?
            .success)
        })
    }
    fn linger(&self) -> Probed<String> {
        let user = std::env::var("USER").unwrap_or_default();
        self.run(async {
            let output =
                runner::command("loginctl", &["show-user", &user, "-p", "Linger"], true).await?;
            if output.success {
                Ok(output.text)
            } else {
                Err(ProbeIssue::Unavailable)
            }
        })
    }
    fn tmux_version(&self) -> Probed<Option<String>> {
        self.run(runner::version("tmux", &["-V"]))
    }
    fn tmux_package_version(&self) -> Option<String> {
        let output = self
            .run(runner::command(
                "dpkg-query",
                &["-W", "-f=${db:Status-Status}\t${Version}\n", "tmux"],
                true,
            ))
            .ok()?;
        if !output.success {
            return None;
        }
        let line = output.text.lines().next()?.trim();
        let (status, version) = line.split_once('\t')?;
        let version = version.trim();
        (status == "installed" && !version.is_empty()).then(|| version.to_owned())
    }
    fn inotify_instances(&self) -> Probed<String> {
        runner::run(runner::read_text(
            "/proc/sys/fs/inotify/max_user_instances".into(),
        ))
    }
    fn env_path_valid(&self) -> Probed<bool> {
        runner::run(async {
            match runner::read_text(self.env_file.clone()).await {
                Ok(text) => Ok(crate::env_file::env_path(&text).is_some()),
                Err(ProbeIssue::Missing) => Ok(false),
                Err(issue) => Err(issue),
            }
        })
    }
    fn wsl_config(&self) -> Probed<Option<String>> {
        self.run(async {
            let output = runner::command(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", WSL_CONFIG],
                true,
            )
            .await?;
            if output.success {
                Ok(Some(output.text))
            } else if output.code == Some(3) {
                Ok(None)
            } else {
                Err(ProbeIssue::Unavailable)
            }
        })
    }
    fn rust_versions(&self) -> Probed<RustVersions> {
        self.run(async {
            Ok(RustVersions {
                cargo: runner::version("cargo", &["--version"]).await?,
                rustc: runner::version("rustc", &["--version"]).await?,
            })
        })
    }
    /// Both commands share one deadline; a silent `info` keeps the version already read.
    fn docker(&self) -> Probed<DockerProbe> {
        runner::block_on(runner::with_vars(self.vars.clone(), async {
            let deadline = tokio::time::Instant::now() + runner::DEADLINE;
            let version = runner::version("docker", &["--version"]);
            let version = tokio::time::timeout_at(deadline, version)
                .await
                .map_err(|_| ProbeIssue::Timeout)??;
            let responsive = if version.is_some() {
                let info =
                    runner::command("docker", &["info", "--format", "{{.ServerVersion}}"], false);
                match tokio::time::timeout_at(deadline, info).await {
                    Ok(output) => output.map(|output| output.success),
                    Err(_) => Err(ProbeIssue::Timeout),
                }
            } else {
                Ok(false)
            };
            Ok(DockerProbe {
                version,
                responsive,
            })
        }))
    }
    fn tool_lookup(&self, program: &str, path: &str) -> Probed<ToolLookup> {
        let (login, interactive, cached) = self.places(program, path)?;
        let version = match program {
            "git" | "gh" | "node" => match &login {
                ToolPlace::Found { path } => self
                    .run(runner::version(path, &["--version"]))
                    .ok()
                    .flatten(),
                _ => None,
            },
            _ => match AgentTool::ALL.into_iter().find(|a| a.binary() == program) {
                Some(agent) => self.agent_cli(agent, path)?.and_then(|found| found.version),
                None => None,
            },
        };
        Ok(ToolLookup {
            cached,
            login,
            interactive,
            version,
        })
    }
    fn gh_authenticated(&self) -> Probed<bool> {
        self.run(gh_auth_status("gh"))
    }
    fn agent_auth(&self, agent: AgentTool) -> Probed<AgentAuth> {
        let root = config_root(agent)?;
        let file = root.join(match agent {
            AgentTool::Claude => ".credentials.json",
            _ => "auth.json",
        });
        // The version of the CLI a task runs, from this check's look at it.
        let version = self
            .agent_cli(agent, &self.daemon_path())?
            .and_then(|found| found.version);
        runner::run(async {
            Ok(AgentAuth {
                version,
                file_present: runner::file_exists(file).await?,
            })
        })
    }
    fn agent_command(&self, agent: AgentTool, path: &str) -> Probed<Option<AgentCommand>> {
        self.agent_cli(agent, path)
    }
    fn shell_api_key_names(&self) -> Vec<String> {
        // `compgen -e` prints exported variable NAMES only; values never cross the pipe.
        let Ok(output) = self.run(runner::command("bash", &["-lc", "compgen -e"], true)) else {
            return Vec::new();
        };
        if !output.success {
            return Vec::new();
        }
        parse_shell_api_key_names(&output.text)
    }
}
/// Filters exported variable names (one per line) to non-allowlisted `*_API_KEY` identifiers.
fn parse_shell_api_key_names(output: &str) -> Vec<String> {
    let mut names: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|name| {
            name.len() > "_API_KEY".len()
                && name.len() <= 128
                && name.ends_with("_API_KEY")
                && name.bytes().enumerate().all(|(i, b)| {
                    b.is_ascii_uppercase() || b == b'_' || (i > 0 && b.is_ascii_digit())
                })
                && !crate::env_file::is_allowed_key(name)
        })
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    names.truncate(16);
    names
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn doctor_auth_probe_never_refreshes_credentials_and_honors_absolute_overrides() {
        assert_eq!(GH_AUTH_ARGS, ["auth", "status", "--no-refresh"]);
        assert_eq!(
            config_root_from(Path::new("/owned/home"), None, ".codex"),
            Ok(PathBuf::from("/owned/home/.codex"))
        );
        assert_eq!(
            config_root_from(
                Path::new("/owned/home"),
                Some("/owned/custom".into()),
                ".claude"
            ),
            Ok(PathBuf::from("/owned/custom"))
        );
        assert_eq!(
            config_root_from(Path::new("/owned/home"), Some("relative".into()), ".codex"),
            Err(ProbeIssue::InvalidData)
        );
    }
    #[test]
    fn parse_shell_api_key_names_filters_strictly_to_valid_api_key_identifiers() {
        let too_long = format!("{}_API_KEY", "A".repeat(125));
        let mut lines = vec![
            "PATH".into(),
            "OPENAI_API_KEY".into(),
            "ANTHROPIC_API_KEY".into(),
            "OPENAI_API_KEY".into(),
            "_API_KEY".into(),
            "lower_API_KEY".into(),
            "1_API_KEY".into(),
            "LC_CUSTOM_API_KEY".into(),
            "BAD=VALUE_API_KEY".into(),
            too_long,
            "GEMINI_API_KEY".into(),
        ];
        assert_eq!(
            parse_shell_api_key_names(&lines.join("\n")),
            vec!["ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY"]
        );
        for i in 0..20 {
            lines.push(format!("EXTRA_{i:02}_API_KEY"));
        }
        assert_eq!(parse_shell_api_key_names(&lines.join("\n")).len(), 16);
    }
}

async fn gh_auth_status(program: &str) -> Probed<bool> {
    // Help is local/read-only. Old versions must never fall back to an auth
    // invocation that could refresh stored credentials.
    let help = runner::command(program, &["auth", "status", "--help"], true).await?;
    if !help.success {
        return Err(ProbeIssue::Unavailable);
    }
    let supported = help.text.lines().any(|line| {
        line.trim_start().starts_with('-')
            && line
                .split_whitespace()
                .take(2)
                .any(|word| word.trim_end_matches(',') == "--no-refresh")
    });
    if !supported {
        return Err(ProbeIssue::UnsupportedCapability);
    }
    // Both commands run inside the caller's single two-second deadline.
    match runner::command(program, GH_AUTH_ARGS, false).await?.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(ProbeIssue::Unavailable),
    }
}
#[cfg(test)]
#[path = "gh_tests.rs"]
mod gh_tests;
