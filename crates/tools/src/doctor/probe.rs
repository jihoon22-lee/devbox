use devbox_protocol::system::ToolPlace;

pub trait Probe {
    /// A check of chosen rows names the programs it will ask about, before asking, so that
    /// nothing else is looked for.
    fn look_only(&self, _programs: &[&str]) {}
    fn pid1(&self) -> Probed<String>;
    fn user_manager_available(&self) -> Probed<bool>;
    fn linger(&self) -> Probed<String>;
    fn tmux_version(&self) -> Probed<Option<String>>;
    /// Optional distribution package version for `tmux` (e.g. `dpkg-query` on Ubuntu/Debian),
    /// used only outside `Scope::Launch` to warn about unpatched Ubuntu LP #2169164 packages.
    fn tmux_package_version(&self) -> Option<String> {
        None
    }
    fn inotify_instances(&self) -> Probed<String>;
    fn env_path_valid(&self) -> Probed<bool>;
    fn which(&self, tool: &str, path: &str) -> Probed<bool>;
    fn daemon_path(&self) -> String;
    fn hook_executable(&self) -> Probed<bool>;
    /// Windows' `.wslconfig`, `Ok(None)` when there is none. `Missing` means its reader (Windows'
    /// `powershell.exe`) is not in the checked `PATH`.
    fn wsl_config(&self) -> Probed<Option<String>> {
        Err(ProbeIssue::Unavailable)
    }
    /// Where `program` is for the daemon (`path`) and for the interactive shell, and the version
    /// of the one Devbox runs. `Err` when it could not be looked for.
    fn tool_lookup(&self, _program: &str, _path: &str) -> Probed<ToolLookup> {
        Err(ProbeIssue::Unavailable)
    }
    fn rust_versions(&self) -> Probed<RustVersions> {
        Err(ProbeIssue::Unavailable)
    }
    fn docker(&self) -> Probed<DockerProbe> {
        Err(ProbeIssue::Unavailable)
    }
    fn gh_authenticated(&self) -> Probed<bool> {
        Err(ProbeIssue::Unavailable)
    }
    fn agent_auth(&self, _agent: AgentTool) -> Probed<AgentAuth> {
        Err(ProbeIssue::Unavailable)
    }
    /// The CLI an agent task would run, found the way task starts find it, with `path` as the
    /// service `PATH`. `Ok(None)` when neither shell finds it.
    fn agent_command(&self, _agent: AgentTool, _path: &str) -> Probed<Option<AgentCommand>> {
        Err(ProbeIssue::Unavailable)
    }
    /// Exported `*_API_KEY` variable names present in the user's login shell that are NOT
    /// forwarded to agent tasks (names only; values are never read or returned). Used only
    /// outside `Scope::Launch` / `Scope::Startup`.
    fn shell_api_key_names(&self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeIssue {
    Missing,
    Timeout,
    Unavailable,
    InvalidData,
    UnsupportedCapability,
}
pub type Probed<T> = Result<T, ProbeIssue>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentTool {
    Claude,
    Codex,
    Opencode,
    Pi,
    /// The Antigravity CLI, `agy`.
    Antigravity,
    /// Oh My Pi.
    Omp,
}
impl AgentTool {
    pub const ALL: [Self; 6] = [
        Self::Claude,
        Self::Codex,
        Self::Opencode,
        Self::Pi,
        Self::Antigravity,
        Self::Omp,
    ];
    pub fn binary(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
            Self::Antigravity => "agy",
            Self::Omp => "omp",
        }
    }
    /// The earliest version checked for compatibility with this tool’s hook, plugin or extension format.
    pub fn verified_minimum(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("2.1.300"),
            // Nothing is connected to omp in a terminal.
            Self::Codex | Self::Omp => None,
            Self::Opencode => Some("1.19.3"),
            Self::Pi => Some("1.3.0"),
            Self::Antigravity => Some("1.5.17"),
        }
    }
}
/// Where an agent CLI was found: paths and the version token only, never other output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// The executable devbox runs.
    pub path: String,
    /// Found by the interactive shell rather than the login shell's (service) `PATH`.
    pub interactive: bool,
    pub version: Option<String>,
    /// The login shell's executable, when it is another file than `path`.
    pub login_path: Option<String>,
}
#[derive(Debug, Clone)]
pub struct RustVersions {
    pub cargo: Option<String>,
    pub rustc: Option<String>,
}
#[derive(Debug, Clone)]
pub struct DockerProbe {
    pub version: Option<String>,
    /// Whether `docker info` answered. An error keeps the version already read.
    pub responsive: Probed<bool>,
}
#[derive(Debug, Clone)]
pub struct ToolLookup {
    pub cached: bool,
    pub login: ToolPlace,
    pub interactive: ToolPlace,
    /// Asked for agent CLIs, `git`, `gh` and `node` only.
    pub version: Option<String>,
}
#[derive(Debug, Clone)]
pub struct AgentAuth {
    pub version: Option<String>,
    pub file_present: bool,
}
