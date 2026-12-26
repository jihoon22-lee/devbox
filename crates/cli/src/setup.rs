mod journal;
pub mod uninstall;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_reference_instance() {
        let units = render_units(devbox_protocol::channel::AppChannel::Prod);
        assert!(
            units[1]
                .1
                .contains("EnvironmentFile=-%h/.config/devbox/%i/env")
        );
        assert!(units[0].1.contains("SocketMode=0600"));
        assert!(units[1].1.contains("\nTimeoutStartSec=15min\n"));
    }
}

pub use devbox_daemon::env_file::capture_env;
pub(crate) use devbox_daemon::env_file::command;
use devbox_daemon::env_file::{MARKER, OsRunner, Runner, login_env};
#[cfg(test)]
use devbox_daemon::env_file::{publish, refresh_with};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;
pub fn render_units(channel: devbox_protocol::channel::AppChannel) -> Vec<(String, String)> {
    let config = channel.config();
    let storage = config.storage_name;
    let daemon = config.daemon_unit;
    let tmux = config.tmux_unit;
    vec![
        (
            format!("{daemon}@.socket"),
            format!(
                "{MARKER}[Unit]\nDescription=devbox daemon socket (%i)\n\n[Socket]\nListenStream=%t/devbox-%i.sock\nSocketMode=0600\n\n[Install]\nWantedBy=sockets.target\n"
            ),
        ),
        (
            format!("{daemon}@.service"),
            format!(
                "{MARKER}[Unit]\nDescription=devbox daemon (%i)\nRequires={daemon}@%i.socket\nAfter={daemon}@%i.socket\n\n[Service]\nType=notify\nTimeoutStartSec=15min\nEnvironmentFile=-%h/.config/{storage}/%i/env\nEnvironment=DEVBOX_INSTANCE=%i\nExecStart=%h/.local/share/{storage}/bin/devbox daemon\nRestart=on-failure\nRestartSec=1\nKillMode=mixed\n\n[Install]\nWantedBy=default.target\n"
            ),
        ),
        (
            format!("{tmux}@.service"),
            format!(
                "{MARKER}[Unit]\nDescription=devbox tmux server (%i)\n\n[Service]\nType=exec\nEnvironmentFile=-%h/.config/{storage}/%i/env\nUnsetEnvironment=TMUX TMUX_TMPDIR\nExecStart=/usr/bin/env tmux -D -L devbox-%i -f %h/.config/{storage}/%i/tmux.conf\nExecStop=/usr/bin/env tmux -L devbox-%i kill-server\nKillMode=control-group\n\n[Install]\nWantedBy=default.target\n"
            ),
        ),
    ]
}
fn unit_quote(path: &Path) -> Result<String, String> {
    devbox_core::systemd::unit_quote(path).map_err(|error| error.to_string())
}
fn raw_unit_path(path: &Path) -> Result<String, String> {
    devbox_core::systemd::raw_unit_path(path).map_err(|error| error.to_string())
}
fn instance_units(paths: &devbox_core::paths::Paths) -> Result<Vec<(String, String)>, String> {
    let channel = paths.instance.channel().config();
    let daemon = channel.daemon_unit;
    let tmux = channel.tmux_unit;
    let mut units = render_units(paths.instance.channel());
    // Paths have already resolved XDG overrides; preserve them across the manager boundary.
    let body = (|| -> Result<String, String> {
        let mut body = format!(
            "{MARKER}[Service]\nEnvironmentFile=\nEnvironmentFile={}\nExecStart=\nExecStart=:{} daemon\n",
            raw_unit_path(&paths.instance_config_dir.join("env"))?,
            unit_quote(&paths.bin_dir.join("devbox"))?
        );
        for (key, path) in [
            ("HOME", paths.home.as_path()),
            ("XDG_CONFIG_HOME", paths.xdg_config_home.as_path()),
            (
                "XDG_DATA_HOME",
                paths
                    .data_dir
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("data directory has no XDG ancestor")?,
            ),
            (
                "XDG_STATE_HOME",
                paths
                    .state_dir
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("state directory has no XDG ancestor")?,
            ),
            (
                "XDG_RUNTIME_DIR",
                paths
                    .socket
                    .parent()
                    .ok_or("socket has no runtime parent")?,
            ),
        ] {
            let value = unit_quote(path)?;
            body.push_str(&format!(
                "Environment=\"{key}={}\"\n",
                &value[1..value.len() - 1]
            ));
        }
        Ok(body)
    })();
    let body = body?;
    let environment = body
        .lines()
        .filter(|line| line.starts_with("Environment="))
        .collect::<Vec<_>>()
        .join("\n");
    units.push((
        format!("{daemon}@{}.service.d/paths.conf", paths.instance.as_str()),
        body,
    ));
    let socket = raw_unit_path(&paths.socket)?;
    units.push((
        format!("{daemon}@{}.socket.d/paths.conf", paths.instance.as_str()),
        format!("{MARKER}[Socket]\nListenStream=\nListenStream={socket}\n"),
    ));
    units.push((
        format!("{tmux}@{}.service.d/paths.conf", paths.instance.as_str()),
        format!("{MARKER}[Service]\nEnvironmentFile=\nEnvironmentFile={}\nExecStart=\nExecStart=:/usr/bin/env tmux -D -L devbox-%i -f {}\n{environment}\n", raw_unit_path(&paths.instance_config_dir.join("env"))?, unit_quote(&paths.instance_config_dir.join("tmux.conf"))?),
    ));
    Ok(units)
}
#[derive(Debug, Serialize)]
pub struct Step {
    pub id: &'static str,
    pub ok: bool,
    pub message: String,
}
#[derive(Debug, Serialize)]
pub struct SetupReport {
    pub steps: Vec<Step>,
}
/// The restart step's note when the daemon unit already runs this install.
const SKIPPED: &str = "건너뜀(변경 없음)";
/// A start of the daemon waits for its database migration. The app gives setup 120 seconds.
const DAEMON_START_LIMIT: Duration = Duration::from_secs(100);
/// The daemon unit as it is now.
#[derive(PartialEq)]
enum Daemon {
    /// Active, with a main process that executes the very file setup runs from.
    Current,
    /// The same file, still starting: it may be moving its database.
    Starting,
    /// Anything else, including anything unknown (no answer, no MainPID, an unreadable `exe`).
    Other,
}
async fn daemon_state(runner: &impl Runner, service: &str) -> Daemon {
    let Ok(state) = runner
        .run(
            "systemctl",
            &[
                "--user",
                "show",
                "--property=ActiveState,MainPID",
                "--",
                service,
            ],
        )
        .await
    else {
        return Daemon::Other;
    };
    let state = String::from_utf8_lossy(&state);
    let value = |key: &str| {
        state
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    let this_install = value("MainPID")
        .and_then(|pid| pid.parse::<u32>().ok())
        .filter(|pid| *pid != 0)
        .is_some_and(|pid| executes(&runner.proc().join(pid.to_string()).join("exe")));
    match value("ActiveState") {
        Some("active") if this_install => Daemon::Current,
        Some("activating") if this_install => Daemon::Starting,
        _ => Daemon::Other,
    }
}
/// The restart step. A daemon of this install that is still starting is waited for, never
/// restarted midway: a restart would make it begin its migration again.
async fn restart_daemon(
    runner: &impl Runner,
    journal: &mut journal::Journal,
    service: &str,
    force: bool,
) -> Result<&'static str, String> {
    let changed = journal.changed();
    let restart = match daemon_state(runner, service).await {
        Daemon::Current if !force && !changed => return Ok(SKIPPED),
        Daemon::Starting => {
            runner
                .run_within(
                    "systemctl",
                    &["--user", "start", service],
                    DAEMON_START_LIMIT,
                )
                .await?;
            // It started from the old unit or env file: now a restart is short.
            changed
        }
        _ => true,
    };
    if restart {
        runner
            .run_within(
                "systemctl",
                &["--user", "restart", service],
                DAEMON_START_LIMIT,
            )
            .await?;
    }
    journal.finish()?;
    Ok("")
}
/// Whether `exe`, a `/proc/<pid>/exe` link, names the file this process runs. A deleted or
/// replaced file shows as `<path> (deleted)`: another file, even at the same path.
fn executes(exe: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(running) = std::fs::read_link(exe) else {
        return false;
    };
    !running.as_os_str().as_bytes().ends_with(b" (deleted)")
        && matches!(
            (
                std::fs::canonicalize(&running),
                std::env::current_exe().and_then(std::fs::canonicalize),
            ),
            (Ok(running), Ok(own)) if running == own
        )
}
/// Whether all three managed units are already loaded cleanly, enabled, and active, with the
/// daemon unit executing this exact binary. When true on an unchanged non-forced launch, setup
/// can skip `daemon-reload`, `enable --now`, and `restart`.
async fn units_already_current(
    runner: &impl Runner,
    socket: &str,
    service: &str,
    tmux: &str,
) -> bool {
    let Ok(state) = runner
        .run(
            "systemctl",
            &[
                "--user",
                "show",
                "--property=ActiveState,MainPID,UnitFileState,NeedDaemonReload",
                "--",
                socket,
                service,
                tmux,
            ],
        )
        .await
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&state);
    let blocks: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .collect();
    if blocks.len() != 3 {
        return false;
    }
    fn unit_field<'a>(block: &'a str, key: &str) -> Option<&'a str> {
        block
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    }
    for (idx, block) in blocks.iter().enumerate() {
        if unit_field(block, "NeedDaemonReload") != Some("no")
            || unit_field(block, "UnitFileState") != Some("enabled")
            || unit_field(block, "ActiveState") != Some("active")
        {
            return false;
        }
        if idx == 1 {
            let pid = unit_field(block, "MainPID")
                .and_then(|pid| pid.parse::<u32>().ok())
                .filter(|pid| *pid != 0);
            if !pid.is_some_and(|pid| executes(&runner.proc().join(pid.to_string()).join("exe"))) {
                return false;
            }
        }
    }
    true
}
/// `force` (`setup --restart`, the user's [다시 설정] and [다시 시도]) restarts the daemon unit
/// even when nothing changed.
async fn install(
    paths: &devbox_core::paths::Paths,
    runner: &impl Runner,
    force: bool,
) -> SetupReport {
    let mut report = SetupReport { steps: vec![] };
    let channel = paths.instance.channel().config();
    let daemon = channel.daemon_unit;
    let tmux = channel.tmux_unit;
    let units = match instance_units(paths) {
        Ok(units) => units,
        Err(message) => {
            report.steps.push(Step {
                id: "units",
                ok: false,
                message,
            });
            return report;
        }
    };
    let mut journal = match journal::Journal::open(&paths.instance_config_dir) {
        Ok(journal) => journal,
        Err(e) => {
            report.steps.push(Step {
                id: "env",
                ok: false,
                message: e.to_string(),
            });
            return report;
        }
    };
    let socket = format!("{daemon}@{}.socket", paths.instance.as_str());
    let service = format!("{daemon}@{}.service", paths.instance.as_str());
    let tmux_service = format!("{tmux}@{}.service", paths.instance.as_str());
    let mut fast_current = false;
    for id in ["env", "units", "reload", "enable", "restart"] {
        let result: Result<&str, String> = match id {
            "env" => login_env(runner).await.and_then(|text| {
                journal.write(&paths.instance_config_dir.join("env"), &text, false)?;
                Ok("")
            }),
            "units" => (|| {
                journal.write(
                    &paths.instance_config_dir.join("tmux.conf"),
                    devbox_terminal::TMUX_CONF,
                    true,
                )?;
                for (name, body) in &units {
                    journal.write(
                        &paths.xdg_config_home.join("systemd/user").join(name),
                        body,
                        true,
                    )?;
                }
                Ok("")
            })(),
            "reload" => {
                if !force
                    && !journal.changed()
                    && units_already_current(runner, &socket, &service, &tmux_service).await
                {
                    fast_current = true;
                    Ok(SKIPPED)
                } else {
                    runner
                        .run("systemctl", &["--user", "daemon-reload"])
                        .await
                        .map(|_| "")
                }
            }
            "enable" if fast_current => Ok(SKIPPED),
            // restart also starts an inactive daemon. Do not launch a short-lived daemon
            // through enable --now immediately before it. Never restart a live tmux.
            "enable" if force || journal.changed() => {
                async {
                    runner
                        .run(
                            "systemctl",
                            &["--user", "enable", &socket, &service, &tmux_service],
                        )
                        .await?;
                    runner
                        .run("systemctl", &["--user", "start", &socket, &tmux_service])
                        .await?;
                    Ok("")
                }
                .await
            }
            "enable" => runner
                .run_within(
                    "systemctl",
                    &[
                        "--user",
                        "enable",
                        "--now",
                        &socket,
                        &service,
                        &tmux_service,
                    ],
                    DAEMON_START_LIMIT,
                )
                .await
                .map(|_| ""),
            _ if fast_current => Ok(SKIPPED),
            // After reload and enable: the state read now is the one a restart would replace.
            _ => restart_daemon(runner, &mut journal, &service, force).await,
        };
        let ok = result.is_ok();
        report.steps.push(Step {
            id,
            ok,
            message: result.map_or_else(|error| error, str::to_owned),
        });
        if !ok {
            break;
        }
    }
    report
}
pub async fn run(json: bool, restart: bool) -> anyhow::Result<()> {
    let report = install(&crate::paths()?, &OsRunner, restart).await;
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        for s in &report.steps {
            println!(
                "{} {} {}",
                if s.ok { "ok" } else { "FAIL" },
                s.id,
                s.message
            );
        }
    }
    if report.steps.iter().all(|s| s.ok) {
        Ok(())
    } else {
        anyhow::bail!("setup failed")
    }
}

#[cfg(test)]
#[path = "setup/restart_tests.rs"]
mod restart_tests;
#[cfg(test)]
#[path = "setup/safety_tests.rs"]
mod safety_tests;
