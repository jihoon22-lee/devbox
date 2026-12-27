//! What is said of Claude Code before and without a conversation, and how one is opened or loaded.

use super::{Claude, Session, State, VERSION, open, past, probe, trust};
use crate::adapter::{
    Adapter, ChatFeatures, Conversation, FolderSettings, IgnoredOption, ImageForm, Importing, Kept,
    Open, Place, Probe, Saved, Support, SupportItem, Tool, TrustFiles, same_id, same_talk,
};
use crate::delegate::{DelegateWay, ServerParent};
use crate::model::{Applies, PermissionChoice, SettingKey};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

// Verified with Claude 2.1.358 through the daemon, host and agent-tools.
const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("2.1.358");

/// Each `Yes` was seen in a recorded trace of `CLAUDE_MIN_VERSION`.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{Unknown, Yes};
    use SupportItem::*;
    [
        (Approval, Yes),
        (Question, Yes),
        (Interrupt, Yes),
        (Steer, Yes),
        (Resume, Yes),
        (History, Yes),
        (Commands, Yes),
        (Context, Yes),
        (Compact, Yes),
        (Work, Yes),
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
    ]
};

impl Tool for Claude {
    fn delegates(&self) -> DelegateWay {
        if DELEGATION_VERIFIED {
            DelegateWay::Server {
                parent: ServerParent::Tool,
                again: true,
            }
        } else {
            DelegateWay::No
        }
    }

    fn probe(&self, _client: &str) -> (Vec<String>, Box<dyn Probe>) {
        (probe::arguments(), Box::new(probe::Probing))
    }

    /// The answer takes 0.3 seconds, and now and then up to 7.
    fn probe_limit(&self) -> Duration {
        Duration::from_secs(20)
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "-p",
            "--print",
            "accept-program",
            "agents",
            "attach",
            "auth",
            "auto-mode",
            "doctor",
            "gateway",
            "import",
            "install",
            "logs",
            "mcp",
            "plugin",
            "plugins",
            "purge",
            "respawn",
            "rm",
            "setup-token",
            "stop",
            "kill",
            "ultrareview",
            "update",
            "upgrade",
        ]
    }

    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        probe::ignored(words)
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            stops_subagents: true,
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
    }

    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        past::recall(open, place)
    }

    fn kept(&self, conversation: &Conversation, place: &Place<'_>) -> Kept {
        past::kept(conversation, place)
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        same_id(conversation)
    }

    fn cli_permission(&self, permission: &str) -> Option<Vec<String>> {
        open::rank(permission)?;
        Some(vec![format!("--permission-mode={permission}")])
    }

    fn from_cli(&self, session: &str, stored: &Conversation) -> Option<Conversation> {
        same_talk(session, stored)
    }

    /// Its histories have no list that a program can ask for.
    fn importing(&self) -> Importing {
        Importing::ById
    }

    fn arguments(&self, open: &Open) -> Vec<String> {
        open::arguments(open)
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust::files(place)
    }

    /// The mode we pass wins over the folder, the user's settings and the profile's command.
    fn permissions(
        &self,
        _trust: FolderSettings,
        _shown: &[PathBuf],
        _command: &str,
    ) -> Vec<PermissionChoice> {
        open::CHOICES
            .iter()
            .map(|choice| PermissionChoice {
                value: choice.value.into(),
                label: choice.label.into(),
                note: choice.note.into(),
            })
            .collect()
    }

    fn applies(&self, key: SettingKey, value: Option<&str>) -> Applies {
        match (key, value) {
            (SettingKey::Permission, None | Some("bypassPermissions")) => Applies::Reopen,
            _ => Applies::ByItself,
        }
    }

    fn resume_proven(&self) -> Option<&'static str> {
        RESUME_PROVEN
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session(State {
            open,
            ..State::default()
        }))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        if saved.version != VERSION {
            return None;
        }
        let state = serde_json::from_str(&saved.state).ok()?;
        Some(Box::new(Session(state)))
    }
}
