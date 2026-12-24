//! What Devbox reads before it starts Antigravity.

mod trust;

#[cfg(test)]
mod trust_tests;

pub use trust::{NOTE as TRUST_NOTE, files as trust_files};

use crate::adapter::acp::{self, Initialized, Part, Session};
use crate::adapter::{
    Adapter, ChatFeatures, FolderSettings, Open, Place, Saved, Support, SupportItem, Tool,
    TrustFiles,
};
use crate::model::{Applies, PermissionChoice, SettingKey};
use std::ffi::OsStr;
use std::io;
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

/// Each `Yes` was seen in a recorded trace of `ANTIGRAVITY_MIN_VERSION`. `History` is `No`: the
/// replay of `session/load` looks like new answers, so it is not used.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{No, Unknown, Yes};
    use SupportItem::*;
    [
        (Approval, Yes),
        (Question, Yes),
        (Interrupt, Yes),
        (Steer, Yes),
        (Resume, Yes),
        (History, No),
        (Commands, Yes),
        (Context, Yes),
        (Compact, Yes),
        (Work, Yes),
        (Delegation, Unknown),
    ]
};

/// What lists the models, for the probe.
pub const MODELS_ARGUMENTS: [&str; 1] = ["models"];

/// The options `agy acp` documents.
const ACP_OPTIONS: [&str; 9] = [
    "--add-dir",
    "--agent",
    "--sandbox",
    SKIP,
    "--process-per-session",
    "--ide-mcp-port",
    "--login",
    "--log-file",
    "--disable-telemetry",
];

/// Options of the profile's command that a conversation does not use, each once, with whether it
/// is about rights. `agy` says nothing about them: `--model`, `--effort` and `--mode` are dropped
/// without a word.
pub fn ignored(words: &[String]) -> Vec<(String, bool)> {
    let mut ignored: Vec<(String, bool)> = Vec::new();
    for word in words.iter().filter(|word| word.starts_with('-')) {
        let name = word.split('=').next().unwrap_or(word);
        if !ACP_OPTIONS.contains(&name) && ignored.iter().all(|(known, _)| known != name) {
            ignored.push((name.into(), name == "--mode"));
        }
    }
    ignored
}

pub struct Antigravity;

impl Tool for Antigravity {
    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
        }
    }

    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        acp::recall(open);
        recall(open, place);
        Ok(())
    }

    fn reads_folder_again(&self, _open: &Open) -> bool {
        true
    }

    fn arguments(&self, _open: &Open) -> Vec<String> {
        vec!["acp".into(), "--process-per-session".into()]
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust_files(place)
    }

    fn permissions(
        &self,
        trust: FolderSettings,
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        permissions(trust, shown, command)
    }

    fn applies(&self, _key: SettingKey, _value: Option<&str>) -> Applies {
        Applies::ByItself
    }

    fn resume_proven(&self) -> Option<&'static str> {
        None
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session::new(&Antigravity, open))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        Some(Box::new(Session::load(&Antigravity, saved)?))
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }
}

impl Part for Antigravity {
    fn needs(&self) -> Option<&'static str> {
        Some(ANTIGRAVITY_MIN_VERSION)
    }

    fn steers(&self, _told: &Initialized) -> bool {
        true
    }

    fn works(&self, _told: &Initialized) -> bool {
        true
    }

    fn lists_first(&self) -> bool {
        true
    }
}
