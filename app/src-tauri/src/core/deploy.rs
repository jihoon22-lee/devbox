use super::{
    channel::{AppChannel, CHANNEL},
    diagnostics::ReportKind,
    paint_trace::StartPhase,
    process::{self, ShellError},
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub use super::self_check::valid_digest;

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Reads the build-time `devbox-linux.sha256` sidecar and binary byte length without reading
/// the Linux executable into memory. Returns `Ok(None)` when the sidecar is absent (dev builds).
pub fn read_bundled_digest(resource_dir: &Path) -> std::io::Result<Option<(String, u64)>> {
    let meta = std::fs::metadata(resource_dir.join("devbox-linux"))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Linux binary is missing or empty",
        ));
    }
    match std::fs::read_to_string(resource_dir.join("devbox-linux.sha256")) {
        Ok(text) => valid_digest(&text)
            .map(|sha| Some((sha, meta.len())))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "bundled Linux digest file is invalid",
                )
            }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Metadata for the bundled Linux binary; bytes are loaded lazily only if WSL asks for `send`.
pub struct BundledBinary {
    pub path: PathBuf,
    pub sha: String,
    pub size: u64,
    pub bytes: Option<Vec<u8>>,
}

impl BundledBinary {
    pub async fn into_bytes(self) -> Result<Vec<u8>, ShellError> {
        if let Some(bytes) = self.bytes {
            return Ok(bytes);
        }
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(&self.path))
            .await
            .map_err(|error| ShellError::Invalid(error.to_string()))??;
        if bytes.is_empty() {
            return Err(ShellError::Invalid("내장 바이너리가 비어 있습니다".into()));
        }
        Ok(bytes)
    }
}

/// Version strings are not identities: development builds share the same version.
/// The private directory and ownership marker belong exclusively to this installer.
// Keep publish and every native invocation aligned with core::Paths: only absolute
// XDG_DATA_HOME overrides HOME/.local/share. HOME itself must always be absolute.
const PATHS_SCRIPT: &str = r#"set -eu
case "${HOME-}" in /*) ;; *) printf '%s\n' 'HOME must be absolute' >&2; exit 62;; esac
case "${XDG_DATA_HOME-}" in /*) data="$XDG_DATA_HOME";; *) data="$HOME/.local/share";; esac
root="$data/@STORAGE@"
d="$root/bin"
check_path() {
 p="$1"
 while [ "$p" != / ] && [ "$p" != . ]; do
  [ ! -L "$p" ] || exit 62
  case "$p" in
   *//*|*/|*'
'*) p=$(dirname "$p");;
   *) p=${p%/*}; [ -n "$p" ] || p=/;;
  esac
 done
}
check_path "$HOME"
check_path "$d"
"#;

pub fn install_script() -> String {
    install_script_for(CHANNEL)
}
pub fn exec_script() -> String {
    exec_script_for(CHANNEL)
}
pub fn setup_and_doctor_script() -> String {
    setup_and_doctor_script_for(CHANNEL)
}
/// Checks PID 1 is systemd (exit 67 if off) and the systemd user manager responds in one `wsl.exe` spawn.
pub const SYSTEMD_OFF_EXIT: i32 = 67;
pub const SYSTEMD_SCRIPT: &str = r#"set -eu
IFS= read -r init 2>/dev/null < /proc/1/comm && [ "$init" = systemd ] || exit 67
exec systemctl --user show --property=Version --value
"#;

const SETUP_DOCTOR_MARKER: &str = "---DEVBOX-PHASE-DOCTOR---\n";

/// What started a setup run. Without `--restart`, setup restarts the daemon only when its install
/// changed or the unit does not already run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupTrigger {
    /// The automatic start: app launch or sign-in autostart.
    Launch,
    /// [다시 시도] on the connection screen or the connection banner (`gate_retry` without a
    /// distro).
    Retry,
    /// [다시 설정] (`redeploy_wsl`).
    Redeploy,
    /// A distro chosen on the connection screen (`gate_retry` with one). Setup already starts
    /// a new daemon on first install and can reuse a current one.
    DistroChoice,
}
impl SetupTrigger {
    /// Only the two user actions force the restart. A daemon that hangs while systemd reports it
    /// active is restarted no other way: an app relaunch finds it running this install.
    pub fn forces_restart(self) -> bool {
        matches!(self, Self::Retry | Self::Redeploy)
    }
}
/// The app shows only failed checks after setup. Optional probes remain available through
/// `devbox doctor`, `devbox doctor --startup` and the settings page's `system.doctor`.
pub const STARTUP_DOCTOR_ARGS: [&str; 3] = ["doctor", "--json", "--launch-check"];
/// `devbox setup` arguments for a run started by `trigger`.
pub fn setup_args(trigger: SetupTrigger) -> &'static [&'static str] {
    if trigger.forces_restart() {
        &["setup", "--json", "--restart"]
    } else {
        &["setup", "--json"]
    }
}
fn install_script_for(channel: AppChannel) -> String {
    let paths = PATHS_SCRIPT.replace("@STORAGE@", channel.config().storage_name);
    format!("{paths}\n{INSTALL_SCRIPT}")
}
fn exec_script_for(channel: AppChannel) -> String {
    let paths = PATHS_SCRIPT.replace("@STORAGE@", channel.config().storage_name);
    format!("{paths}\nexec \"$d/devbox\" \"$@\"")
}
const SETUP_DOCTOR_SCRIPT: &str = r#"case "$1" in
 2) "$d/devbox" "$2" "$3" || exit $?; shift 3;;
 3) "$d/devbox" "$2" "$3" "$4" || exit $?; shift 4;;
 *) exit 61;;
esac
printf '\n---DEVBOX-PHASE-DOCTOR---\n'
exec "$d/devbox" "$@""#;

fn setup_and_doctor_script_for(channel: AppChannel) -> String {
    let paths = PATHS_SCRIPT.replace("@STORAGE@", channel.config().storage_name);
    format!("{paths}\n{SETUP_DOCTOR_SCRIPT}")
}

// The probe cannot install anything without two complete lines from Windows.
// Subshells isolate exec, exit, traps, file descriptors (including the install
// lock), positional parameters and umask exactly like separate WSL calls.
const STARTUP_SCRIPT: &str = r#"set -eu
printf '%s\n' DEVBOX-SHELL/1
(
@SYSTEMD@
) </dev/null >/dev/null
printf '%s\n' DEVBOX-PROBE/1
IFS= read -r sha
IFS= read -r size
(
 set -- "$sha" "$size"
@INSTALL@
)
printf '%s\n' DEVBOX-INSTALLED/1
(
@SETUP@
) </dev/null
# Both commands must have exited successfully before inviting the switch.
# Only a kept launch leaves stdin open. No frame can arrive before the ACK.
printf '\n\000DEVBOX-STARTED/1\n'
IFS= read -r ack || exit 0
[ "$ack" = DEVBOX-START-BRIDGE/1 ] || exit 61
set -- bridge
@EXEC@
"#;

pub fn startup_script() -> String {
    STARTUP_SCRIPT
        .replace("@SYSTEMD@", SYSTEMD_SCRIPT)
        .replace("@INSTALL@", &install_script())
        .replace("@SETUP@", &setup_and_doctor_script())
        .replace("@EXEC@", &exec_script())
}

#[path = "deploy_startup.rs"]
pub mod startup;

#[cfg(all(test, unix))]
#[path = "deploy_startup_tests.rs"]
mod startup_tests;

#[cfg(all(test, unix))]
#[path = "deploy_probe_tests.rs"]
mod probe_tests;

/// Splits a combined `setup + doctor` failure into its original `ReportKind` and phase-local stdout.
pub fn split_setup_doctor_error(error: ShellError) -> (ShellError, ReportKind) {
    match error {
        ShellError::Exit {
            code,
            stdout,
            stderr,
        } => {
            if let Some((_, doctor_stdout)) = stdout.split_once(SETUP_DOCTOR_MARKER) {
                (
                    ShellError::Exit {
                        code,
                        stdout: doctor_stdout.to_owned(),
                        stderr,
                    },
                    ReportKind::Doctor,
                )
            } else {
                (
                    ShellError::Exit {
                        code,
                        stdout,
                        stderr,
                    },
                    ReportKind::Setup,
                )
            }
        }
        other => (other, ReportKind::Setup),
    }
}

/// The script says on stdout, before it reads stdin, what it does with the offered binary:
/// `kept` when the expected binary (`$1`) is already installed, so stdin is never read;
/// `send` when it wants the binary, and then it verifies SHA-256 and publishes it atomically.
/// Optional `$2` (expected byte size, passed on steady-state launches only) enables the fast
/// regular-file/executable/size `stat` verification when `$d/devbox` already links `devbox-$1`;
/// version changes, redeploys (`$2` omitted), and corrupted targets run full `sha256sum`.
/// Damaged existing targets are refused with exit 66 before asking for `send`. After switching
/// `$d/devbox`, older owned `devbox-<sha256>` binaries are pruned to reclaim VHDX space.
const INSTALL_SCRIPT: &str = r#"umask 077
case "$1" in *[!0-9a-f]*|'') exit 61;; esac
[ "${#1}" = 64 ] || exit 61
size="${2-}"
if [ -n "$size" ]; then
 case "$size" in *[!0-9]*|0) exit 61;; esac
fi
[ -d "$root" ] || mkdir -p -- "$root"
[ -d "$root" ] && [ ! -L "$root" ] || exit 62
if [ ! -d "$d" ] && mkdir "$d" 2>/dev/null; then printf '%s\n' 'devbox-desktop-bin-v1' > "$d/.owner"; fi
[ ! -L "$d" ] && [ -d "$d" ] && [ "$(stat -c '%u %a' "$d")" = "$(id -u) 700" ] || exit 63
[ ! -L "$d/.owner" ] && [ -f "$d/.owner" ] && [ "$(cat "$d/.owner")" = devbox-desktop-bin-v1 ] || exit 63
exec 9<"$d"
flock -x -w 15 9
old=
if [ -e "$d/devbox" ] || [ -L "$d/devbox" ]; then
 [ -L "$d/devbox" ] || exit 64
 old=$(readlink "$d/devbox")
 case "$old" in devbox-*) h=${old#devbox-};; *) exit 64;; esac
 case "$h" in *[!0-9a-f]*|'') exit 64;; esac
 [ "${#h}" = 64 ] && [ -f "$d/$old" ] && [ ! -L "$d/$old" ] && [ -x "$d/$old" ] || exit 64
 if [ "$old" = "devbox-$1" ] && [ -n "$size" ]; then
  [ "$(stat -c %s "$d/$old")" = "$size" ] || exit 64
 else
  [ "$(sha256sum "$d/$old" | cut -d ' ' -f1)" = "$h" ] || exit 64
 fi
fi
if [ "$old" = "devbox-$1" ]; then printf '%s\n' kept; exit 0; fi
target="$d/devbox-$1"
if [ -e "$target" ] || [ -L "$target" ]; then
 [ -f "$target" ] && [ ! -L "$target" ] && [ -x "$target" ] && [ "$(sha256sum "$target" | cut -d ' ' -f1)" = "$1" ] || exit 66
 t=$(mktemp -d "$d/.install-XXXXXXXXXX")
 trap 'rm -rf -- "$t"' EXIT HUP INT TERM
 printf '%s\n' kept
else
 t=$(mktemp -d "$d/.install-XXXXXXXXXX")
 trap 'rm -rf -- "$t"' EXIT HUP INT TERM
 printf '%s\n' send
 cat > "$t/binary"
 [ "$(sha256sum "$t/binary" | cut -d ' ' -f1)" = "$1" ] || exit 65
 chmod 755 "$t/binary"
 ln "$t/binary" "$target"
fi
ln -s "devbox-$1" "$t/link"
mv -Tf "$t/link" "$d/devbox"
for f in "$d"/devbox-*; do
 if [ "$f" = "$target" ]; then continue; fi
 base=${f##*/}
 h=${base#devbox-}
 case "$h" in *[!0-9a-f]*|'') continue;; esac
 if [ "${#h}" = 64 ] && [ -f "$f" ] && [ ! -L "$f" ]; then rm -f -- "$f"; fi
done
"#;

/// What the install script did with the offered binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// The installed file already had the expected SHA-256: nothing was sent.
    Kept,
    /// The script asked for the binary, verified it and published it.
    Sent,
}
impl Transfer {
    fn parse(line: &[u8]) -> Option<Self> {
        match line {
            b"kept" => Some(Self::Kept),
            b"send" => Some(Self::Sent),
            _ => None,
        }
    }
    pub fn phase(self) -> StartPhase {
        match self {
            Self::Kept => StartPhase::InstallKept,
            Self::Sent => StartPhase::InstallSent,
        }
    }
}
/// Runs the install script and writes `bytes` to it only after it asks with `send`. Whatever
/// else it says first, stdin is closed unwritten, and only a script that exits 0 after one of
/// its two answers counts as installed.
#[cfg(all(test, unix))]
pub async fn offer(
    command: tokio::process::Command,
    bytes: Vec<u8>,
    deadline: std::time::Duration,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<Transfer, ShellError> {
    offer_lazy(command, deadline, cancel, move || async move { Ok(bytes) }).await
}

/// Like [`offer`], but loads the binary bytes asynchronously only when the script asks for `send`.
pub async fn offer_lazy<L, Fut>(
    command: tokio::process::Command,
    deadline: std::time::Duration,
    cancel: tokio_util::sync::CancellationToken,
    load_bytes: L,
) -> Result<Transfer, ShellError>
where
    L: FnOnce() -> Fut,
    Fut: Future<Output = Result<Vec<u8>, ShellError>>,
{
    let output = process::run_answering_async(command, deadline, cancel, move |line| {
        let send = Transfer::parse(line) == Some(Transfer::Sent);
        async move {
            if send {
                Ok(Some(load_bytes().await?))
            } else {
                Ok(None)
            }
        }
    })
    .await?;
    Transfer::parse(process::first_line(&output.stdout))
        .ok_or_else(|| ShellError::Invalid("WSL 설치 결과를 확인하지 못했습니다".into()))
}

/// [다시 설정]'s failure: the fixed message, with the described failed step as its detail. That
/// is the text the connection screen's [자세히] shows when the same setup fails at launch.
pub fn redeploy_failed(error: ShellError) -> super::connection::IpcError {
    super::connection::IpcError::new("WSL 다시 설정을 완료하지 못했습니다")
        .with_detail(error.to_string())
}
/// Both first launch and explicit redeployment use the same install/setup steps.
pub async fn apply_deployment<I, S, IFut, SFut, E>(install: I, setup: S) -> Result<(), E>
where
    I: FnOnce() -> IFut,
    S: FnOnce() -> SFut,
    IFut: std::future::Future<Output = Result<(), E>>,
    SFut: std::future::Future<Output = Result<(), E>>,
{
    install().await?;
    setup().await
}

#[cfg(all(test, unix))]
#[path = "deploy_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "deploy_install_tests.rs"]
mod install_tests;
