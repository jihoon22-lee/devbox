//! The boundary types of putting a picked text into a note.
use devbox_documents::DiskRev;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum InsertPlace {
    Existing {
        path: String,
    },
    New {
        folder: String,
        title: String,
        template: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum InsertSource {
    /// An agent conversation.
    Task { id: String, label: String },
    /// A run's log.
    Run { id: String, label: String },
    /// A container's or a file's log: there is no ID to point at.
    Log { label: String },
}

// No Debug: the text is not masked yet.
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewInsert {
    pub place: InsertPlace,
    pub text: String,
    pub sources: Vec<InsertSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InsertPreview {
    /// Identity of the canonical vault directory used for this preview.
    pub vault: String,
    pub text: String,
    pub masked: u32,
    pub path: String,
    pub rev: Option<DiskRev>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum InsertTarget {
    Existing {
        path: String,
        /// The version the user was shown.
        rev: DiskRev,
    },
    New {
        folder: String,
        title: String,
        template: Option<String>,
    },
}
impl InsertTarget {
    /// For the log, which has no place in it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Existing { .. } => "existing",
            Self::New { .. } => "new",
        }
    }
}

// No Debug: the text may hold a value that is stored by now.
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InsertNote {
    /// Echoed from the preview, including after a lost connection.
    pub vault: String,
    /// An outcome lookup never starts a new write.
    pub check_only: bool,
    pub target: InsertTarget,
    /// The text as `notes.insert_preview` showed it.
    pub text: String,
    /// 32 lowercase hex digits. A repeated request keeps it, a new insert takes a new one.
    pub operation_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InsertedNote {
    pub path: String,
    pub rev: DiskRev,
    pub operation_id: String,
}
