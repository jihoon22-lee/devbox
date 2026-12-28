//! Pages and optional continuation of a conversation.
use devbox_harness::model::ChatItemBody;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeText {
    pub position: u64,
    pub part: u32,
    pub bytes: u32,
    pub continuation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetTimeline {
    pub id: String,
    /// The page of rows before this position. Without it and `after_change`, the last page.
    #[serde(default)]
    #[ts(optional)]
    pub before: Option<u64>,
    /// The rows written after this change.
    #[serde(default)]
    #[ts(optional)]
    pub after_change: Option<u64>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
    // A bounded set of open text rows held by the reader of changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<ResumeText>>", optional)]
    pub resume: Vec<ResumeText>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatTimeline {
    /// In the order on the screen.
    pub items: Vec<TimelineItem>,
    /// After `after_change` or without `before`: everything up to this change is in the answer;
    /// read on from it. With `before`, the conversation's number at that moment, which says
    /// nothing about rows read earlier and must not be adopted.
    pub change: u64,
    /// After `after_change`, that more rows were written; otherwise, that there are older rows.
    pub more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TimelineItem {
    /// The order on the screen. It never changes.
    pub position: u64,
    pub at_ms: i64,
    pub turn: Option<String>,
    pub open: bool,
    pub body: ChatItemBody,
    /// The number of the last piece of text in the body.
    pub part: u32,
    // Changes on replay, replacement, truncation and generation change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub continuation: Option<String>,
    // Only the text after this part is present. The other fields are complete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub after_part: Option<u32>,
    // Of an open request only: names what is shown here. An answer gives it back as it is.
    pub shown: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional = nullable, type = "true")]
    pub own: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub by_parent: bool,
}
