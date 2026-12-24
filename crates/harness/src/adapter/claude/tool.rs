//! What is said of Claude Code before and without a conversation, and how one is opened or loaded.

use super::{Claude, Session, State, VERSION, open, past, trust};
use crate::adapter::{
    Adapter, ChatFeatures, FolderSettings, IgnoredOption, Open, Place, Probe, ProbeInput,
    ProbeStep, Probed, Saved, Support, SupportItem, Tool, TrustFiles,
};
use crate::model::{Applies, PermissionChoice, SettingKey};
use std::io;
use std::path::PathBuf;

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
        (Delegation, Unknown),
    ]
};

/// Stands in for the check of the tool, which is not written yet.
struct Unasked;

impl Probe for Unasked {
    fn step(&mut self, _input: ProbeInput<'_>) -> ProbeStep {
        let message = String::new();
        ProbeStep::Done(Probed::Failed { message })
    }
}

impl Tool for Claude {
    fn probe(&self, _client: &str) -> (Vec<String>, Box<dyn Probe>) {
        (Vec::new(), Box::new(Unasked))
    }

    fn ignored(&self, _words: &[String]) -> Vec<IgnoredOption> {
        Vec::new()
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
        }
    }

    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        past::recall(open, place)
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
        None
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
