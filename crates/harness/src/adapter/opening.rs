//! What a conversation is opened with, and what a tool has kept of one.

use super::TokenCount;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Open {
    /// Goes in front of keys and request ids when the tool's own numbers start over each time.
    pub generation: u32,
    /// The real path.
    pub folder: PathBuf,
    /// `None` for a new conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    /// A UUID the daemon made and stored for this generation, for a tool that lets us name a new
    /// conversation.
    pub fresh: String,
    /// Has to hold when `Opened` is said: no `Set` follows for it.
    pub settings: ChosenSettings,
    /// What the tool last said, so that it does not go on with another model unnoticed.
    pub reported: ReportedSettings,
    /// The stored total, for a tool that counts from zero in every process.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenCount>,
    pub trust: FolderSettings,
    /// The settings files the user was shown. The tool is not opened if it would read others.
    pub shown: Vec<PathBuf>,
    /// Instructions whose delivery is not confirmed. The adapter says `Accepted` after `Opened`
    /// for each one it finds in the tool's history, or, if it cannot ask the tool, for each one
    /// [`Tool::recall`] left here.
    pub unsettled: Vec<String>,
    /// The options of the profile's command that [`Tool::ignored`] named: they must not hold.
    pub ignored: Vec<String>,
    /// Devbox's version.
    pub client: String,
    /// The command's program, for a text that says what to type. Only from [`Tool::recall`].
    pub program: String,
    /// The command holds words that may change the mode. Only from [`Tool::recall`].
    pub unsure: bool,
    /// The tool's own terminal program had this conversation last and may not have let go of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_terminal: bool,
    /// Real home only for Pi's default storage when the work folder contains it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_home: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Conversation {
    /// Whatever the adapter chose, at most 1 KiB.
    pub id: String,
    /// An instruction was accepted in it at least once.
    pub used: bool,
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
