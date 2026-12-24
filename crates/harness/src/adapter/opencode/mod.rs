//! What Devbox reads and sets before it starts OpenCode.

mod environment;
mod own;
mod trust;

#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod trust_tests;

pub use environment::environment;
pub use trust::files as trust_files;

use crate::adapter::FolderSettings;
use crate::model::PermissionChoice;

pub const OPENCODE_MIN_VERSION: &str = "2.6.3";
/// The one permission Devbox can hold OpenCode to: everything but reading and searching inside the
/// folder is asked.
pub const ASK: &str = "ask";

const DISABLE_PROJECT: &str = "OPENCODE_DISABLE_PROJECT_CONFIG";
const CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

/// The command sets a variable of ours itself, and `name=value command` wins over what we give.
/// Looked for as text: this is no shell.
fn overrides(command: &str) -> bool {
    command.contains(DISABLE_PROJECT) || command.contains(CONTENT)
}

/// Empty when the folder's plugins could approve in the user's place, or the command decides.
pub fn permissions(trust: FolderSettings, command: &str) -> Vec<PermissionChoice> {
    if trust == FolderSettings::Use || overrides(command) {
        return Vec::new();
    }
    vec![PermissionChoice {
        value: ASK.into(),
        label: "실행 전에 묻기".into(),
        note: "폴더 안의 파일을 읽고 찾는 것 말고는 모두 먼저 묻습니다. 이 폴더와 위 폴더의 \
               OpenCode 설정은 쓰지 않습니다. OpenCode에서 항상 허용하기로 저장한 것과 내가 만든 \
               에이전트에 따로 허용해 둔 것은 묻지 않습니다. 내가 만든 에이전트로 하던 대화는 \
               build 에이전트로 바뀝니다."
            .into(),
    }]
}
