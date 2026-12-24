//! What Devbox reads before it starts Antigravity.

mod trust;

#[cfg(test)]
mod trust_tests;

pub use trust::{NOTE as TRUST_NOTE, files as trust_files};

use crate::adapter::{FolderSettings, Open, Place};
use crate::model::PermissionChoice;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const ANTIGRAVITY_MIN_VERSION: &str = "1.6.3";
/// In the profile's command it turns every question off. `recall` stores it as the chosen
/// permission.
pub const SKIP: &str = "--dangerously-skip-permissions";

const CHOICES: [(&str, &str, &str); 3] = [
    (
        "plan",
        "계획 먼저",
        "계획부터 세우게 합니다. 읽기 전용은 아닙니다. 파일을 바꾸거나 명령을 실행할 때는 \
         묻습니다. Antigravity 설정에서 허용해 둔 것은 묻지 않습니다.",
    ),
    (
        "default",
        "실행 전에 묻기",
        "Antigravity 설정에서 허용해 둔 것은 묻지 않습니다.",
    ),
    (
        "accept-edits",
        "폴더 안 수정은 묻지 않기",
        "명령은 먼저 묻습니다. Antigravity 설정에서 허용해 둔 명령은 묻지 않습니다. 폴더 안의 훅 \
         파일을 고치면 그 훅은 묻지 않고 실행됩니다.",
    ),
];

/// Empty when the command asks nothing, or the folder's settings may hold a hook: a hook can
/// approve in the user's place and rewrite a command.
pub fn permissions(
    trust: FolderSettings,
    shown: &[PathBuf],
    command: &str,
) -> Vec<PermissionChoice> {
    let hooks = trust == FolderSettings::Use && !shown.iter().all(|file| servers_only(file));
    if hooks || command.contains(SKIP) {
        return Vec::new();
    }
    CHOICES
        .iter()
        .map(|&(value, label, note)| PermissionChoice {
            value: value.into(),
            label: label.into(),
            note: note.into(),
        })
        .collect()
}

/// An `mcp_config.json` directly in one of the four folders: the one file that holds no hook.
fn servers_only(file: &Path) -> bool {
    file.file_name() == Some(OsStr::new("mcp_config.json"))
        && file
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|folder| trust::FOLDERS.iter().any(|own| folder == OsStr::new(own)))
}

/// The tool says `default` when the command skips every question, so this has to remember it.
pub fn recall(open: &mut Open, place: &Place<'_>) {
    if place.command.contains(SKIP) {
        open.settings.permission = Some(SKIP.into());
    }
}
