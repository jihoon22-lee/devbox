//! `notes.with_tag`: the notes that carry a tag, in path order, 256 at a time.
use crate::R;
use crate::model::NotesError;
use crate::service::{MAX_ROWS, NotesService};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct WithTag {
    /// The text `notes.tags` gave. Its case is kept.
    pub tag: String,
    /// `null` starts at the first note; otherwise the previous page's `nextCursor`.
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TaggedNote {
    pub path: String,
    pub title: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaggedNotes {
    pub rev: String,
    pub items: Vec<TaggedNote>,
    pub next_cursor: Option<String>,
}

/// Longest tag or cursor taken.
const MAX_BYTES: usize = 4096;

impl NotesService {
    pub async fn with_tag(&self, p: WithTag) -> R<TaggedNotes> {
        // Both are only compared, never opened: the index holds names `valid_note_path`
        // refuses, and a page may end on one.
        let bad = |text: &str| text.is_empty() || text.len() > MAX_BYTES || text.contains('\0');
        if bad(&p.tag) || p.cursor.as_deref().is_some_and(bad) {
            return Err(NotesError::InvalidInput.into());
        }
        let rev = self.rev().to_string();
        // One more than a page tells whether another follows.
        let found = self.s.index.with_tag(p.tag, p.cursor, MAX_ROWS + 1).await;
        let mut found = found.internal("read note index")?;
        let more = found.len() > MAX_ROWS;
        found.truncate(MAX_ROWS);
        let next_cursor = found.last().filter(|_| more).map(|(path, _)| path.clone());
        Ok(TaggedNotes {
            rev,
            items: found
                .into_iter()
                .map(|(path, title)| TaggedNote { path, title })
                .collect(),
            next_cursor,
        })
    }
}
