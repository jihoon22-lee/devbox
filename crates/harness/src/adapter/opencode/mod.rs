//! What Devbox reads and sets before it starts OpenCode.

mod calls;
mod denials;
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

use crate::adapter::acp::{
    self, Asked, AvailableCommand, Call, Child, ErrorReply, Holds, Initialized, NotTaken, Part,
    Remark, Retry, SIGN_IN, Session, Steering,
};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{
    Adapter, ChatFeatures, FailReason, FolderSettings, Helper, Open, Place, Saved, Support,
    SupportItem, Tool, TrustFiles,
};
use crate::model::{Applies, PermissionChoice, ReportedPermission, SettingKey};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const OPENCODE_MIN_VERSION: &str = "2.6.3";
/// The one permission Devbox can hold OpenCode to: everything but reading and searching inside the
/// folder is asked.
pub const ASK: &str = "ask";

const DISABLE_PROJECT: &str = "OPENCODE_DISABLE_PROJECT_CONFIG";
/// The newer name, which wins over the other one.
const PROJECT_DISABLE: &str = "OPENCODE_CONFIG_PROJECT_DISABLE";
const CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

/// Its settings win over the variable. The tests of this crate look at no file of the PC.
const SYSTEM: &str = if cfg!(test) {
    "/nonexistent-in-tests"
} else {
    "/etc/opencode"
};

/// The command sets a variable of ours itself, and `name=value command` wins over what we give.
/// Looked for as text: this is no shell.
fn overrides(command: &str) -> bool {
    [DISABLE_PROJECT, PROJECT_DISABLE, CONTENT]
        .iter()
        .any(|name| command.contains(name))
}

/// The variables that say where OpenCode's settings are.
const MOVING: [&str; 4] = [
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "HOME",
];

/// The command sends OpenCode to other settings than those read here: it sets one of [`MOVING`]
/// (the whole name, then `=`) or takes it away with `unset` or `env`. Reading it, as in
/// `$HOME/bin/opencode`, moves nothing. Looked for as text: this is no shell.
fn moves_settings(command: &str) -> bool {
    let assigned = MOVING.iter().any(|name| {
        command.match_indices(name).any(|(at, _)| {
            command[at + name.len()..].starts_with('=')
                && !command[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
    });
    assigned
        || command
            .split([';', '&', '|', '(', ')', '`', '\n'])
            .any(takes_away)
}

/// One simple command unsets one of [`MOVING`], or starts another with an empty environment.
fn takes_away(command: &str) -> bool {
    let moving = |name: &str| MOVING.contains(&name);
    let mut words = command
        .split(|c: char| c.is_whitespace() || c == '\'' || c == '"')
        .filter(|word| !word.is_empty());
    while let Some(word) = words.next() {
        if word == "unset" {
            return words.any(moving);
        }
        if word != "env" && !word.ends_with("/env") {
            continue;
        }
        // Its options and assignments, up to the command it starts.
        while let Some(word) = words.next() {
            if let Some(long) = word.strip_prefix("--") {
                let (option, value) = match long.split_once('=') {
                    Some((option, value)) => (option, Some(value)),
                    None => (long, None),
                };
                if option == "ignore-environment"
                    || option == "unset" && value.or_else(|| words.next()).is_some_and(moving)
                {
                    return true;
                }
            } else if let Some(mut short) = word.strip_prefix('-') {
                if short.is_empty() {
                    return true;
                }
                while let Some(option) = short.chars().next() {
                    short = &short[option.len_utf8()..];
                    let mut value = || {
                        Some(short)
                            .filter(|v| !v.is_empty())
                            .or_else(|| words.next())
                    };
                    match option {
                        'i' => return true,
                        'u' if value().is_some_and(moving) => return true,
                        'C' => _ = value(),
                        'u' => {}
                        _ => continue,
                    }
                    break;
                }
            } else if !word.contains('=') {
                break;
            }
        }
    }
    false
}

/// A settings or agent file of the system is there, or cannot be looked at.
fn system_decides(system: &Path) -> bool {
    trust::SETTINGS
        .iter()
        .any(|name| !matches!(seen(&system.join(name)), Ok(Seen::Absent)))
        || ["agent", "agents", "mode", "modes"].iter().any(|name| {
            match std::fs::read_dir(system.join(name)) {
                Ok(mut entries) => entries.next().is_some(),
                Err(error) => error.kind() != io::ErrorKind::NotFound,
            }
        })
}

/// Empty when the folder's plugins could approve in the user's place, or the command or the system
/// decides.
pub fn permissions(trust: FolderSettings, command: &str) -> Vec<PermissionChoice> {
    permissions_in(Path::new(SYSTEM), trust, command)
}

fn permissions_in(system: &Path, trust: FolderSettings, command: &str) -> Vec<PermissionChoice> {
    if trust == FolderSettings::Use
        || overrides(command)
        || moves_settings(command)
        || system_decides(system)
    {
        return Vec::new();
    }
    vec![PermissionChoice {
        value: ASK.into(),
        label: "실행 전에 묻기".into(),
        note: "폴더 안의 파일을 읽고 찾는 것 말고는 모두 먼저 묻습니다. 이 폴더와 위 폴더의 \
               OpenCode 설정은 쓰지 않습니다. OpenCode에서 항상 허용하기로 저장한 것과 내가 만든 \
               에이전트에 따로 허용해 둔 것은 묻지 않을 수 있습니다. 내가 만든 에이전트로 하던 \
               대화는 build 에이전트로 바뀝니다."
            .into(),
    }]
}

/// Each `Yes` was seen in a recorded trace of `OPENCODE_MIN_VERSION`. `History` is `No`: the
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

/// What `opencode models` needs to leave no server behind, for the probe.
pub const MODELS_ARGUMENTS: [&str; 2] = ["models", "--standalone"];

/// The first start in an empty data folder took 4 to 14 seconds.
pub fn probe_limit() -> Duration {
    Duration::from_secs(30)
}

/// Options of the profile's command that a conversation does not use, each with whether it is
/// about rights. There are none: an option `acp` does not know ends the tool with its name.
pub fn ignored(_words: &[String]) -> Vec<(String, bool)> {
    Vec::new()
}

pub struct OpenCode;

impl Tool for OpenCode {
    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
        }
    }

    fn recall(&self, open: &mut Open, _place: &Place<'_>) -> io::Result<()> {
        acp::recall(open);
        Ok(())
    }

    fn environment(
        &self,
        place: &Place<'_>,
        open: &Open,
    ) -> io::Result<Vec<(&'static str, String)>> {
        environment(place, open)
    }

    fn helpers(&self) -> &'static [Helper] {
        &[Helper {
            name: "opencode-pty",
            children: false,
            work: None,
        }]
    }

    /// Asking and leaving the folder out set a variable that keeps the files from being read.
    fn reads_folder_again(&self, open: &Open) -> bool {
        let asks = open.settings.permission.as_deref() == Some(ASK);
        !asks && open.trust != FolderSettings::Without
    }

    fn arguments(&self, _open: &Open) -> Vec<String> {
        vec!["acp".into()]
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust_files(place)
    }

    fn permissions(
        &self,
        trust: FolderSettings,
        _shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        permissions(trust, command)
    }

    fn applies(&self, key: SettingKey, _value: Option<&str>) -> Applies {
        match key {
            SettingKey::Model | SettingKey::Effort => Applies::ByItself,
            SettingKey::Permission => Applies::Reopen,
        }
    }

    fn resume_proven(&self) -> Option<&'static str> {
        None
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session::new(&OpenCode, open))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        Some(Box::new(Session::load(&OpenCode, saved)?))
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }
}

/// Whether the JSON at `pointer` inside a `_meta` is true.
fn said(meta: Option<&RawValue>, pointer: &str) -> bool {
    let meta: Option<Value> = meta.and_then(|meta| serde_json::from_str(meta.get()).ok());
    meta.is_some_and(|meta| meta.pointer(pointer) == Some(&Value::Bool(true)))
}

impl Part for OpenCode {
    fn needs(&self) -> Option<&'static str> {
        Some(OPENCODE_MIN_VERSION)
    }

    fn announce(&self) -> Map<String, Value> {
        Map::from_iter([
            ("session".into(), json!({"compaction": {}})),
            (
                "_meta".into(),
                json!({"opencode/child-session-updates": true}),
            ),
        ])
    }

    fn steers(&self, told: &Initialized) -> bool {
        said(told.meta.as_deref(), "/steering/supported")
    }

    fn steering(&self) -> Steering {
        Steering::Request("_session/steering")
    }

    /// `session/cancel` is not heard in a turn it started itself.
    fn reopens_to_stop(&self) -> bool {
        true
    }

    fn hides(&self, output: &Map<String, Value>) -> bool {
        output.get("metadata").is_some_and(|metadata| {
            metadata["status"] == "running" && metadata.get("shellID").is_some()
        })
    }

    fn child(&self, method: &str, params: &RawValue) -> Option<Child> {
        calls::child(method, params)
    }

    fn child_of(&self, meta: Option<&RawValue>) -> Option<String> {
        calls::child_of(meta)
    }

    fn works(&self, told: &Initialized) -> bool {
        // `~1` is how a JSON pointer writes the `/` inside a name.
        said(
            told.agent_meta.as_deref(),
            "/opencode~1child-session-updates",
        )
    }

    fn gone(&self, error: &ErrorReply) -> bool {
        error.code == -32602 && error.message.contains("session not found")
    }

    fn no_effort(&self) -> Option<&'static str> {
        Some("default")
    }

    /// The mode picks the main agent, and an `allow` of an agent the user made wins over our
    /// rules.
    fn mode_wish<'a>(&self, open: &'a Open, now: Option<&str>) -> Option<&'a str> {
        let asks = open.settings.permission.as_deref() == Some(ASK);
        (asks && !now.is_some_and(built_in)).then_some("build")
    }

    fn permission(&self, open: &Open, mode: Option<(&str, &str)>) -> ReportedPermission {
        let asks = open.settings.permission.as_deref() == Some(ASK);
        let holds = asks && mode.is_some_and(|(value, _)| built_in(value));
        ReportedPermission {
            value: holds.then(|| ASK.into()),
            detail: mode.map_or_else(String::new, |(_, name)| name.into()),
        }
    }

    fn not_taken(&self, error: &ErrorReply) -> Option<NotTaken> {
        let busy = error.message.contains("already has an active ACP prompt");
        (error.code == -32602 || busy).then_some(NotTaken::Refused)
    }

    fn reason(&self, error: &ErrorReply) -> FailReason {
        if error.code == SIGN_IN {
            return FailReason::SignIn;
        }
        let data: Option<Value> = error
            .data
            .as_deref()
            .and_then(|data| serde_json::from_str(data.get()).ok());
        let name = data
            .as_ref()
            .and_then(|data| data["errorName"].as_str())
            .unwrap_or_default();
        match name.strip_prefix("provider.").unwrap_or(name) {
            "auth" => FailReason::SignIn,
            "quota" => FailReason::UsageLimit,
            name if name.ends_with("-limit") => FailReason::UsageLimit,
            "transport" | "timeout" | "connect" | "no-route" => FailReason::Network,
            "internal" | "invalid-output" | "error" | "unknown" => FailReason::Server,
            "compaction.failed" => FailReason::ContextFull,
            _ => FailReason::Other,
        }
    }

    /// What stands before `compact` answers at once and works where the conversation does not
    /// show it.
    fn offered<'a>(&self, commands: &'a [AvailableCommand]) -> Vec<&'a AvailableCommand> {
        let compact = commands
            .iter()
            .position(|command| command.name == "compact");
        compact.map_or_else(Vec::new, |at| commands[at + 1..].iter().collect())
    }

    fn retry(&self, meta: Option<&RawValue>) -> Retry {
        let meta: Option<Value> = meta.and_then(|meta| serde_json::from_str(meta.get()).ok());
        match meta.as_ref().and_then(|meta| meta.get("opencode/retry")) {
            Some(Value::Null) => Retry::Over,
            Some(wait @ Value::Object(_)) => {
                Retry::Again(wait["error"]["message"].as_str().unwrap_or_default().into())
            }
            _ => Retry::Same,
        }
    }

    fn shape(&self, name: &str, input: &Map<String, Value>) -> Option<Call> {
        calls::shape(name, input)
    }

    fn idle(&self, field: &str) -> bool {
        matches!(field, "cwd" | "timeout")
    }

    fn exit(&self, output: &Map<String, Value>) -> Option<i32> {
        let code = output.get("metadata")?.get("exit")?.as_i64()?;
        i32::try_from(code).ok()
    }

    fn created(&self, said: &str) -> bool {
        said.starts_with("Created")
    }

    /// It ends the turn on a refused approval and on a refused question.
    fn refusal_ends(&self, _asked: Asked) -> bool {
        true
    }

    fn edits_files(&self, name: &str) -> bool {
        matches!(name, "write" | "edit" | "patch" | "apply_patch")
    }

    fn holds(&self, field: &str) -> Option<Holds> {
        calls::holds(field)
    }

    fn remark(&self, name: &str, field: &str, value: &Value) -> Remark {
        calls::remark(name, field, value)
    }

    fn typed<'a>(&self, field: &'a str) -> Option<&'a str> {
        field.strip_suffix("_custom")
    }
}

/// The two agents OpenCode comes with.
fn built_in(mode: &str) -> bool {
    matches!(mode, "build" | "plan")
}
