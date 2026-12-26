//! What Devbox reads and sets before it starts OpenCode.

mod calls;
mod command;
mod denials;
mod environment;
mod home;
mod own;
mod trust;

#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod trust_tests;

pub use environment::environment;
pub use trust::{MOVED, check_locations, files as trust_files};

use crate::adapter::acp::{
    self, Asked, AvailableCommand, Call, Child, ErrorReply, Holds, Initialized, Lists, NotTaken,
    Part, Probing, Reading, Remark, Retry, SIGN_IN, Session, Steering, listed_model,
};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{
    Adapter, ChatFeatures, Conversation, FailReason, FolderSettings, Helper, IgnoredOption,
    ImageForm, Importing, Open, PastAsk, PastReader, Place, Probe, Saved, Support, SupportItem,
    Tool, TrustFiles, same_id, same_talk,
};
use crate::delegate::{DelegateWay, ServerParent};
use crate::model::{Applies, ChatModel, PermissionChoice, ReportedPermission, SettingKey};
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

/// A settings or agent file of the system is there, or cannot be looked at.
fn system_decides(system: &Path) -> bool {
    trust::SETTINGS
        .iter()
        .any(|name| !matches!(seen(&system.join(name)), Ok(Seen::Absent)))
        || own::agent_files(system)
}

/// Empty when the folder's plugins could approve in the user's place, the system decides, or the
/// command is not surely OpenCode with what Devbox gives it.
pub fn permissions(trust: FolderSettings, command: &str) -> Vec<PermissionChoice> {
    permissions_in(Path::new(SYSTEM), trust, command)
}

fn permissions_in(system: &Path, trust: FolderSettings, command: &str) -> Vec<PermissionChoice> {
    let start = command::start(command);
    if trust == FolderSettings::Use || start.overrides() || !start.itself || system_decides(system)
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
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
    ]
};

const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("2.6.7");

pub struct OpenCode;

/// Whether the command can honor the project exclusion in a terminal.
pub fn can_exclude(command: &str) -> bool {
    let start = command::start(command);
    start.itself && !start.overrides()
}

impl Tool for OpenCode {
    fn delegates(&self) -> DelegateWay {
        if DELEGATION_VERIFIED {
            DelegateWay::Server {
                parent: ServerParent::ToolsChild,
                again: true,
            }
        } else {
            DelegateWay::No
        }
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            // Stopping a user turn leaves children running. Only a tool turn needs a close.
            stops_subagents: false,
            work: true,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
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

    fn opens_alone(&self) -> bool {
        true
    }

    fn arguments(&self, _open: &Open) -> Vec<String> {
        vec!["acp".into()]
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        same_id(conversation)
    }

    fn from_cli(&self, session: &str, stored: &Conversation) -> Option<Conversation> {
        same_talk(session, stored)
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
        RESUME_PROVEN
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

    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
        let arguments = self.arguments(&Open::default());
        (arguments, Box::new(Probing::new(&OpenCode, client)))
    }

    fn importing(&self) -> Importing {
        Importing::List { alone: false }
    }

    fn read_past(&self, ask: PastAsk) -> Option<(Vec<String>, Box<dyn PastReader>)> {
        let arguments = self.arguments(&Open::default());
        let reading = Reading::new(&OpenCode, ask, Lists::Folder);
        Some((arguments, Box::new(reading)))
    }

    /// The first start in an empty data folder took 4 to 14 seconds.
    fn probe_limit(&self) -> Duration {
        Duration::from_secs(30)
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "-p",
            "--prompt",
            "upgrade",
            "update",
            "uninstall",
            "acp",
            "api",
            "debug",
            "auth",
            "mcp",
            "plugin",
            "models",
            "stats",
            "mini",
            "run",
            "session",
            "service",
            "reload",
            "machine",
            "pair",
            "serve",
        ]
    }

    /// There are none: an option `acp` does not know ends the tool with its name.
    fn ignored(&self, _words: &[String]) -> Vec<IgnoredOption> {
        Vec::new()
    }
}

/// Whether the JSON at `pointer` inside a `_meta` is true.
fn said(meta: Option<&RawValue>, pointer: &str) -> bool {
    let meta: Option<Value> = meta.and_then(|meta| serde_json::from_str(meta.get()).ok());
    meta.is_some_and(|meta| meta.pointer(pointer) == Some(&Value::Bool(true)))
}

impl Part for OpenCode {
    fn delegation_option(&self) -> Option<&'static str> {
        Some("once")
    }

    fn split_delegate(&self, open: &Open, name: &str, title: Option<&str>) -> Option<&'static str> {
        own::delegated(open, name, title)
    }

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

    /// Without `--standalone` it leaves a server behind.
    fn listing(&self) -> &'static [&'static str] {
        &["models", "--standalone"]
    }

    /// `<provider>/<model>` in each line, and nothing else.
    fn models(&self, list: &str) -> Vec<ChatModel> {
        let lines = list.lines().map(str::trim_end);
        lines
            .filter(|line| line.contains('/') && !line.contains(char::is_whitespace))
            .map(|line| listed_model(line, line))
            .collect()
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
