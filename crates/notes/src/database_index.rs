//! Databases and their rows in the note index: what a note is read as, the two tables
//! and the reads over them. Values are stored as written, without a type.
use std::collections::{HashMap, HashSet};

use devbox_core::CoreError;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::definition::{Definition, DefinitionProblem, Page, ProblemKind, read_page};
use crate::ids::valid_id;
use crate::index::NoteIndex;
use crate::properties::{CellValue, Entry, Form, Front, read_front};

pub(crate) const ROW_KEY: &str = "devbox-row";
/// Keys of a row that are not values: the note already has them, or they name the row.
const NOT_VALUES: [&str; 3] = ["title", "tags", ROW_KEY];
const UNREAD_SHOWN: u32 = 5;
/// How many notes a shared ID names: a template copied over and over must not make an
/// answer, or what is held for it, grow with the square.
pub(crate) const SHARED_SHOWN: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DatabaseRecord {
    pub id: Option<String>,
    pub found: Result<Definition, DefinitionProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RowRecord {
    pub database: String,
    pub row: Option<String>,
    pub values: Vec<(String, StoredValue)>,
    pub problem: Option<RowProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedDatabase {
    pub path: String,
    pub title: String,
    pub record: DatabaseRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedRow {
    pub hash: String,
    pub path: String,
    pub title: String,
    pub record: RowRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredValue {
    #[serde(with = "FormName")]
    pub form: Form,
    pub value: Option<CellValue>,
    /// Only of an unsupported value: a read one says the same.
    pub raw: Option<String>,
    pub line: u32,
}

impl StoredValue {
    pub fn of(entry: &Entry) -> Self {
        StoredValue {
            form: entry.form,
            value: entry.value.clone(),
            raw: (entry.form == Form::Unsupported).then(|| entry.raw.clone()),
            line: entry.line,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Form")]
enum FormName {
    Plain,
    Double,
    Single,
    FlowList,
    BlockList,
    Empty,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RowProblem {
    /// A name is there twice; the first value is kept.
    Twice {
        key: String,
        first: u32,
        second: u32,
    },
    Uncertain {
        line: u32,
    },
    BadRowId,
    /// Notes of one database with one row ID.
    SameId {
        paths: Vec<String>,
    },
}

/// The definition a note holds, broken or not. `text` has no BOM.
pub(crate) fn read_database(text: &str) -> Option<DatabaseRecord> {
    match read_page(text) {
        Page::None => None,
        Page::Problem { id, problem } => Some(DatabaseRecord {
            id,
            found: Err(problem),
        }),
        Page::Ready { definition, .. } => Some(DatabaseRecord {
            id: Some(definition.id.clone()),
            found: Ok(definition),
        }),
    }
}

/// The row a note is: a closed front matter whose `devbox-row` is one line of text.
pub(crate) fn read_row(text: &str) -> Option<RowRecord> {
    indexed_row_record(text).0
}

/// The second result flags a possible marker hidden by an uncertain value.
pub(crate) fn indexed_row_record(text: &str) -> (Option<RowRecord>, bool) {
    let Front::Closed(block) = read_front(text) else {
        return (None, false);
    };
    let uncertain = block
        .get(ROW_KEY)
        .is_some_and(|named| named.form == Form::Unsupported);
    (row_of_block(&block), uncertain)
}

fn row_of_block(block: &crate::properties::Block<'_>) -> Option<RowRecord> {
    let named = block.get(ROW_KEY)?;
    if !matches!(named.form, Form::Plain | Form::Double | Form::Single) {
        return None;
    }
    let Some(CellValue::Text(named)) = &named.value else {
        return None;
    };
    let (database, id) = named.split_once('/').unwrap_or((named, ""));
    if !valid_id(database) {
        return None;
    }
    let row = valid_id(id).then(|| id.to_owned());
    let problem = match block.twice() {
        Some((key, first, second)) => Some(RowProblem::Twice {
            key: key.to_owned(),
            first,
            second,
        }),
        None if block.uncertain_key.is_some() => block
            .uncertain_key
            .map(|line| RowProblem::Uncertain { line }),
        None => (row.is_none() && !id.is_empty()).then_some(RowProblem::BadRowId),
    };
    let mut values: Vec<(String, StoredValue)> = Vec::new();
    for entry in block.entries() {
        if NOT_VALUES.contains(&entry.key.as_str()) || values.iter().any(|(k, _)| *k == entry.key) {
            continue;
        }
        values.push((entry.key.clone(), StoredValue::of(entry)));
    }
    Some(RowRecord {
        database: database.to_owned(),
        row,
        values,
        problem,
    })
}

fn json<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
}

fn from_json<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?).map_err(|e| {
        let text = rusqlite::types::Type::Text;
        rusqlite::Error::FromSqlConversionFailure(column, text, e.into())
    })
}

/// What the database views can see of one note. Compared around a write: only a change of
/// it makes the app read them again.
#[derive(PartialEq, Eq)]
pub(crate) struct Seen {
    database: Option<String>,
    row: Option<String>,
    unread: bool,
}

pub(crate) fn seen(tx: &Transaction<'_>, path: &str) -> rusqlite::Result<Seen> {
    tx.query_row(
        "SELECT (SELECT json_array(id, title, data) FROM notes_databases WHERE path = ?1),
                (SELECT json_array(database, row, title, data, CASE WHEN row IS NULL THEN
                    (SELECT hash FROM notes_files WHERE path = ?1) END)
                 FROM notes_rows WHERE path = ?1),
                EXISTS(SELECT 1 FROM notes_files WHERE path = ?1 AND unread)",
        [path],
        |r| {
            Ok(Seen {
                database: r.get(0)?,
                row: r.get(1)?,
                unread: r.get(2)?,
            })
        },
    )
}

pub(crate) fn insert(
    tx: &Transaction<'_>,
    path: &str,
    title: &str,
    database: Option<&DatabaseRecord>,
    row: Option<&RowRecord>,
) -> rusqlite::Result<()> {
    if let Some(record) = database {
        tx.execute(
            "INSERT INTO notes_databases(path,id,title,data) VALUES (?1,?2,?3,?4)",
            params![path, record.id, title, json(record)?],
        )?;
    }
    if let Some(record) = row {
        tx.execute(
            "INSERT INTO notes_rows(path,database,row,title,data) VALUES (?1,?2,?3,?4,?5)",
            params![path, record.database, record.row, title, json(record)?],
        )?;
    }
    Ok(())
}

/// Not below the templates folder `?1`: a template is neither a definition nor a row.
const OUTSIDE: &str = "substr(path, 1, length(?1) + 1) != ?1 || '/'";

fn databases(
    tx: &Transaction<'_>,
    templates: &str,
    column: &str,
    wanted: &str,
) -> rusqlite::Result<Vec<IndexedDatabase>> {
    let mut st = tx.prepare(&format!(
        "SELECT path, title, data FROM notes_databases WHERE {column} = ?2 AND {OUTSIDE} ORDER BY path"
    ))?;
    st.query_map(params![templates, wanted], |r| {
        Ok(IndexedDatabase {
            path: r.get(0)?,
            title: r.get(1)?,
            record: from_json(r, 2)?,
        })
    })?
    .collect()
}

/// Says so on every definition that shares its ID. Counted on reading, never stored.
fn mark_same_database(
    tx: &Transaction<'_>,
    templates: &str,
    found: &mut [IndexedDatabase],
) -> rusqlite::Result<()> {
    let Some(id) = found.first().and_then(|d| d.record.id.clone()) else {
        return Ok(());
    };
    let paths: Vec<String> = databases(tx, templates, "id", &id)?
        .into_iter()
        .map(|d| d.path)
        .collect();
    if paths.len() < 2 {
        return Ok(());
    }
    let paths = &paths[..paths.len().min(SHARED_SHOWN)];
    for database in found {
        database.record.found = Err(DefinitionProblem {
            kind: ProblemKind::SameId,
            at: None,
            line: None,
            found: None,
            paths: paths.to_vec(),
        });
    }
    Ok(())
}

fn rows(
    tx: &Transaction<'_>,
    templates: &str,
    database: &str,
    keys: Option<Vec<String>>,
    paths: Option<Vec<String>>,
) -> rusqlite::Result<(u32, Vec<IndexedRow>)> {
    // Keep hidden properties out of the result set. Project one record at a time
    // inside SQLite and only for this page's paths when we already have the order.
    let mut st = tx.prepare(&format!(
        "SELECT path, notes_rows.title,
          CASE WHEN ?3 IS NULL THEN data ELSE json_set(data,'$.values',(
             SELECT json_group_array(json(item.value)) FROM json_each(data,'$.values') AS item
             WHERE json_extract(item.value,'$[0]') IN (SELECT value FROM json_each(?3))
          )) END, hash
         FROM notes_rows JOIN notes_files USING(path)
         WHERE database = ?2 AND {OUTSIDE}
           AND (?4 IS NULL OR path IN (SELECT value FROM json_each(?4))) ORDER BY path"
    ))?;
    let keys = keys.as_ref().map(json).transpose()?;
    let paths = paths.as_ref().map(json).transpose()?;
    let mut rows: Vec<IndexedRow> = st
        .query_map(params![templates, database, keys, paths], indexed_row)?
        .collect::<rusqlite::Result<_>>()?;
    let mut shared: HashMap<String, Vec<String>> = HashMap::new();
    let total = if paths.is_some() {
        // A duplicate outside the page still makes its row read-only.
        let mut ids = tx.prepare(&format!(
            "SELECT path,row FROM notes_rows
            WHERE database=?2 AND {OUTSIDE} ORDER BY path"
        ))?;
        let mut all = ids.query(params![templates, database])?;
        let mut total = 0;
        while let Some(item) = all.next()? {
            total += 1;
            if let Some(id) = item.get::<_, Option<String>>(1)? {
                shared.entry(id).or_default().push(item.get(0)?);
            }
        }
        total
    } else {
        for row in &rows {
            if let Some(id) = &row.record.row {
                shared.entry(id.clone()).or_default().push(row.path.clone());
            }
        }
        rows.len() as u32
    };
    for row in &mut rows {
        if let Some(paths) = row.record.row.as_ref().and_then(|id| shared.get(id)) {
            mark_same_row(row, paths);
        }
    }
    Ok((total, rows))
}

fn indexed_row(r: &Row<'_>) -> rusqlite::Result<IndexedRow> {
    Ok(IndexedRow {
        hash: r.get(3)?,
        path: r.get(0)?,
        title: r.get(1)?,
        record: from_json(r, 2)?,
    })
}

/// The notes of one database with one row ID, in path order.
fn row_paths(
    tx: &Transaction<'_>,
    templates: &str,
    database: &str,
    row: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut st = tx.prepare(&format!(
        "SELECT path FROM notes_rows
         WHERE database = ?2 AND row = ?3 AND {OUTSIDE} ORDER BY path"
    ))?;
    st.query_map(params![templates, database, row], |r| r.get(0))?
        .collect()
}

/// `paths` are the notes of one database with the row's ID, itself among them.
fn mark_same_row(row: &mut IndexedRow, paths: &[String]) {
    if paths.len() > 1 {
        row.record.problem = Some(RowProblem::SameId {
            paths: paths[..paths.len().min(SHARED_SHOWN)].to_vec(),
        });
    }
}

impl NoteIndex {
    #[allow(dead_code)]
    pub async fn database_at(
        &self,
        templates: &str,
        path: String,
    ) -> Result<Option<IndexedDatabase>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut found = databases(tx, &templates, "path", &path)?;
                mark_same_database(tx, &templates, &mut found)?;
                Ok(found.pop())
            })
            .await
    }
    /// In path order.
    pub async fn databases_with(
        &self,
        templates: &str,
        id: String,
    ) -> Result<Vec<IndexedDatabase>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut found = databases(tx, &templates, "id", &id)?;
                mark_same_database(tx, &templates, &mut found)?;
                Ok(found)
            })
            .await
    }
    /// Every ID that a definition has, also a broken one.
    pub async fn database_ids(&self, templates: &str) -> Result<HashSet<String>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut st = tx.prepare(&format!(
                    "SELECT DISTINCT id FROM notes_databases WHERE id IS NOT NULL AND {OUTSIDE}"
                ))?;
                st.query_map([templates], |r| r.get(0))?.collect()
            })
            .await
    }
    pub async fn view_rows(
        &self,
        templates: &str,
        database: String,
        keys: Vec<String>,
        paths: Option<Vec<String>>,
    ) -> Result<(u32, Vec<IndexedRow>), CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| rows(tx, &templates, &database, Some(keys), paths))
            .await
    }
    /// In path order.
    #[cfg(test)]
    pub async fn rows_of(
        &self,
        templates: &str,
        database: String,
    ) -> Result<Vec<IndexedRow>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| rows(tx, &templates, &database, None, None).map(|(_, rows)| rows))
            .await
    }
    pub async fn rows_with(
        &self,
        templates: &str,
        database: String,
        row: String,
    ) -> Result<Vec<String>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db()
            .await?
            .read(move |tx| row_paths(tx, &templates, &database, &row))
            .await
    }
    #[allow(dead_code)]
    pub async fn row_at(
        &self,
        templates: &str,
        path: String,
    ) -> Result<Option<IndexedRow>, CoreError> {
        let templates = templates.to_owned();
        self.bound_db().await?
            .read(move |tx| {
                let row = tx
                    .query_row(
                        &format!(
                            "SELECT path, notes_rows.title, data, hash FROM notes_rows JOIN notes_files USING(path) WHERE path = ?2 AND {OUTSIDE}"
                        ),
                        params![templates, path],
                        indexed_row,
                    )
                    .optional()?;
                let Some(mut row) = row else {
                    return Ok(None);
                };
                if let Some(id) = &row.record.row {
                    let paths = row_paths(tx, &templates, &row.record.database, id)?;
                    mark_same_row(&mut row, &paths);
                }
                Ok(Some(row))
            })
            .await
    }
    /// The notes that could not be read as text: how many, and the first five.
    pub async fn unread(&self) -> Result<(u32, Vec<String>), CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                let count =
                    tx.query_row("SELECT COUNT(*) FROM notes_files WHERE unread", [], |r| {
                        r.get(0)
                    })?;
                let mut st =
                    tx.prepare("SELECT path FROM notes_files WHERE unread ORDER BY path LIMIT ?1")?;
                let paths = st
                    .query_map([UNREAD_SHOWN], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                Ok((count, paths))
            })
            .await
    }
}
