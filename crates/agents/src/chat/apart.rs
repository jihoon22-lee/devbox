//! The empty folder of Devbox a tool is started in when it would read files of the work folder
//! without being asked.

use std::{
    fs::{self, DirBuilder},
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// `<data_dir>/agent-apart`, made when it is missing and checked when it is there. Nothing in it
/// is removed: who put it there and why is unknown. An error is the sentence for the screen.
pub(super) fn ready(data_dir: &Path) -> Result<PathBuf, String> {
    let folder = data_dir.join("agent-apart");
    let unprepared = || {
        format!(
            "빈 폴더를 준비하지 못했습니다. 이 경로를 확인하세요: {}",
            folder.display()
        )
    };
    match DirBuilder::new().mode(0o700).create(&folder) {
        // The umask may have taken the owner's bits.
        Ok(()) => fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))
            .map_err(|_| unprepared())?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(_) => return Err(unprepared()),
    }
    let found = fs::symlink_metadata(&folder).map_err(|_| unprepared())?;
    if !found.is_dir()
        || found.uid() != devbox_harness::client::own_uid()
        || found.mode() & 0o022 != 0
    {
        return Err(unprepared());
    }
    let mut entries = fs::read_dir(&folder).map_err(|_| unprepared())?;
    if entries.next().is_some() {
        return Err(format!(
            "비어 있어야 하는 폴더에 파일이 있습니다. 파일을 옮기세요: {}",
            folder.display()
        ));
    }
    Ok(folder)
}

/// `||` and not `&&`: after a `;` in the tool's line the rest would run in the work folder.
pub(super) fn line(folder: &Path, tool: &str) -> String {
    let folder = crate::plan::sh_quote(&folder.to_string_lossy());
    format!("cd {folder} || exit; {tool}")
}
