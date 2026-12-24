//! 데몬 자체에 대한 메서드. 도메인 crate가 아니라 프로토콜에 둔다.
use crate::method::Exporter;
use crate::{domain_error, method};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, ts_rs::TS)]
pub struct PingParams {}

#[derive(Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    pub daemon_id: String,
    pub version: String,
    pub uptime_ms: i64,
}

#[derive(Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    pub version: String,
    pub instance: String,
    pub pid: u32,
    pub started_ms: i64,
    pub data_dir: String,
    pub config_path: String,
    /// What runs on defaults or is off since this daemon started; absent when nothing is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub startup_problems: Vec<StartupProblem>,
    /// Where a shell opens when nothing else chooses a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub home_dir: Option<String>,
    /// Absent while notes are off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes_vault: Option<String>,
    /// The vault folder with symbolic links followed. Absent while notes are off or when
    /// the folder is not found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes_vault_real: Option<String>,
}

/// A startup problem the daemon worked around instead of exiting. `file` is absolute.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StartupProblem {
    /// The file could not be read or parsed: every section runs on its failure policy.
    ConfigFile { file: String, message: String },
    /// One section of the file, or one entry of it, did not load; `effect` says what that did.
    ConfigSection {
        file: String,
        section: String,
        message: String,
        effect: SectionEffect,
    },
    /// Agent tasks were not checked against tmux yet; the daemon keeps retrying.
    AgentsReconcile { message: String },
    /// `[activity]` loaded, but rules in `file` do not compile (`message` names them), so
    /// activity records nothing. Cleared once rules that compile are saved. With `local`,
    /// `file` is `config.local.toml`: saving writes `config.toml`, and the local rule wins
    /// again on the next start, so it must be fixed in `file`.
    ActivityRules {
        file: String,
        message: String,
        local: bool,
    },
}

/// What a [`StartupProblem::ConfigSection`] did to the feature the section configures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum SectionEffect {
    /// The section is on its failure policy: its feature is off or runs on defaults.
    Disabled,
    /// Only this section or entry is left out, such as an unknown section, `[windows]` in
    /// `config.toml` or one `[[agents.profiles]]` entry. Everything else still works.
    Ignored,
}

domain_error! {
    pub enum SystemError {
        Unavailable = "system.unavailable",
        EnvRefreshFailed = "system.env_refresh_failed",
        DaemonRestarting = "daemon_restarting",
    }
}

method!(pub Ping = "system.ping", query, PingParams => Pong, SystemError);
method!(pub Info = "system.info", query, PingParams => DaemonInfo, SystemError);

/// This daemon process, excluding children. CPU uses one core as 100%.
#[derive(Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct DaemonPerformance {
    pub cpu_percent: f64,
    pub rss_bytes: u64,
    pub sample_ms: u64,
}
method!(pub Performance = "system.performance", query, PingParams => DaemonPerformance, SystemError);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
}
#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS)]
pub struct Check {
    pub id: String,
    pub status: Status,
    pub message: String,
    pub fix: Option<String>,
    /// Where a `tool.*` row's tool is, from the full check only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tool: Option<ToolCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolCheck {
    pub result: ToolResult,
    /// Only with [`ToolResult::Unknown`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<UnknownReason>,
    /// The daemon's `PATH`, which setup or a shell environment reload saved from the login shell.
    pub login: ToolPlace,
    /// What the interactive shell (`bash -lic`) answered.
    pub interactive: ToolPlace,
    /// Which of the two Devbox starts this tool from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub runs: Option<ToolShell>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// The version an old tool has to reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub needs: Option<String>,
    /// Only for tools whose sign-in can be checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sign_in: Option<SignIn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum ToolResult {
    Ok,
    Old,
    Missing,
    Unknown,
    Problem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum UnknownReason {
    ShellNoAnswer,
    VersionNoAnswer,
    NotChecked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ToolPlace {
    Found { path: String },
    Missing,
    NoAnswer,
    NotAsked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum ToolShell {
    Login,
    Interactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub enum SignIn {
    /// A sign-in file is there; whether it is valid is not checked.
    File,
    NoFile,
    SignedIn,
    SignedOut,
    NotChecked,
}

#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS)]
pub struct DoctorReport {
    pub checks: Vec<Check>,
}
/// `only` names the rows to check again, by ID; without it every row is checked.
#[derive(Debug, Default, Deserialize, Serialize, ts_rs::TS)]
pub struct DoctorQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub only: Option<Vec<String>>,
}
method!(pub Doctor = "system.doctor", query, DoctorQuery => DoctorReport, SystemError);

#[derive(Debug, Deserialize, Serialize, ts_rs::TS)]
pub struct RefreshEnvResult {
    pub restarting: bool,
}
method!(pub RefreshEnv = "system.refresh_env", mutation, PingParams => RefreshEnvResult, SystemError);

pub fn export<X: Exporter>(x: &mut X) {
    x.method::<Ping>();
    x.method::<Info>();
    x.method::<Performance>();
    x.method::<Doctor>();
    x.method::<RefreshEnv>();
}

#[cfg(test)]
mod tests {
    use super::{DaemonInfo, SectionEffect, StartupProblem};
    use ts_rs::TS;
    #[test]
    fn startup_problems_are_kind_tagged_and_omitted_when_empty() {
        let problems = vec![
            StartupProblem::ConfigFile {
                file: "/c/config.toml".into(),
                message: "m".into(),
            },
            StartupProblem::ConfigSection {
                file: "/c/config.local.toml".into(),
                section: "notes".into(),
                message: "m".into(),
                effect: SectionEffect::Disabled,
            },
            StartupProblem::ConfigSection {
                file: "/c/config.toml".into(),
                section: "windows".into(),
                message: "m".into(),
                effect: SectionEffect::Ignored,
            },
            StartupProblem::AgentsReconcile {
                message: "m".into(),
            },
            StartupProblem::ActivityRules {
                file: "/c/config.local.toml".into(),
                message: "m".into(),
                local: true,
            },
        ];
        let wire = serde_json::json!([
            {"kind": "configFile", "file": "/c/config.toml", "message": "m"},
            {"kind": "configSection", "file": "/c/config.local.toml", "section": "notes", "message": "m", "effect": "disabled"},
            {"kind": "configSection", "file": "/c/config.toml", "section": "windows", "message": "m", "effect": "ignored"},
            {"kind": "agentsReconcile", "message": "m"},
            {"kind": "activityRules", "file": "/c/config.local.toml", "message": "m", "local": true},
        ]);
        assert_eq!(
            serde_json::to_value(&problems).expect("problems JSON"),
            wire
        );
        let back: Vec<StartupProblem> = serde_json::from_value(wire).expect("problems");
        assert_eq!(back, problems);
        let mut info: DaemonInfo = serde_json::from_value(serde_json::json!({"version": "v",
            "instance": "i", "pid": 1, "startedMs": 1, "dataDir": "/d", "configPath": "/c"}))
        .expect("metadata without problems");
        assert!(
            serde_json::to_value(&info)
                .expect("JSON")
                .get("startupProblems")
                .is_none()
        );
        info.startup_problems = problems;
        assert_eq!(
            serde_json::to_value(&info).expect("JSON")["startupProblems"][3]["kind"],
            "agentsReconcile"
        );
        let config = ts_rs::Config::new().with_large_int("number");
        assert!(
            DaemonInfo::decl(&config).contains("startupProblems?: Array<StartupProblem>"),
            "{}",
            DaemonInfo::decl(&config)
        );
    }
    #[test]
    fn daemon_folders_are_optional_for_old_responses() {
        let legacy = serde_json::json!({"version":"test", "instance":"test", "pid":1,
            "startedMs":1, "dataDir":"/fixture", "configPath":"/fixture/config"});
        let old: DaemonInfo = serde_json::from_value(legacy.clone()).expect("old daemon metadata");
        assert_eq!(
            (old.home_dir, old.notes_vault, old.notes_vault_real),
            (None, None, None)
        );
        let mut with_folders = legacy;
        with_folders["homeDir"] = "/home/u".into();
        with_folders["notesVault"] = "/home/u/notes".into();
        with_folders["notesVaultReal"] = "/srv/notes".into();
        let info: DaemonInfo =
            serde_json::from_value(with_folders.clone()).expect("daemon folders");
        assert_eq!(
            serde_json::to_value(info).expect("folders roundtrip"),
            with_folders
        );
        let config = ts_rs::Config::new().with_large_int("number");
        let decl = DaemonInfo::decl(&config);
        assert!(decl.contains("homeDir?: string"), "{decl}");
        assert!(decl.contains("notesVault?: string"), "{decl}");
        assert!(decl.contains("notesVaultReal?: string"), "{decl}");
    }
}
