//! Which files of a folder OpenCode would run or take permissions from. It reads every level up
//! to `/`, asking nothing, so a file missed here is a program that runs unasked.

use super::command::start;
use super::home;
use crate::adapter::found::Found;
use crate::adapter::{Place, TrustFiles};
use std::fs;
use std::io;

/// Of `.opencode`: what is directly in them is run, or changes what an agent may do.
pub(super) const FOLDERS: [&str; 10] = [
    "plugin", "plugins", "command", "commands", "agent", "agents", "mode", "modes", "tool", "tools",
];
pub(super) const SETTINGS: [&str; 2] = ["opencode.json", "opencode.jsonc"];

pub(super) const COMMAND: &str = "프로필의 명령이 OpenCode의 설정을 바꿀 수 있어 이 폴더의 설정을 빼고 시작할 수 없습니다. OpenCode의 설정에서 허용한 것도 먼저 물을 수 있습니다.";
/// For a command that sets a variable of ours itself.
pub(super) const OWN_VARIABLE: &str = "프로필의 명령이 OpenCode의 설정을 바꿀 수 있어 이 폴더의 설정을 빼고 시작할 수 없습니다. 무엇을 먼저 물을지는 OpenCode의 설정이 정합니다.";
pub(super) const HOME: &str = "이 폴더의 설정을 빼면 홈 폴더의 OpenCode 설정이 막아 둔 것까지 풀릴 수 있어 빼고 시작할 수 없습니다.";

/// Why the folder's settings cannot be left out.
fn note(place: &Place<'_>) -> Option<&'static str> {
    let command = start(place.command);
    if command.overrides() {
        Some(OWN_VARIABLE)
    } else if !command.itself {
        Some(COMMAND)
    } else {
        home::dropped(place).lost.then_some(HOME)
    }
}

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    let mut found = Found::default();
    // The settings in the user's home are the user's own.
    for level in place.folder.ancestors().filter(|level| *level != home) {
        for name in SETTINGS {
            found.file(level.join(name))?;
        }
        let own = level.join(".opencode");
        if !found.enter(&own)? {
            continue;
        }
        for name in SETTINGS.into_iter().chain(["package.json"]) {
            found.file(own.join(name))?;
        }
        for name in FOLDERS {
            found.entries(&own.join(name))?;
        }
    }
    let note = note(place);
    Ok(TrustFiles {
        unresolved: Vec::new(),
        ask_each_time: false,
        files: found.into_files(),
        without: note.is_none(),
        note: note.map(str::to_owned),
    })
}
