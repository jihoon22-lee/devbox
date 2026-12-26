//! What the database views answer: one view's rows in pages, and the row of one note.
//! What a change of one row or of the definition, and a new database or row, says and gets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::database_index::RowProblem;
use crate::definition::{Choice, Definition, DefinitionProblem, Field, Filter, View};
use crate::properties::CellValue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum DatabaseAt {
    Path { path: String },
    Id { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewParams {
    pub at: DatabaseAt,
    pub view: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DatabaseView {
    /// Version of the database views.
    pub rev: String,
    pub path: String,
    pub title: String,
    pub id: Option<String>,
    /// Only one of this and `problem` is there.
    pub definition: Option<Definition>,
    pub problem: Option<DefinitionProblem>,
    /// The view that is drawn: the first one when the asked ID is not there.
    pub view: Option<String>,
    /// One for a table. A board has one for each choice and one for the rest. A cursor
    /// gets its group only.
    pub groups: Vec<RowGroup>,
    /// Rows that pass the filters.
    pub count: u32,
    /// All rows of this database.
    pub total: u32,
    pub incomplete: Option<Incomplete>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RowGroup {
    pub option: Option<String>,
    pub count: u32,
    pub rows: Vec<Row>,
    pub next_cursor: Option<String>,
}

/// A view's rows have the cells of its columns and `groupBy` only, `notes.row` those of
/// every field. A property without a value has no cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Row {
    /// Documents' hash of the original file bytes, only for rows without an ID.
    pub rev: Option<String>,
    pub path: String,
    pub id: Option<String>,
    pub title: String,
    pub cells: BTreeMap<String, Cell>,
    pub problem: Option<RowProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cell {
    pub value: Option<CellValue>,
    pub issue: Option<CellIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CellIssue {
    /// The shape of the value is not read.
    Unread { raw: String, line: u32 },
    /// Read as text, but not a value of this type.
    Invalid,
    /// Over 1,000 characters: `value` has the first 200.
    Long,
    /// Choices the definition does not have. `suggest` is the value of the choice that
    /// has one of them as its name.
    Unknown {
        items: Vec<String>,
        suggest: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Incomplete {
    /// The first scan has not ended.
    pub scanning: bool,
    /// A folder or a note could not be read, or the index could not be written.
    pub failed: bool,
    /// Notes that are not read as text.
    pub unread: u32,
    pub unread_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum RowAt {
    Path { path: String },
    Id { database: String, id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RowParams {
    pub at: RowAt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RowOfNote {
    pub rev: String,
    /// `null` for a note that is not a row.
    pub row: Option<Row>,
    pub database: Option<String>,
    /// `null` when no definition has the row's database ID.
    pub page: Option<DatabasePage>,
    pub definition: Option<Definition>,
    pub problem: Option<DefinitionProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DatabasePage {
    pub path: String,
    pub title: String,
}

/// Nullable is not optional. In particular, omitting a value must never clear it.
fn required_cell<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<CellValue>, D::Error> {
    Option::deserialize(d)
}

/// The definition the screen showed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShownDatabase {
    pub path: String,
    pub id: String,
    pub fields_rev: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateRow {
    /// The shown Row.rev, required without an ID.
    pub rev: Option<String>,
    pub database: ShownDatabase,
    pub path: String,
    /// The row ID that was shown. `null` when the row had none.
    pub row: Option<String>,
    pub change: RowChange,
    /// The view that was shown: the answer says when its filters leave the row out.
    pub view: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RowChange {
    Set {
        key: String,
        /// `Cell.value` as it was shown.
        #[serde(deserialize_with = "required_cell")]
        was: Option<CellValue>,
        #[serde(deserialize_with = "required_cell")]
        value: Option<CellValue>,
    },
    /// A new row ID, for a note that shares its own with another.
    NewId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RowUpdated {
    pub path: String,
    pub row: String,
    /// The property as `Cell.value` now. `null` for a new row ID.
    pub value: Option<CellValue>,
    /// The first filter of `view` that the row does not pass now.
    pub left: Option<Filter>,
}

/// What is no longer as it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChangedPart {
    Definition,
    Row,
    Value,
}

/// Why the front matter of a note is not changed. Lines are those of the file, from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FrontProblem {
    Open,
    TooLarge,
    Twice {
        key: String,
        first: u32,
        second: u32,
    },
    /// The value that is there is not one that is changed here.
    Unread {
        line: u32,
    },
    /// No property can be added because of this line.
    NotProperties {
        line: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateDatabase {
    pub path: String,
    pub id: String,
    /// `rev` of the definition that was shown.
    pub rev: String,
    pub change: DatabaseChange,
}

/// Positions in the view at the supplied revision, one for each outgoing item.
/// A new item has no position. These indices never appear in the note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ViewOrigins {
    pub filters: Vec<Option<u32>>,
    pub sort: Vec<Option<u32>>,
}

/// The type and the key of a field, the value of a choice, and the ID and the type of a
/// view never change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DatabaseChange {
    AddView {
        view: View,
    },
    SetView {
        view: View,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        origins: Option<ViewOrigins>,
    },
    RemoveView {
        id: String,
    },
    AddField {
        field: Field,
        /// The view that shows it, as its last column.
        view: Option<String>,
    },
    RenameField {
        key: String,
        name: String,
    },
    /// The filters lose the choices that are left out, the rows keep them.
    SetOptions {
        key: String,
        options: Vec<Choice>,
    },
    /// Every view loses it, the rows keep its values.
    RemoveField {
        key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DatabaseUpdated {
    pub definition: Definition,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateDatabase {
    /// Vault-relative folder, `""` for the vault root.
    pub folder: String,
    pub name: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DatabaseCreated {
    pub path: String,
    pub id: String,
}

/// The note goes into the folder of the definition.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateRow {
    pub database: ShownDatabase,
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PreviewRow {
    pub path: String,
    // None for a revision check without a field preview.
    pub database: Option<ShownDatabase>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RowPreview {
    pub path: String,
    pub title: String,
    pub rev: String,
    pub values: Vec<SeenValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AttachRow {
    /// DiskRev.hash of the selected note.
    pub rev: String,
    pub database: ShownDatabase,
    pub path: String,
    pub id: String,
    /// The values of the note that were shown to the user.
    pub seen: Vec<SeenValue>,
}

/// What a note already has for a property of the database it becomes a row of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SeenValue {
    pub key: String,
    /// `null` when it is not read.
    pub value: Option<CellValue>,
    /// As it is written, its first 200 characters.
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RowMade {
    pub path: String,
    pub id: String,
}
