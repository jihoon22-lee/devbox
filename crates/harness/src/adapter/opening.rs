//! What a conversation is opened with, and what a tool has kept of one.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Conversation {
    /// Whatever the adapter chose, at most 1 KiB.
    pub id: String,
    /// An instruction was accepted in it at least once.
    pub used: bool,
}

/// [`super::Tool::cli_id`] of a tool that calls a conversation the same everywhere.
pub(super) fn same_id(conversation: &Conversation) -> Option<String> {
    Some(conversation.id.clone())
}

/// [`super::Tool::from_cli`] of such a tool.
pub(super) fn same_talk(session: &str, stored: &Conversation) -> Option<Conversation> {
    Some(Conversation {
        id: session.into(),
        used: stored.used,
    })
}

/// Whether the folder's own settings are used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FolderSettings {
    Use,
    /// Also for a saved state that does not say.
    #[default]
    Without,
    /// There are no such files, or the user has not answered yet.
    NotAsked,
}

/// Whether the tool still has its own record of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// With the file it is in, when that is known.
    Yes(Option<PathBuf>),
    /// Every place was looked at and it is in none.
    Gone,
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::Conversation;
    use crate::adapter::{Family, tool};

    fn stored(id: &str) -> Conversation {
        Conversation {
            id: id.into(),
            used: true,
        }
    }

    #[test]
    fn a_conversation_goes_by_the_name_of_its_terminal_program_and_back() {
        for family in [
            Family::Codex,
            Family::Claude,
            Family::OpenCode,
            Family::Antigravity,
            Family::Synthetic,
        ] {
            let of = tool(family);
            assert_eq!(of.cli_id(&stored("one")).as_deref(), Some("one"));
            for session in ["one", "other"] {
                let back = of.from_cli(session, &stored("one"));
                assert_eq!(back, Some(stored(session)), "{family:?}");
            }
        }
        // These store the file of the record too, and nobody knows that of another conversation.
        let record = r#"{"id":"one","file":"/s/one.jsonl","folder":"/w"}"#;
        for family in [Family::Pi, Family::Omp] {
            let of = tool(family);
            assert_eq!(of.cli_id(&stored(record)).as_deref(), Some("one"));
            assert_eq!(of.cli_id(&stored("one")), None, "{family:?}");
            let back = of.from_cli("one", &stored(record));
            assert_eq!(back, Some(stored(record)), "{family:?}");
            assert_eq!(of.from_cli("other", &stored(record)), None, "{family:?}");
        }
        // Nothing is known of the program of a tool the user registered.
        let of = tool(Family::Registered);
        assert_eq!(of.cli_id(&stored("one")), None);
        assert_eq!(of.from_cli("one", &stored("one")), None);
    }
}
