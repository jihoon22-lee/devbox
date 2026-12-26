//! `notes.database_view` and `notes.row`. What was asked for is read from its file
//! now; the other rows are those of the index.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use devbox_documents::NOTE_LIMIT;
use devbox_protocol::{Fail, Internal};

use crate::cell_types::typed;
use crate::database_index::{DatabaseRecord, IndexedRow, RowProblem, SHARED_SHOWN};
use crate::database_model::*;
use crate::database_pages::{Cursor, wire};
use crate::database_query::TypedRow;
use crate::definition::{Definition, DefinitionProblem, Field, ProblemKind};
use crate::index::{Analyzed, analyze};
use crate::service::NotesService;
use crate::vault;
use crate::{NotesError, R};

/// A row with the values of `fields` typed.
pub(crate) fn type_row(fields: &[&Field], row: IndexedRow) -> TypedRow {
    let mut cells = BTreeMap::new();
    for field in fields {
        let Some((_, stored)) = row.record.values.iter().find(|(k, _)| *k == field.key) else {
            continue;
        };
        let (cell, compared) = typed(field, stored);
        if cell.value.is_some() || cell.issue.is_some() {
            cells.insert(field.key.clone(), (cell, compared));
        }
    }
    TypedRow {
        rev: row.record.row.is_none().then_some(row.hash),
        path: row.path,
        id: row.record.row,
        title: row.title,
        cells,
        problem: row.record.problem,
    }
}

/// A definition page as its file says now.
struct Read {
    path: String,
    title: String,
    record: DatabaseRecord,
}

impl NotesService {
    pub async fn database_view(&self, p: ViewParams) -> R<DatabaseView> {
        self.ensure_vault().await?;
        // Before any look into the index: a scan that ends in between must not turn what
        // it had not reached into "not found".
        let scanned = self.s.first_scan_ended.load(Ordering::SeqCst);
        let cursor = match p.cursor.as_deref() {
            None => None,
            Some(cursor) => Some(Cursor::read(cursor).ok_or(NotesError::InvalidInput)?),
        };
        if matches!(p.at, DatabaseAt::Id { .. }) {
            self.indexed_all().await?;
        }
        // Before the index is read: a scan that ends in between must not make a partial
        // answer look whole.
        let rev = self.s.databases_rev.load(Ordering::SeqCst);
        let incomplete = self.incomplete().await?;
        if cursor.as_ref().is_some_and(|c| c.rev != rev) {
            return Err(NotesError::StaleCursor.into());
        }
        let missed = self.missed();
        let read = match p.at {
            DatabaseAt::Path { path } => self.page_at(path).await?,
            DatabaseAt::Id { id } => match self.page_with(&id).await? {
                Some(read) => read,
                None => {
                    self.may_be_absent(scanned, missed)?;
                    return Err(NotesError::NotFound.into());
                }
            },
        };
        let id = read.record.id.clone();
        let (definition, problem) = match read.record.found {
            Ok(definition) => (Some(definition), None),
            Err(problem) => (None, Some(problem)),
        };
        let view = definition.as_ref().and_then(|definition| {
            let asked = definition.views.iter();
            let asked = asked
                .clone()
                .find(|v| p.view.as_deref() == Some(v.id.as_str()))
                .or_else(|| definition.views.first());
            asked.map(|view| (definition, view))
        });
        let mut answer = DatabaseView {
            rev: rev.to_string(),
            path: read.path,
            title: read.title,
            id,
            view: view.map(|(_, view)| view.id.clone()),
            definition: definition.clone(),
            problem,
            groups: Vec::new(),
            count: 0,
            total: 0,
            incomplete,
        };
        match (view, cursor) {
            (Some((definition, view)), None) => {
                self.first_page(&mut answer, rev, definition, view).await?
            }
            (Some((definition, view)), Some(cursor)) => {
                self.next_page(&mut answer, cursor, definition, view)
                    .await?
            }
            // The view whose pages these were is gone.
            (None, Some(_)) => return Err(NotesError::StaleCursor.into()),
            (None, None) => {
                if let Some(id) = &answer.id {
                    answer.total = self.rows(id).await?.len() as u32;
                    if definition.is_some() {
                        answer.count = answer.total;
                    }
                }
                crate::database_pages::finish(&mut answer);
            }
        }
        // The rows were read: they are of this version only if it still is the one.
        if p.cursor.is_some() && self.s.databases_rev.load(Ordering::SeqCst) != rev {
            return Err(NotesError::StaleCursor.into());
        }
        Ok(answer)
    }

    pub async fn row(&self, p: RowParams) -> R<RowOfNote> {
        self.ensure_vault().await?;
        let scanned = self.s.first_scan_ended.load(Ordering::SeqCst);
        if matches!(p.at, RowAt::Id { .. }) {
            self.indexed_all().await?;
        }
        let rev = self.s.databases_rev.load(Ordering::SeqCst).to_string();
        let none = RowOfNote {
            rev: rev.clone(),
            row: None,
            database: None,
            page: None,
            definition: None,
            problem: None,
        };
        let missed = self.missed();
        let found = match p.at {
            RowAt::Path { path } => {
                let note = self.read_now(&path).await?;
                let Some(record) = note.row.filter(|_| !self.template(&path)) else {
                    return Ok(none);
                };
                IndexedRow {
                    hash: note.hash,
                    path,
                    title: note.title,
                    record,
                }
            }
            RowAt::Id { database, id } => match self.row_with(&database, &id).await? {
                Some(row) => row,
                None => {
                    self.may_be_absent(scanned, missed)?;
                    return Err(NotesError::NotFound.into());
                }
            },
        };
        let database = found.record.database.clone();
        let mut found = found;
        let id = found.record.row.as_deref();
        let shared = self.shared_row(&database, id, &found.path).await?;
        if let Some(problem) = shared {
            found.record.problem = Some(problem);
        }
        let read = self.page_with(&database).await?;
        if read.is_none() {
            self.may_be_absent(scanned, missed)?;
        }
        let (page, definition, problem) = match read {
            None => (None, None, None),
            Some(read) => {
                let page = DatabasePage {
                    path: read.path,
                    title: read.title,
                };
                match read.record.found {
                    Ok(definition) => (Some(page), Some(definition), None),
                    Err(problem) => (Some(page), None, Some(problem)),
                }
            }
        };
        let fields: Vec<&Field> = definition.iter().flat_map(|d| &d.fields).collect();
        Ok(RowOfNote {
            row: Some(wire(type_row(&fields, found), None)),
            database: Some(database),
            page,
            definition,
            problem,
            ..none
        })
    }

    /// Whether it may be said that something is not there: not while the first scan
    /// runs, nor while the index is known to lack a folder or a note.
    fn may_be_absent(&self, scanned: bool, missed: bool) -> R<()> {
        if !scanned {
            return Err(NotesError::Scanning.into());
        }
        if missed || self.missed() {
            return Err(Fail::Internal("the note index is incomplete".into()));
        }
        Ok(())
    }

    pub(crate) fn template(&self, path: &str) -> bool {
        let folder = &self.s.settings.templates_folder;
        path.strip_prefix(folder.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Reads and analyzes one note as it is now, and has the index catch up with it
    /// after the answer when they differ. No wait for a scan.
    async fn read_now(&self, path: &str) -> R<Analyzed> {
        if !vault::valid_note_path(path) {
            return Err(NotesError::OutOfVault.into());
        }
        let (root, rel) = (self.vault().to_path_buf(), path.to_owned());
        let read = tokio::task::spawn_blocking(move || {
            let (hash, text) = vault::read_checked(&root, &rel)?;
            let unread = text.is_none();
            let large = hash.starts_with("large:");
            Ok::<_, std::io::Error>((analyze(&rel, hash, text.as_deref()), unread, large))
        })
        .await
        .internal("read note")?;
        let (note, unread, large) = match read {
            Ok(read) => read,
            // Gone, or behind a link, which the index does not follow either.
            Err(error) if no_note(&error) => {
                let known = self.s.index.hash_of(path.to_owned()).await;
                if known.internal("read note index")?.is_some() {
                    self.refresh_later(path);
                }
                return Err(NotesError::NotFound.into());
            }
            Err(error) => return Err(error).internal("read note")?,
        };
        let known = self.s.index.hash_of(path.to_owned()).await;
        if known.internal("read note index")?.as_deref() != Some(note.hash.as_str()) {
            self.refresh_later(path);
        }
        // What cannot be read as text is not told apart from what has no block.
        match (large, unread) {
            (true, _) => Err(NotesError::TooLarge { limit: NOTE_LIMIT }.into()),
            (false, true) => Err(NotesError::InvalidInput.into()),
            (false, false) => Ok(note),
        }
    }

    fn refresh_later(&self, path: &str) {
        let (service, path) = (self.clone(), path.to_owned());
        tokio::spawn(async move {
            if service.refresh(vec![path]).await.is_err() {
                tracing::warn!("note index update failed");
            }
        });
    }

    /// The definition page at `path`.
    async fn page_at(&self, path: String) -> R<Read> {
        let note = self.read_now(&path).await?;
        let record = note.database.filter(|_| !self.template(&path));
        let record = record.ok_or(NotesError::NotFound)?;
        self.page(path, note.title, record).await
    }

    /// The definition the screen showed, as its page says now. Other views do not matter.
    pub(crate) async fn shown_definition(&self, shown: &ShownDatabase) -> R<Definition> {
        self.ensure_vault().await?;
        let found = match self.page_at(shown.path.clone()).await {
            Ok(read) => read.record.found.ok(),
            // No page there, or none that is read.
            Err(devbox_protocol::Fail::Domain(_)) => None,
            Err(error) => return Err(error),
        };
        let same = |d: &Definition| d.id == shown.id && d.fields_rev == shown.fields_rev;
        let (what, current) = (ChangedPart::Definition, None);
        let found = found.filter(same);
        Ok(found.ok_or(NotesError::StateChanged { what, current })?)
    }

    /// The first page in path order that the index and its file say has `id`.
    async fn page_with(&self, id: &str) -> R<Option<Read>> {
        for path in self.indexed_pages(id).await? {
            let note = match self.read_now(&path).await {
                Ok(note) => note,
                Err(Fail::Domain(_)) => continue,
                Err(error) => return Err(error),
            };
            match note.database {
                Some(record) if record.id.as_deref() == Some(id) => {
                    return self.page(path, note.title, record).await.map(Some);
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Says so when another page has the same ID.
    async fn page(&self, path: String, title: String, mut record: DatabaseRecord) -> R<Read> {
        if let Some(id) = &record.id {
            let mut paths = self.indexed_pages(id).await?;
            paths.retain(|other| *other != path);
            if !paths.is_empty() {
                paths.push(path.clone());
                paths.sort();
                paths.truncate(SHARED_SHOWN);
                record.found = Err(DefinitionProblem {
                    kind: ProblemKind::SameId,
                    at: None,
                    line: None,
                    found: None,
                    paths,
                });
            }
        }
        Ok(Read {
            path,
            title,
            record,
        })
    }

    /// Where the index has a definition with this ID, in path order.
    pub(crate) async fn indexed_pages(&self, id: &str) -> R<Vec<String>> {
        let templates = &self.s.settings.templates_folder;
        let found = self.s.index.databases_with(templates, id.into()).await;
        let found = found.internal("read note index")?;
        Ok(found.into_iter().map(|page| page.path).collect())
    }

    pub(crate) async fn rows(&self, database: &str) -> R<Vec<IndexedRow>> {
        let templates = &self.s.settings.templates_folder;
        let rows = self
            .s
            .index
            .view_rows(templates, database.into(), Vec::new(), None)
            .await;
        Ok(rows.internal("read note index")?.1)
    }

    /// What was asked by ID may have been written and not indexed: the index gets it
    /// first. Not while the first scan holds the lock.
    async fn indexed_all(&self) -> R<()> {
        if self.s.first_scan_ended.load(Ordering::SeqCst) {
            // On its own task: a query that is cancelled must not stop a write halfway.
            let service = self.clone();
            let caught = tokio::spawn(async move { service.catch_up().await });
            caught.await.internal("catch up the note index")??;
        }
        Ok(())
    }

    /// The row with this ID, from its file.
    async fn row_with(&self, database: &str, id: &str) -> R<Option<IndexedRow>> {
        for path in self.row_paths(database, id).await? {
            let note = match self.read_now(&path).await {
                Ok(note) => note,
                Err(Fail::Domain(_)) => continue,
                Err(error) => return Err(error),
            };
            match note.row {
                Some(record)
                    if record.database == database && record.row.as_deref() == Some(id) =>
                {
                    return Ok(Some(IndexedRow {
                        hash: note.hash,
                        path,
                        title: note.title,
                        record,
                    }));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    pub(crate) async fn row_paths(&self, database: &str, id: &str) -> R<Vec<String>> {
        let templates = &self.s.settings.templates_folder;
        let index = &self.s.index;
        let found = index.rows_with(templates, database.into(), id.into()).await;
        found.internal("read note index")
    }

    /// The other notes of the index with this row ID, and the one at `path`. Every place
    /// that asks whether an ID is shared asks here.
    pub(crate) async fn shared_row(
        &self,
        database: &str,
        id: Option<&str>,
        path: &str,
    ) -> R<Option<RowProblem>> {
        let Some(id) = id else {
            return Ok(None);
        };
        let mut paths = self.row_paths(database, id).await?;
        paths.retain(|other| *other != path);
        if paths.is_empty() {
            return Ok(None);
        }
        paths.push(path.to_owned());
        paths.sort();
        paths.truncate(SHARED_SHOWN);
        Ok(Some(RowProblem::SameId { paths }))
    }

    /// What an answer from the index may lack. `None` when nothing.
    async fn incomplete(&self) -> R<Option<Incomplete>> {
        let scanning = !self.s.first_scan_ended.load(Ordering::SeqCst);
        let failed = self.missed();
        let (unread, unread_paths) = self.s.index.unread().await.internal("read note index")?;
        let incomplete = Incomplete {
            scanning,
            failed,
            unread,
            unread_paths,
        };
        Ok((scanning || failed || unread > 0).then_some(incomplete))
    }
}

fn no_note(error: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidInput
    ) || error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error())
}
