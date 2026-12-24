//! The empty folder of Devbox a tool is started in when it would read files of the work folder
//! without being asked.

use crate::command_path::leans_on_folder;
use devbox_harness::adapter::{self, Family, FolderSettings};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// Said of a command that is [`misplaced`].
pub(super) const MISPLACED: &str = "이 명령은 시작한 폴더에 따라 달라져서 omp 대화에는 쓸 수 없습니다. 설정에서 전체 경로로 적어 주세요.";

/// Whether the tool may be started in the empty folder and its command would name something else
/// there than in the work folder.
pub(super) fn misplaced(family: Family, command: &str) -> bool {
    use FolderSettings::{NotAsked, Use, Without};
    let tool = adapter::tool(family);
    let apart = [Use, Without, NotAsked].map(|trust| tool.start_apart(trust));
    apart.contains(&true) && leans_on_folder(command)
}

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
    match crate::folder::create_private(&folder) {
        Ok(()) => {}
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
