//! Allowlisted login-shell environment file parsing, publishing, and refresh.
use std::io::Write;
use std::path::Path;
use std::time::Duration;

pub const MARKER: &str = "# Managed by devbox setup\n";

const ALLOWED: &[&str] = &[
    "PATH",
    "LANG",
    "NVM_DIR",
    "NVM_BIN",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "GOPATH",
    "PNPM_HOME",
    "BUN_INSTALL",
    "DENO_INSTALL",
    "JAVA_HOME",
    "EDITOR",
    "SHELL",
    "TZ",
];

pub(crate) fn is_allowed_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && (ALLOWED.contains(&key) || key.starts_with("LC_"))
}

pub fn capture_env(raw: &[u8]) -> String {
    let mut entries = std::collections::BTreeMap::new();
    for entry in raw.split(|b| *b == 0) {
        let Ok(entry) = std::str::from_utf8(entry) else {
            continue;
        };
        let Some((k, v)) = entry.split_once('=') else {
            continue;
        };
        if !is_allowed_key(k) || v.chars().any(char::is_control) {
            continue;
        }
        entries.insert(k, v);
    }
    entries
        .into_iter()
        .map(|(k, v)| format!("{k}=\"{}\"\n", v.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect()
}

/// Decode systemd EnvironmentFile= values (double-quoted, single-quoted, or unquoted) without shell expansion.
pub fn env_path(text: &str) -> Option<String> {
    let value = text
        .lines()
        .map(str::trim_start)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .filter_map(|l| l.strip_prefix("PATH="))
        .next_back()?;
    let out = decode_value(value)?;
    if !out
        .split(':')
        .any(|s| !s.is_empty() && Path::new(s).is_absolute())
    {
        return None;
    }
    Some(out)
}

fn decode_value(value: &str) -> Option<String> {
    let value = value
        .strip_suffix('\r')
        .unwrap_or(value)
        .trim_matches(|c| matches!(c, ' ' | '\t'));
    if value.starts_with('"') {
        let quoted = value.strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    let n = chars.next()?;
                    if !matches!(n, '\\' | '"' | '$' | '`') {
                        out.push('\\');
                    }
                    out.push(n);
                }
                '"' => return None,
                _ => out.push(c),
            }
        }
        return (!out.chars().any(char::is_control)).then_some(out);
    }
    if value.starts_with('\'') {
        let quoted = value.strip_prefix('\'')?.strip_suffix('\'')?;
        if quoted.contains('\'') || quoted.chars().any(char::is_control) {
            return None;
        }
        return Some(quoted.to_owned());
    }
    if value.contains('"') || value.contains('\'') || value.chars().any(char::is_control) {
        return None;
    }
    Some(value.to_owned())
}

/// The allowlisted variables of an env file, decoded; the last line for a key wins
/// (and an invalid later line clears any earlier value for that key).
pub fn env_entries(text: &str) -> std::collections::BTreeMap<&str, String> {
    let mut entries = std::collections::BTreeMap::new();
    for line in text
        .lines()
        .map(str::trim_start)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
    {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !is_allowed_key(key) {
            continue;
        }
        match decode_value(value) {
            Some(decoded) => {
                entries.insert(key, decoded);
            }
            None => {
                entries.remove(key);
            }
        }
    }
    entries
}

/// What changed between two env files: a new value to set, or `None` for a removed key.
pub fn env_changes(before: &str, after: &str) -> Vec<(String, Option<String>)> {
    let (before, after) = (env_entries(before), env_entries(after));
    let mut changes: std::collections::BTreeMap<&str, Option<String>> = after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(*value))
        .map(|(key, value)| (*key, Some(value.clone())))
        .collect();
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        changes.insert(*key, None);
    }
    changes
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// Refuse symlinks at every parent boundary before creating directories.
pub fn safe_dir(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && parent != path
    {
        safe_dir(parent)?;
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(std::io::Error::other("unsafe directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(path),
        Err(e) => Err(e),
    }
}

const MAX_ENV_BYTES: u64 = 256 * 1024;

fn read_existing(path: &Path) -> std::io::Result<Option<(std::fs::Metadata, Vec<u8>)>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => {
            let m = file.metadata()?;
            if !m.is_file() || m.len() > MAX_ENV_BYTES {
                return Err(std::io::Error::other("refusing foreign file or symlink"));
            }
            let mut existing = Vec::new();
            file.take(MAX_ENV_BYTES + 1).read_to_end(&mut existing)?;
            if existing.len() as u64 > MAX_ENV_BYTES {
                return Err(std::io::Error::other("refusing foreign file or symlink"));
            }
            Ok(Some((m, existing)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            Err(std::io::Error::other("refusing foreign file or symlink"))
        }
        Err(e) => Err(e),
    }
}

/// Publishes `body` as a private file and returns whether it changed. A private file that
/// already holds exactly `body` is left as it is.
pub fn publish(path: &Path, body: &str, managed: bool) -> std::io::Result<bool> {
    publish_with(path, body, managed, || Ok(()))
}

/// Runs the journal hook only for a change, before the new file becomes visible.
pub fn publish_with(
    path: &Path,
    body: &str,
    managed: bool,
    before_change: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<bool> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    safe_dir(
        path.parent()
            .ok_or_else(|| std::io::Error::other("missing parent"))?,
    )?;
    if let Some((m, existing)) = read_existing(path)? {
        if managed && !existing.starts_with(MARKER.as_bytes()) {
            return Err(std::io::Error::other("refusing foreign file or symlink"));
        }
        if m.permissions().mode() & 0o777 == 0o600 && existing == body.as_bytes() {
            return Ok(false);
        }
    }
    before_change()?;
    let temp = path.with_file_name(format!(".devbox-{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    let _ = std::fs::remove_file(temp);
    result.map(|()| true)
}

pub async fn command(cmd: &str, args: &[&str]) -> Result<std::process::Output, String> {
    devbox_core::systemd::command(cmd, args)
        .await
        .map_err(|error| error.to_string())
}

#[allow(async_fn_in_trait)]
pub trait Runner {
    async fn run(&self, cmd: &str, args: &[&str]) -> Result<Vec<u8>, String>;
    /// [`Runner::run`] for a call that may take up to `limit`.
    async fn run_within(
        &self,
        cmd: &str,
        args: &[&str],
        _limit: Duration,
    ) -> Result<Vec<u8>, String> {
        self.run(cmd, args).await
    }
    /// Where the running daemon's executable is read: `<proc>/<MainPID>/exe`.
    fn proc(&self) -> &Path {
        Path::new("/proc")
    }
}

pub struct OsRunner;
impl Runner for OsRunner {
    async fn run(&self, cmd: &str, args: &[&str]) -> Result<Vec<u8>, String> {
        command(cmd, args).await.map(|out| out.stdout)
    }
    async fn run_within(
        &self,
        cmd: &str,
        args: &[&str],
        limit: Duration,
    ) -> Result<Vec<u8>, String> {
        devbox_core::systemd::command_within(cmd, args, limit)
            .await
            .map(|out| out.stdout)
            .map_err(|error| error.to_string())
    }
}

/// Captures the login shell's environment again and returns what changed in the env file.
pub async fn refresh_env_changes(
    paths: &devbox_core::Paths,
    runner: &impl Runner,
) -> Result<Vec<(String, Option<String>)>, String> {
    // A missing or unreadable old file means every captured key is new; never follow symlinks or read unboundedly.
    let before = read_existing(&paths.instance_config_dir.join("env"))
        .ok()
        .flatten()
        .and_then(|(_, bytes)| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let (after, _) = refresh_with(paths, runner).await?;
    Ok(env_changes(&before, &after))
}

/// Captures the login environment into the env file; returns its text and whether it changed.
pub async fn refresh_with(
    paths: &devbox_core::Paths,
    runner: &impl Runner,
) -> Result<(String, bool), String> {
    let text = login_env(runner).await?;
    let changed =
        publish(&paths.instance_config_dir.join("env"), &text, false).map_err(|e| e.to_string())?;
    Ok((text, changed))
}

pub async fn login_env(runner: &impl Runner) -> Result<String, String> {
    let raw = runner.run("bash", &["-lc", "env -0"]).await?;
    let text = capture_env(&raw);
    if env_path(&text).is_none() {
        return Err("captured PATH has no absolute entry".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_roundtrip_and_rejects_injection() {
        let text =
            capture_env(b"PATH=/usr/bin\0LANG=a\"b\\c$d\0LC_X\nPATH=evil\0GITHUB_TOKEN=secret\0");
        assert_eq!(env_path(&text).as_deref(), Some("/usr/bin"));
        assert!(text.contains("LANG=\"a\\\"b\\\\c$d\""));
        assert!(!text.contains("evil"));
        assert!(!text.contains("secret"));
        assert!(env_path("PATH=\"\"").is_none());
    }

    #[test]
    fn the_wrappers_folder_is_never_captured() {
        // The file wins over a unit's `Environment=`, so it must not carry this name.
        let name = devbox_runtime::launch::SAVED_FOLDER_ENV;
        let raw = format!("PATH=/usr/bin\0{name}=/elsewhere\0");
        assert_eq!(capture_env(raw.as_bytes()), "PATH=\"/usr/bin\"\n");
    }

    #[test]
    fn decodes_unquoted_and_single_quoted_environment_file_values() {
        assert_eq!(
            env_path("# comment\nPATH=/usr/local/bin:/usr/bin\n").as_deref(),
            Some("/usr/local/bin:/usr/bin")
        );
        assert_eq!(
            env_path("PATH='/usr/bin:/bin'\r\n").as_deref(),
            Some("/usr/bin:/bin")
        );
        let entries = env_entries("# comment\n; alt\nPATH=/usr/bin\nLANG='en_US.UTF-8'\nTZ=UTC\n");
        assert_eq!(entries.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert_eq!(entries.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
        assert_eq!(entries.get("TZ").map(String::as_str), Some("UTC"));
        assert_eq!(
            env_path("PATH= \"/usr/bin\" \n").as_deref(),
            Some("/usr/bin")
        );
        let overridden = env_entries("LANG=\"C\"\nLANG=\"bad\"trailing\nLC_-u=bad\n");
        assert!(!overridden.contains_key("LANG"));
        assert!(overridden.is_empty());
        assert!(env_path("PATH=\"/bin\"trailing").is_none());
        assert!(env_path("PATH='/bin'trailing").is_none());
        assert!(env_path("PATH=/bin\"bad").is_none());
        assert!(env_path("PATH=/bin\x07").is_none());
    }
}
