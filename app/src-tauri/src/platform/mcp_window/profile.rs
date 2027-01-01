//! The isolated controller has a unique user-data folder and an InPrivate
//! profile. Never let the loader select the main application's profile instead.
use std::{
    fs,
    io::ErrorKind,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::PathBuf,
    time::Duration,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, take_pwstr};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
        },
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        UI::Shell::GetCurrentProcessExplicitAppUserModelID,
    },
    core::{Error, HSTRING, Interface, PWSTR, Result},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

fn overrides() -> bool {
    if [
        "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
        "WEBVIEW2_USER_DATA_FOLDER",
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "WEBVIEW2_CHANNEL_SEARCH_KIND",
        "WEBVIEW2_RELEASE_CHANNELS",
        "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
        "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
        "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some())
    {
        return true;
    }
    let Some(exe) = std::env::current_exe()
        .ok()
        .and_then(|path| path.file_name()?.to_str().map(str::to_owned))
    else {
        return true;
    };
    let mut names = vec![exe, "*".into()];
    // SAFETY: the optional shell result is allocated with CoTaskMemAlloc.
    if let Ok(app_id) = unsafe { GetCurrentProcessExplicitAppUserModelID() } {
        names.push(take_pwstr(app_id));
    }
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let root = RegKey::predef(hive);
        for setting in [
            "UserDataFolder",
            "BrowserExecutableFolder",
            "AdditionalBrowserArguments",
            "ChannelSearchKind",
            "ReleaseChannels",
        ] {
            let path = format!(r"Software\Policies\Microsoft\Edge\WebView2\{setting}");
            let key = match root.open_subkey(path) {
                Ok(key) => key,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => return true,
            };
            if names.iter().any(
                |name| !matches!(key.get_raw_value(name),Err(e) if e.kind()==ErrorKind::NotFound),
            ) {
                return true;
            }
        }
    }
    false
}

#[derive(Default)]
pub(super) struct Profile {
    directory: Option<Folder>,
    process: Option<HANDLE>,
    requested: bool,
}

impl Profile {
    pub(super) fn prepare(&mut self) -> Result<HSTRING> {
        if overrides() {
            return Err(E_FAIL.into());
        }
        let folder = tempfile::Builder::new()
            .prefix("Devbox-MCP-")
            .rand_bytes(20)
            .tempdir()
            .map_err(|_| Error::from(E_FAIL))?;
        let owner = Folder::read(folder.path().to_path_buf()).map_err(|_| Error::from(E_FAIL))?;
        let folder_name = folder.path().to_str().ok_or_else(|| Error::from(E_FAIL))?;
        let name = HSTRING::from(folder_name);
        let _ = folder.keep();
        self.directory = Some(owner);
        Ok(name)
    }

    /// The environment may have started a browser even if a later callback
    /// never delivers the controller that would expose its process handle.
    pub(super) fn requested(&mut self) {
        self.requested = true;
    }

    pub(super) fn confirm(&self, environment: &ICoreWebView2Environment) -> Result<()> {
        let path = &self
            .directory
            .as_ref()
            .ok_or_else(|| Error::from(E_FAIL))?
            .path;
        let mut folder = PWSTR::null();
        // SAFETY: this is the creating STA, and the output pointer is writable.
        unsafe {
            environment
                .cast::<ICoreWebView2Environment7>()?
                .UserDataFolder(&mut folder)?;
        }
        let selected = take_pwstr(folder);
        let canonical = fs::canonicalize(path).map_err(|_| Error::from(E_FAIL))?;
        if fs::canonicalize(selected).map_err(|_| Error::from(E_FAIL))? != canonical {
            return Err(E_FAIL.into());
        }
        Ok(())
    }

    pub(super) fn track(&mut self, view: &ICoreWebView2) -> Result<()> {
        let mut pid = 0;
        // SAFETY: acquire a wait-only handle while this private browser is
        // alive. Never look the PID up again or terminate a process by number.
        unsafe {
            view.BrowserProcessId(&mut pid)?;
            self.process = Some(OpenProcess(PROCESS_SYNCHRONIZE, false, pid)?);
        }
        Ok(())
    }
}

/// A random path alone is insufficient ownership if a different directory
/// has been moved there between closing the controller and releasing its locks.
#[derive(PartialEq)]
struct Folder {
    path: PathBuf,
    volume: u32,
    index: u64,
    created: u64,
}
impl Folder {
    fn read(path: PathBuf) -> std::io::Result<Self> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed file handle stays open for this query.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(std::io::Error::other)?;
        let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
        if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0
            || index == 0
        {
            return Err(std::io::Error::other("unverified profile directory"));
        }
        let time = info.ftCreationTime;
        let created = ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
        Ok(Self {
            path,
            volume: info.dwVolumeSerialNumber,
            index,
            created,
        })
    }
    fn remove(&self) -> bool {
        match Self::read(self.path.clone()) {
            Ok(current) if current == *self => {
                let _ = fs::remove_dir_all(&self.path);
                matches!(fs::symlink_metadata(&self.path),Err(e) if e.kind()==ErrorKind::NotFound)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => true,
            _ => false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Cleanup {
    pub stopped: bool,
    pub removed: bool,
}
impl Profile {
    pub(super) fn cleanup(&mut self) -> Cleanup {
        let deadline = std::time::Instant::now() + Duration::from_millis(3700);
        let untracked = self.process.is_none();
        let stopped = if let Some(process) = self.process.take() {
            // SAFETY: a stable wait-only handle opened while this browser was
            // alive. Do not look up a reused PID and never kill any process.
            unsafe {
                let result = WaitForSingleObject(process, 3200);
                let _ = CloseHandle(process);
                result == WAIT_OBJECT_0
            }
        } else {
            !self.requested
        };
        let Some(directory) = self.directory.take() else {
            return Cleanup {
                stopped,
                removed: true,
            };
        };
        if stopped || untracked {
            loop {
                if directory.remove() {
                    return Cleanup {
                        stopped,
                        removed: true,
                    };
                }
                if std::time::Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Cleanup {
            stopped,
            removed: false,
        }
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if self.directory.is_some() || self.process.is_some() {
            let _ = self.cleanup();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_handle_cannot_certify_browser_exit_after_startup_was_requested() {
        let dir = tempfile::tempdir().expect("owned profile");
        let mut profile = Profile {
            directory: Some(Folder::read(dir.keep()).expect("identity")),
            process: None,
            requested: false,
        };
        profile.requested();
        assert_eq!(
            profile.cleanup(),
            Cleanup {
                stopped: false,
                removed: true
            }
        );
        assert_eq!(
            Profile::default().cleanup(),
            Cleanup {
                stopped: true,
                removed: true
            }
        );
    }

    #[test]
    fn cleanup_checks_original_directory_identity_and_actual_absence() {
        let root = tempfile::tempdir().expect("owned parent");
        let path = root.path().join("profile");
        fs::create_dir(&path).expect("owned profile");
        let folder = Folder::read(path.clone()).expect("file ID");
        let previous = root.path().join("moved");
        fs::rename(&path, &previous).expect("move");
        fs::create_dir(&path).expect("replacement");
        fs::write(path.join("keep"), b"user").expect("keep");
        assert!(!folder.remove());
        assert!(path.join("keep").is_file());
        let moved = Folder::read(previous.clone()).expect("new ownership");
        assert!(moved.remove());
        assert!(!previous.exists());
        assert!(moved.remove());
    }
}
