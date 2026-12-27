//! What Devbox reads before it starts Antigravity.

mod calls;
mod trust;

#[cfg(test)]
mod trust_tests;

pub use trust::files as trust_files;

use crate::adapter::acp::{
    self, Asked, Call, ErrorReply, Holds, Initialized, Lists, NotTaken, Part, Probing, Reading,
    Remark, Session, SessionReply, listed_model,
};
use crate::adapter::{
    Adapter, ChatFeatures, Conversation, FailReason, FolderSettings, IgnoredOption, ImageForm,
    Importing, Open, PastAsk, PastReader, Place, Probe, Saved, Support, SupportItem, Tool,
    TrustFiles, same_id, same_talk,
};
use crate::delegate::{DelegateWay, ServerParent};
use crate::model::{Applies, ChatModel, PermissionChoice, ReportedPermission, SettingKey};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ANTIGRAVITY_MIN_VERSION: &str = "1.6.3";
/// In the profile's command it turns every question off. `recall` stores it as the chosen
/// permission.
pub const SKIP: &str = "--dangerously-skip-permissions";
/// Why the permission cannot be changed: by the command, and by the folder.
const SKIPS: &str = "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.";
const HOOKS: &str = "이 폴더의 훅이 승인을 대신할 수 있어 권한을 고를 수 없습니다.";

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

fn skips(command: &str) -> bool {
    crate::profile::invocation(command, None).is_some_and(|line| {
        line.words[1..]
            .iter()
            .any(|word| match word.split_once('=') {
                Some((name, value)) => name == SKIP && !matches!(value, "false" | "0"),
                None => word == SKIP,
            })
    })
}

/// Empty when the command asks nothing, or the folder's settings may hold a hook: a hook can
/// approve in the user's place and rewrite a command.
pub fn permissions(
    trust: FolderSettings,
    shown: &[PathBuf],
    command: &str,
) -> Vec<PermissionChoice> {
    let hooks = trust == FolderSettings::Use && !shown.iter().all(|file| servers_only(file));
    if hooks || skips(command) {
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
    if skips(place.command) {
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
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
    ]
};

/// Weakest first. One that is not here goes after them.
const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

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

/// Those of them that say what a conversation may do. They hold in it too.
const RIGHTS: [&str; 4] = ["--add-dir", "--agent", "--sandbox", SKIP];

/// `agy` drops them without a word: `--model`, `--effort` and `--mode` too.
fn ignored(words: &[String]) -> Vec<IgnoredOption> {
    let words = words.iter().filter(|word| word.starts_with('-'));
    let names = words.map(|word| word.split('=').next().unwrap_or(word));
    let mode_alone = !names.clone().any(|name| RIGHTS.contains(&name));
    let mut ignored: Vec<IgnoredOption> = Vec::new();
    for name in names.filter(|name| !ACP_OPTIONS.contains(name)) {
        if ignored.iter().all(|known| known.name != name) {
            ignored.push(IgnoredOption {
                name: name.into(),
                rights: name == "--mode" && mode_alone,
            });
        }
    }
    ignored
}

fn weakest_first(efforts: &mut [String]) {
    efforts.sort_by_key(|effort| {
        let at = EFFORTS.iter().position(|known| known == effort);
        at.unwrap_or(EFFORTS.len())
    });
}

pub struct Antigravity;

const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("1.6.4");
// With --process-per-session the front holds our pipe and its worker starts the server.
pub(crate) const DELEGATION: DelegateWay = DelegateWay::Server {
    parent: ServerParent::ToolsChild,
    again: true,
};

impl Tool for Antigravity {
    fn delegates(&self) -> DelegateWay {
        if DELEGATION_VERIFIED {
            DELEGATION
        } else {
            DelegateWay::No
        }
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            // Cancellation ends commands and timers. No background subagents are reported.
            stops_subagents: false,
            work: true,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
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
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        permissions(trust, shown, command)
    }

    fn applies(&self, _key: SettingKey, _value: Option<&str>) -> Applies {
        Applies::ByItself
    }

    fn resume_proven(&self) -> Option<&'static str> {
        RESUME_PROVEN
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

    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
        let arguments = self.arguments(&Open::default());
        (arguments, Box::new(Probing::new(&Antigravity, client)))
    }

    /// Loading a conversation marks what another program does in it as stopped.
    fn importing(&self) -> Importing {
        Importing::List { alone: true }
    }

    fn read_past(&self, ask: PastAsk) -> Option<(Vec<String>, Box<dyn PastReader>)> {
        let arguments = self.arguments(&Open::default());
        let reading = Reading::new(&Antigravity, ask, Lists::All);
        Some((arguments, Box::new(reading)))
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "-p",
            "--print",
            "--prompt",
            "-i",
            "--prompt-interactive",
            "acp",
            "agents",
            "agent",
            "agentview",
            "changelog",
            "conversations",
            "help",
            "install",
            "login",
            "logout",
            "mcp",
            "mic-serve",
            "models",
            "plugin",
            "plugins",
            "remote-control",
            "server",
            "update",
            "usage",
        ]
    }

    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        ignored(words)
    }
}

impl Part for Antigravity {
    fn delegation_option(&self) -> Option<&'static str> {
        Some("allow")
    }

    fn needs(&self) -> Option<&'static str> {
        Some(ANTIGRAVITY_MIN_VERSION)
    }

    fn listing(&self) -> &'static [&'static str] {
        &["models"]
    }

    /// `<model>-<effort>`, a tab and `<name> (<effort>)` in each line. A line whose two efforts
    /// are not the same word names a model as it is.
    fn models(&self, list: &str) -> Vec<ChatModel> {
        let mut models: Vec<ChatModel> = Vec::new();
        for (slug, name) in list.lines().filter_map(|line| line.split_once('\t')) {
            let (slug, name) = (slug.trim(), name.trim());
            let pair = slug.rsplit_once('-').zip(name.rsplit_once(" ("));
            let pair = pair.filter(|((_, effort), (_, told))| {
                let told = told.strip_suffix(')');
                told.is_some_and(|told| told.eq_ignore_ascii_case(effort))
            });
            let (value, label, effort) = match pair {
                Some(((value, effort), (label, _))) => (value, label.trim_end(), Some(effort)),
                None => (slug, name, None),
            };
            let at = models.iter().position(|model| model.value == value);
            let at = at.unwrap_or_else(|| {
                models.push(listed_model(value, label));
                models.len() - 1
            });
            let efforts = &mut models[at].efforts;
            if let Some(effort) = effort
                && efforts.iter().all(|known| known != effort)
            {
                efforts.push(effort.into());
            }
        }
        for model in &mut models {
            weakest_first(&mut model.efforts);
        }
        models
    }

    fn signed_out(&self, error: &str) -> bool {
        error.contains("Please sign in")
    }

    fn steers(&self, _told: &Initialized) -> bool {
        true
    }

    fn quiet(&self, signed: bool) -> Duration {
        Duration::from_secs(if signed { 2 } else { 20 })
    }

    /// Only the usage of a turn that answers us says what the turn used.
    fn end_sign(&self, meta: Option<&RawValue>) -> bool {
        let meta: Option<Value> = meta.and_then(|meta| serde_json::from_str(meta.get()).ok());
        meta.is_none_or(|meta| meta.get("antigravity").is_none())
    }

    fn dead(&self, error: &ErrorReply) -> bool {
        error.code == -32002 || error.message.contains("exited unexpectedly")
    }

    fn lasting(&self, name: &str, input: &Map<String, Value>) -> Option<String> {
        calls::lasting(name, input)
    }

    fn works(&self, _told: &Initialized) -> bool {
        true
    }

    fn lists_first(&self) -> bool {
        true
    }

    /// It never brings the earlier values back, so every reply has the user's settings.
    fn knows_defaults(&self, _resumed: bool) -> bool {
        true
    }

    /// `models.availableModels` names every pair as `<model>-<effort>`.
    fn efforts(&self, told: &SessionReply, model: &str) -> Option<Vec<String>> {
        let models: Value = serde_json::from_str(told.models.as_deref()?.get()).ok()?;
        let prefix = format!("{model}-");
        let listed = models["availableModels"].as_array()?.iter();
        let mut efforts: Vec<String> = listed
            .filter_map(|listed| listed["modelId"].as_str()?.strip_prefix(&prefix))
            .filter(|effort| !effort.contains('-'))
            .map(str::to_owned)
            .collect();
        weakest_first(&mut efforts);
        Some(efforts)
    }

    /// Skipping every question is the command's choice, and lasts as long as the command does.
    fn fixed(&self, open: &Open, key: SettingKey) -> Option<&'static str> {
        if key != SettingKey::Permission {
            None
        } else if open.settings.permission.as_deref() == Some(SKIP) {
            Some(SKIPS)
        } else {
            let none = permissions(open.trust, &open.shown, "").is_empty();
            none.then_some(HOOKS)
        }
    }

    fn mode_wish<'a>(&self, open: &'a Open, _now: Option<&str>) -> Option<&'a str> {
        let chosen = open.settings.permission.as_deref();
        chosen.filter(|chosen| *chosen != SKIP)
    }

    fn permission(&self, open: &Open, mode: Option<(&str, &str)>) -> ReportedPermission {
        // The tool says `default` when its command skips every question.
        if open.settings.permission.as_deref() == Some(SKIP) {
            return ReportedPermission {
                value: None,
                detail: "묻지 않고 실행".into(),
            };
        }
        let ours = permissions(open.trust, &open.shown, "");
        let value = mode.and_then(|(value, _)| ours.iter().find(|choice| choice.value == value));
        ReportedPermission {
            value: value.map(|choice| choice.value.clone()),
            detail: mode.map_or_else(String::new, |(_, name)| name.into()),
        }
    }

    fn not_taken(&self, error: &ErrorReply) -> Option<NotTaken> {
        let waits = error.message.contains("Can't add this prompt");
        (waits || error.code == -32002).then_some(NotTaken::Returned)
    }

    /// Its failures end the turn like any answer, with the error as the text.
    fn trouble(&self, text: &str) -> Option<FailReason> {
        if !text.starts_with("⚠ agent executor error:") {
            return None;
        }
        let status = text.split("Error ").skip(1).find_map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            rest[..end.unwrap_or(rest.len())].parse::<u16>().ok()
        });
        Some(match status {
            Some(401 | 403) => FailReason::SignIn,
            Some(429) => FailReason::UsageLimit,
            Some(500..=599) => FailReason::Server,
            _ => FailReason::Other,
        })
    }

    fn shape(&self, name: &str, input: &Map<String, Value>) -> Option<Call> {
        calls::shape(name, input)
    }

    fn idle(&self, field: &str) -> bool {
        matches!(
            field,
            "toolSummary" | "WaitMsBeforeAsync" | "NotificationTimeoutSeconds"
        )
    }

    fn whole_diffs(&self) -> bool {
        false
    }

    fn exit(&self, output: &Map<String, Value>) -> Option<i32> {
        let code = output.get("exit_code")?.as_i64()?;
        i32::try_from(code).ok()
    }

    fn output(&self, text: String) -> String {
        calls::output(text)
    }

    fn refusal_ends(&self, asked: Asked) -> bool {
        asked == Asked::Permission
    }

    fn edits_files(&self, name: &str) -> bool {
        matches!(name, "write_file" | "edit_file")
    }

    fn holds(&self, field: &str) -> Option<Holds> {
        calls::holds(field)
    }

    fn remark(&self, name: &str, field: &str, value: &Value) -> Remark {
        calls::remark(name, field, value)
    }

    fn typed<'a>(&self, field: &'a str) -> Option<&'a str> {
        field.strip_suffix("_other")
    }
}
