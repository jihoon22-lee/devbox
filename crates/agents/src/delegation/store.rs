//! The facts saved when the user confirmed a target. Recheck results are never saved.

use super::{DelegationPair, RefusedStart};
use devbox_harness::adapter::FolderSettings;
use rusqlite::{OptionalExtension, Transaction, types::Type};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Stored {
    pub next: u32,
    pub pairs: Vec<StoredPair>,
    pub refused: Option<RefusedStart>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "SavedPair")]
pub(crate) struct StoredPair {
    pub pair: DelegationPair,
    pub seen: Seen,
    // Never send unknown restrictions to the app or discard them on a write.
    original: Option<Value>,
}

impl StoredPair {
    pub(crate) fn new(pair: DelegationPair, seen: Seen) -> Self {
        Self {
            pair,
            seen,
            original: None,
        }
    }

    pub(crate) fn unknown(&self) -> bool {
        self.original.is_some()
    }
}

#[derive(Deserialize)]
struct SavedPair {
    pair: Value,
    seen: Seen,
}

impl TryFrom<SavedPair> for StoredPair {
    type Error = serde_json::Error;
    fn try_from(saved: SavedPair) -> Result<Self, Self::Error> {
        let pair: DelegationPair = serde_json::from_value(saved.pair.clone())?;
        // Covers additions inside settings and place too.
        let original = (serde_json::to_value(&pair)? != saved.pair).then_some(saved.pair);
        Ok(Self {
            pair,
            seen: saved.seen,
            original,
        })
    }
}

impl Serialize for StoredPair {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = serializer.serialize_struct("StoredPair", 2)?;
        if let Some(original) = &self.original {
            // A name is the only change that does not require confirmation.
            let mut kept = original.clone();
            kept["name"] = Value::String(self.pair.name.clone());
            row.serialize_field("pair", &kept)?;
        } else {
            row.serialize_field("pair", &self.pair)?;
        }
        row.serialize_field("seen", &self.seen)?;
        row.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Seen {
    pub profile: String,
    pub folder: String,
    pub folder_id: String,
    pub settings: FolderSettings,
    pub files: Vec<SeenFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SeenFile {
    pub name: String,
    pub branch: bool,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DelegationRow {
    pub parent: String,
    pub line: String,
    pub version: u32,
    pub enabled: bool,
    pub stored: Stored,
}

pub(crate) fn delegation(
    tx: &Transaction<'_>,
    parent: &str,
) -> rusqlite::Result<Option<DelegationRow>> {
    tx.query_row(
        "SELECT parent,line,version,enabled,body FROM agents_delegation WHERE parent=?1",
        [parent],
        |row| {
            let body: String = row.get(4)?;
            let stored = serde_json::from_str(&body).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(4, Type::Text, Box::new(e))
            })?;
            Ok(DelegationRow {
                parent: row.get(0)?,
                line: row.get(1)?,
                version: row.get(2)?,
                enabled: row.get(3)?,
                stored,
            })
        },
    )
    .optional()
}

/// Called after removing the parent's records. A continuation or a seat can still own the line.
pub(crate) fn forget_unused_line(tx: &Transaction<'_>, line: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM agents_lines WHERE line=?1
         AND NOT EXISTS (SELECT 1 FROM agents_delegation WHERE line=?1)
         AND NOT EXISTS (SELECT 1 FROM agents_children WHERE line=?1)",
        [line],
    )?;
    Ok(())
}
