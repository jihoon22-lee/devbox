//! `notes.row_update`: changes one value of a row, or gives the row a new ID. What the
//! screen showed is compared with the newest text of the note inside `edit_note`, so the
//! text that was compared is the one that is written.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use devbox_protocol::Fail;

use crate::cell_types::{accept, typed};
use crate::daily_ops::DatabaseEdit;
use crate::database_index::{IndexedRow, ROW_KEY, RowProblem, RowRecord, StoredValue, read_row};
use crate::database_model::*;
use crate::database_query::passes;
use crate::database_view::type_row;
use crate::definition::{Definition, Field, FieldType, View};
use crate::ids::{free, propose};
use crate::index::title_of;
use crate::properties::{CellValue, Front, read_front};
use crate::properties_write::{Put, Refused, set};
use crate::service::NotesService;
use crate::{NotesError, R, ValueProblem, frontmatter, vault};

/// The ID of a row whose file name suggests none.
const UNNAMED: &str = "row";

/// What the note must have been and what it becomes. Knows nothing but texts.
struct Wanted<'a> {
    database: &'a str,
    /// The row ID that was shown.
    row: Option<&'a str>,
    /// Another note has it too.
    shared: Option<RowProblem>,
    /// The row ID from now on. `None` when it has to be a new one and the first scan has
    /// not said which are used.
    id: Option<String>,
    /// `None` when only the ID is new.
    value: Option<NewValue<'a>>,
}

struct NewValue<'a> {
    field: &'a Field,
    was: Option<&'a CellValue>,
    put: Put,
    /// What `put` is read back as.
    value: Option<CellValue>,
}

impl NotesService {
    pub async fn row_update(&self, p: UpdateRow) -> R<RowUpdated> {
        self.ensure_vault().await?;
        if !vault::valid_note_path(&p.path) {
            return Err(NotesError::OutOfVault.into());
        }
        let rev = match p.row {
            None => Some(p.rev.as_deref().ok_or(NotesError::InvalidInput)?),
            Some(_) => None,
        };
        let kept = p.row.clone().filter(|_| p.change != RowChange::NewId);
        let scanned = self.s.first_scan_ended.load(Ordering::SeqCst);
        // Until the answer. Before anything is read, for the wait may be a long one, and
        // not while the first scan runs: then there is no new ID.
        let chooses = kept.is_none() && scanned;
        let _ids = match chooses {
            true => Some(self.choosing().await?),
            false => None,
        };
        let definition = self.shown_definition(&p.database).await?;
        let value = match &p.change {
            RowChange::Set { key, was, value } => Some(NewValue::new(
                &definition,
                key,
                was.as_ref(),
                value.as_ref(),
            )?),
            RowChange::NewId => None,
        };
        if self.template(&p.path) {
            return Err(changed(ChangedPart::Row));
        }
        let (shown, mut id) = (p.row.as_deref(), kept);
        if chooses {
            // Every row of the database, so only when an ID is chosen.
            let rows = self.rows(&definition.id).await?;
            id = Some(unused(&rows, &p.path, shown));
        }
        let wanted = Wanted {
            database: &definition.id,
            row: shown,
            shared: self.shared_row(&definition.id, shown, &p.path).await?,
            id,
            value,
        };
        let edit = |text: Option<&str>| wanted.edit(text);
        let done = |saved: &str| wanted.is_saved(saved);
        let text = self
            .edit_shown(&p.path, DatabaseEdit::Row(rev), edit, done)
            .await?;
        let view = p.view.as_deref();
        let view = view.and_then(|id| definition.views.iter().find(|view| view.id == id));
        wanted.answer(&definition, view, p.path, &text)
    }

    /// [`Self::edit_note`] that answers with the text the note ends up with, and has the
    /// index know it. `done` is asked about the text a window saved.
    pub(crate) async fn edit_shown(
        &self,
        path: &str,
        database: DatabaseEdit<'_>,
        edit: impl Fn(Option<&str>) -> R<String>,
        done: impl Fn(&str) -> bool,
    ) -> R<String> {
        // The text, and whether it already was that.
        let last = Mutex::new((String::new(), false));
        let keep = |text: &str, unchanged| {
            *last.lock().expect("note text") = (text.to_owned(), unchanged);
        };
        self.edit_database_note(
            path,
            database,
            |text| {
                let new = edit(text)?;
                keep(&new, text == Some(new.as_str()));
                Ok(new)
            },
            |_, saved| {
                let done = done(saved);
                if done {
                    keep(saved, false);
                }
                done
            },
        )
        .await?;
        let (text, unchanged) = last.into_inner().expect("note text");
        if unchanged {
            // `edit_note` leaves the index alone when it writes nothing, but an earlier
            // request may have written the file and failed on the index.
            self.refresh(vec![path.to_owned()]).await?;
        }
        Ok(text)
    }
}

impl Wanted<'_> {
    /// `text` with the change, or as it is when it already has it. The first thing that is
    /// not as it was shown is the answer.
    fn edit(&self, text: Option<&str>) -> R<String> {
        let text = text.ok_or_else(|| changed(ChangedPart::Row))?;
        let row = self.shown_row(text)?;
        let mut new = text.to_owned();
        if let Some(value) = &self.value {
            // The record's own problem is an ID that is none. It is what the user wrote,
            // and only `new_id` asks to replace it.
            if let Some(problem) = self.shared.clone().or(row.problem.clone()) {
                return Err(NotesError::RowProblem { problem }.into());
            }
            if !value.is_in(&row) {
                value.must_be_as_shown(&row)?;
                new = set(&new, &value.field.key, &value.put).map_err(refused)?;
            }
        }
        let id = self.id.as_deref().ok_or(NotesError::Scanning)?;
        // Also for a value that was there already: the answer names the row.
        if self.row != Some(id) {
            new = set(&new, ROW_KEY, &row_name(self.database, id)).map_err(refused)?;
        }
        Ok(new)
    }

    fn shown_row(&self, text: &str) -> R<RowRecord> {
        let Some(row) = read_row(text) else {
            return Err(match read_front(text) {
                Front::Open => front(FrontProblem::Open),
                Front::TooLarge => front(FrontProblem::TooLarge),
                Front::None | Front::Closed(_) => changed(ChangedPart::Row),
            });
        };
        if row.database != self.database || row.row.as_deref() != self.row {
            return Err(changed(ChangedPart::Row));
        }
        match row.problem {
            Some(RowProblem::Twice { key, first, second }) => {
                Err(front(FrontProblem::Twice { key, first, second }))
            }
            Some(RowProblem::Uncertain { line }) => {
                Err(front(FrontProblem::NotProperties { line }))
            }
            _ => Ok(row),
        }
    }

    /// Whether a window's saved note is what was asked for.
    fn is_saved(&self, saved: &str) -> bool {
        read_row(saved).is_some_and(|row| {
            row.database == self.database
                && row.row == self.id
                && row.problem.is_none()
                && self.value.as_ref().is_none_or(|value| value.is_in(&row))
        })
    }

    fn answer(
        &self,
        definition: &Definition,
        view: Option<&View>,
        path: String,
        text: &str,
    ) -> R<RowUpdated> {
        let named = read_row(text).and_then(|record| Some((record.row.clone()?, record)));
        let (id, record) = named.ok_or_else(|| Fail::Internal("read changed row".into()))?;
        let title = title_of(&frontmatter::parse(text).0, &path);
        let fields: Vec<&Field> = definition.fields.iter().collect();
        let row = IndexedRow {
            hash: String::new(),
            path: path.clone(),
            title,
            record,
        };
        let row = type_row(&fields, row);
        let new = self.value.as_ref();
        let cell = new.and_then(|new| row.cells.get(&new.field.key));
        let left = view.filter(|_| new.is_some()).and_then(|view| {
            let place = passes(&row, &view.filters).err()?;
            view.filters.get(place).cloned()
        });
        Ok(RowUpdated {
            path,
            row: id,
            value: cell.and_then(|(cell, _)| cell.value.clone()),
            left,
        })
    }
}

impl<'a> NewValue<'a> {
    fn new(
        definition: &'a Definition,
        key: &str,
        was: Option<&'a CellValue>,
        value: Option<&CellValue>,
    ) -> R<Self> {
        let field = definition.fields.iter().find(|field| field.key == key);
        let field = field.ok_or(NotesError::InvalidInput)?;
        // Items the definition does not have may stay when they were shown. That they
        // still are in the note is compared before anything is written.
        let put =
            accept(field, value, was).map_err(|problem| NotesError::InvalidValue { problem })?;
        let value = match &put {
            Put::Text(text) | Put::Bare(text) => Some(CellValue::Text(text.clone())),
            Put::List(items) => Some(CellValue::List(items.clone())),
            Put::Clear => None,
        };
        Ok(NewValue {
            field,
            was,
            put,
            value,
        })
    }

    fn stored<'r>(&self, row: &'r RowRecord) -> Option<&'r StoredValue> {
        let mut values = row.values.iter();
        let found = values.find(|(key, _)| *key == self.field.key);
        found.map(|(_, stored)| stored)
    }

    /// Whether the note has the new value, however it is written.
    fn is_in(&self, row: &RowRecord) -> bool {
        let Some(stored) = self.stored(row) else {
            return self.value.is_none();
        };
        let (cell, _) = typed(self.field, stored);
        let now = match cell.issue {
            // Not read is not empty.
            Some(CellIssue::Unread { .. }) => return false,
            // Shown cut.
            Some(CellIssue::Long) => stored.value.as_ref(),
            _ => cell.value.as_ref(),
        };
        self.same(now, self.value.as_ref())
    }

    fn must_be_as_shown(&self, row: &RowRecord) -> R<()> {
        let Some(stored) = self.stored(row) else {
            return match self.was {
                None => Ok(()),
                Some(_) => Err(changed(ChangedPart::Value)),
            };
        };
        let line = stored.line;
        let (cell, _) = typed(self.field, stored);
        // Of a long value only the start was shown, and only that could be told as the
        // current one: it is not changed here, whatever was shown.
        if let Some(CellIssue::Unread { .. } | CellIssue::Long) = cell.issue {
            return Err(front(FrontProblem::Unread { line }));
        }
        if !self.same(cell.value.as_ref(), self.was) {
            let (what, current) = (ChangedPart::Value, cell.value);
            return Err(NotesError::StateChanged { what, current }.into());
        }
        Ok(())
    }

    /// The order of a `multi` does not count, nor how often an item is there.
    fn same(&self, a: Option<&CellValue>, b: Option<&CellValue>) -> bool {
        match (a, b) {
            (Some(CellValue::List(a)), Some(CellValue::List(b)))
                if self.field.r#type == FieldType::Multi =>
            {
                a.iter().all(|item| b.contains(item)) && b.iter().all(|item| a.contains(item))
            }
            _ => a == b,
        }
    }
}

/// The ID that the name of the note suggests, with a number when a row has it. `shown` is
/// one of them, though the index may not have seen it.
fn unused(rows: &[IndexedRow], path: &str, shown: Option<&str>) -> String {
    let used = rows.iter().filter_map(|row| row.record.row.as_deref());
    let used: HashSet<&str> = used.chain(shown).collect();
    let mut id = propose(&vault::file_stem(path), false);
    if id.is_empty() {
        id = UNNAMED.to_owned();
    }
    free(&id, |id| used.contains(id))
}

/// The value of `devbox-row`.
pub(crate) fn row_name(database: &str, row: &str) -> Put {
    Put::Bare(format!("{database}/{row}"))
}

pub(crate) fn changed(what: ChangedPart) -> Fail<NotesError> {
    let current = None;
    NotesError::StateChanged { what, current }.into()
}

fn front(problem: FrontProblem) -> Fail<NotesError> {
    NotesError::FrontProblem { problem }.into()
}

pub(crate) fn refused(refused: Refused) -> Fail<NotesError> {
    front(match refused {
        Refused::Open => FrontProblem::Open,
        Refused::TooLarge => FrontProblem::TooLarge,
        Refused::Twice { key, first, second } => FrontProblem::Twice { key, first, second },
        Refused::Unsupported { line } => FrontProblem::Unread { line },
        Refused::NotProperties { line } => FrontProblem::NotProperties { line },
        // Nothing `accept` lets through. Not the file's fault, and nothing was written.
        Refused::BadBare => {
            let problem = ValueProblem::Shape;
            return NotesError::InvalidValue { problem }.into();
        }
    })
}
