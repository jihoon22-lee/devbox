//! Absolute paths for trusted Windows system binaries and Store App Execution Aliases.
//! Resolving via Win32 directory APIs and `%LOCALAPPDATA%\Microsoft\WindowsApps` avoids
//! `CreateProcessW`'s current-working-directory search for unqualified executable names.
use std::path::{Path, PathBuf};

/// Resolves a Windows system executable under `System32` (on non-Windows tests, returns the name).
pub fn system32_exe(relative: &str) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(dir) = system_directory() {
            return dir.join(relative);
        }
        if let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from)
            && root.is_absolute()
        {
            return root.join("System32").join(relative);
        }
        // Never return an unqualified relative path on Windows (CreateProcessW searches CWD).
        PathBuf::from(r"C:\Windows\System32").join(relative)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(relative)
    }
}

/// Resolves an executable directly under the Windows directory (e.g. `explorer.exe`).
pub fn windows_exe(name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(dir) = windows_directory() {
            return Some(dir.join(name));
        }
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
            .map(|root| root.join(name))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(name))
    }
}

/// Absolute path to `wsl.exe` in `System32`.
pub fn wsl_exe() -> PathBuf {
    system32_exe("wsl.exe")
}

/// Absolute path to Windows PowerShell 5.1 in `System32`.
pub fn powershell_exe() -> PathBuf {
    #[cfg(windows)]
    {
        system32_exe(r"WindowsPowerShell\v1.0\powershell.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("powershell.exe")
    }
}

/// Resolves a Store App Execution Alias (such as `wt.exe` or `winget.exe`) from
/// `%LOCALAPPDATA%\Microsoft\WindowsApps` first, then absolute `PATH` directories only.
/// Returns `None` rather than falling back to an unqualified name that could search CWD.
pub fn windows_app_exe(name: &str) -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    resolve_windows_app(local_app_data.as_deref(), &path_dirs, name)
}

pub(crate) fn resolve_windows_app(
    local_app_data: Option<&Path>,
    path_dirs: &[PathBuf],
    name: &str,
) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['\\', '/', '\0']) || matches!(name, "." | "..") {
        return None;
    }
    let mut candidates = Vec::with_capacity(path_dirs.len() + 1);
    if let Some(local) = local_app_data
        && local.is_absolute()
    {
        candidates.push(local.join("Microsoft").join("WindowsApps").join(name));
    }
    for dir in path_dirs {
        if dir.is_absolute() {
            candidates.push(dir.join(name));
        }
    }
    // Store AppExecLinks are reparse points where `is_file()` can fail before execution;
    // `symlink_metadata` verifies the entry exists without following links or invoking CWD.
    candidates
        .into_iter()
        .find(|candidate| std::fs::symlink_metadata(candidate).is_ok_and(|meta| !meta.is_dir()))
}

#[cfg(windows)]
fn system_directory() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

    query_win_dir(
        // SAFETY: `buf` is a valid writable UTF-16 slice whose length is passed to Win32.
        |buf| unsafe { GetSystemDirectoryW(Some(buf)) },
        |slice| PathBuf::from(OsString::from_wide(slice)),
    )
}

#[cfg(windows)]
fn windows_directory() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;

    query_win_dir(
        // SAFETY: `buf` is a valid writable UTF-16 slice whose length is passed to Win32.
        |buf| unsafe { GetWindowsDirectoryW(Some(buf)) },
        |slice| PathBuf::from(OsString::from_wide(slice)),
    )
}

#[cfg(windows)]
fn query_win_dir(
    mut call: impl FnMut(&mut [u16]) -> u32,
    build: impl FnOnce(&[u16]) -> PathBuf,
) -> Option<PathBuf> {
    let mut buf = vec![0u16; 260];
    let len = call(&mut buf) as usize;
    if len == 0 {
        return None;
    }
    if len < buf.len() {
        return Some(build(&buf[..len]));
    }
    buf.resize(len + 1, 0);
    let len2 = call(&mut buf) as usize;
    if len2 == 0 || len2 >= buf.len() {
        return None;
    }
    Some(build(&buf[..len2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn windows_app_resolution_prefers_windowsapps_and_ignores_relative_path_entries() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "devbox-sysbin-test-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("tempdir");
        let _guard = TempDir(root.clone());
        let local = root.join("local");
        let apps = local.join("Microsoft").join("WindowsApps");
        let other = root.join("other");
        std::fs::create_dir_all(&apps).expect("apps");
        std::fs::create_dir_all(&other).expect("other");
        let app_exe = apps.join("wt.exe");
        let other_exe = other.join("wt.exe");
        std::fs::write(&app_exe, b"alias").expect("app exe");
        std::fs::write(&other_exe, b"other").expect("other exe");

        assert_eq!(
            resolve_windows_app(Some(&local), &[PathBuf::from("."), other.clone()], "wt.exe"),
            Some(app_exe)
        );
        // Without WindowsApps entry, falls back only to absolute PATH dirs, never relative `.`.
        let fallback_only = other.join("winget.exe");
        std::fs::write(&fallback_only, b"winget").expect("winget");
        assert_eq!(
            resolve_windows_app(Some(&local), &[PathBuf::from("."), other], "winget.exe"),
            Some(fallback_only)
        );
        // Rejects path traversal / separators / missing executables.
        assert_eq!(resolve_windows_app(Some(&local), &[], "../wt.exe"), None);
        assert_eq!(resolve_windows_app(Some(&local), &[], "missing.exe"), None);
    }
}
