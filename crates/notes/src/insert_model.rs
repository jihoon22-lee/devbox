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
    pub text: String,
    pub masked: u32,
    pub path: String,
    pub rev: Option<DiskRev>,
}
