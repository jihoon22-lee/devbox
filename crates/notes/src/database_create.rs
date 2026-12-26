//! `notes.database_create`, `notes.row_create` and `notes.row_attach`: a new definition
//! page, a new row, and a note that becomes a row by one line. Each of them takes an ID
//! that nothing has, so `ids` is held from the look into the index until the index has
//! the file: the same request sent again finds what the first one made.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use devbox_protocol::Internal;
use tokio::sync::MutexGuard;

use crate::cell_types::typed;
use crate::database_index::{ROW_KEY, StoredValue, read_row};
use crate::database_model::*;
use crate::definition::Definition;
use crate::ids::{free, valid_id};
use crate::ops::new_path;
use crate::properties::{Front, read_front};
use crate::properties_write::{Put, set};
use crate::row_ops::{refused, row_name};
use crate::service::NotesService;
use crate::{NotesError, R, vault};

/// What a new database starts with. The app draws a new database from the same file.
const DEFAULT: &str = include_str!("../tests/fixtures/default-definition.txt");
const DEFAULT_ID: &str = r#""id": "ops""#;

impl NotesService {
    pub async fn database_create(&self, p: CreateDatabase) -> R<DatabaseCreated> {
        let (path, name) = new_path(&p.folder, &p.name)?;
        check_id(&p.id)?;
        // It would be a template and no database.
        if self.template(&path) {
            return Err(NotesError::InvalidInput.into());
        }
        let _ids = self.choosing().await?;
        if let Some(path) = self.indexed_pages(&p.id).await?.into_iter().next() {
            let templates = &self.s.settings.templates_folder;
            let used = self.s.index.database_ids(templates).await;
            let used = used.internal("read note index")?;
            let free = free(&p.id, |id| used.contains(id));
            return Err(NotesError::IdTaken { path, free }.into());
        }
        // An ID has no character that JSON escapes.
        let definition = DEFAULT.replacen(DEFAULT_ID, &format!(r#""id": "{}""#, p.id), 1);
        let front = titled(&name)?;
        let text = format!("{front}# {name}\n\n```devbox-db\n{definition}```\n");
        let made = self.write_new(|n| Ok((vault::with_suffix(&path, n), text.clone())));
        let path = made.await?.path;
        Ok(DatabaseCreated { path, id: p.id })
    }

    pub async fn row_create(&self, p: CreateRow) -> R<RowMade> {
        let folder = p.database.path.rsplit_once('/');
        let folder = folder.map_or("", |(folder, _)| folder);
        let (path, title) = new_path(folder, &p.title)?;
        check_id(&p.id)?;
        let _ids = self.choosing().await?;
        let database = self.shown_definition(&p.database).await?.id;
        if let Some(taken) = self.row_taken(&database, &p.id, None).await? {
            return Err(taken.into());
        }
        let text = set(&titled(&title)?, ROW_KEY, &row_name(&database, &p.id));
        let text = text.map_err(refused)?;
        let made = self.write_new(|n| Ok((vault::with_suffix(&path, n), text.clone())));
        let path = made.await?.path;
        Ok(RowMade { path, id: p.id })
    }

    /// A search result identifies a path only. Title, values and revision come
    /// from one exact read. A journal cannot stand in for the selected bytes.
    pub async fn row_preview(&self, p: PreviewRow) -> R<RowPreview> {
        if !vault::valid_note_path(&p.path) {
            return Err(NotesError::OutOfVault.into());
        }
        let key = self.key(&p.path);
        let docs = &self.s.docs;
        let (disk, _) = docs
            .read_exact_note(&key)
            .await
            .map_err(crate::service::docs_fail)?;
        let rev = disk.rev.ok_or(NotesError::NotFound)?.hash;
        let text = disk.text.ok_or(NotesError::InvalidInput)?;
        let values = if let Some(shown) = p.database {
            if shown.path == p.path || self.template(&p.path) {
                return Err(NotesError::InvalidInput.into());
            }
            let state = docs
                .exact_note_state(&key)
                .await
                .map_err(crate::service::docs_fail)?;
            if let Some((_, draft)) = state.journal
                && draft != text
            {
                return Err(NotesError::OpenUnsaved.into());
            }
            let definition = self.shown_definition(&shown).await?;
            existing_values(&definition, &read_front(&text))
        } else {
            Vec::new()
        };
        let (meta, _) = crate::frontmatter::parse(&text);
        let title = crate::index::title_of(&meta, &p.path);
        Ok(RowPreview {
            path: p.path,
            title,
            rev,
            values,
        })
    }

    pub async fn row_attach(&self, p: AttachRow) -> R<RowMade> {
        if !vault::valid_note_path(&p.path) {
            return Err(NotesError::OutOfVault.into());
        }
        check_id(&p.id)?;
        if p.path == p.database.path || self.template(&p.path) {
            return Err(NotesError::InvalidInput.into());
        }
        let _ids = self.choosing().await?;
        let definition = self.shown_definition(&p.database).await?;
        let wanted = Attached {
            taken: self.row_taken(&definition.id, &p.id, Some(&p.path)).await?,
            definition: &definition,
            id: &p.id,
            seen: &p.seen,
        };
        let edit = |text: Option<&str>| wanted.edit(text);
        self.edit_shown(
            &p.path,
            crate::daily_ops::DatabaseEdit::Attach(&p),
            edit,
            |saved| wanted.is_in(saved),
        )
        .await?;
        let (path, id) = (p.path, p.id);
        Ok(RowMade { path, id })
    }

    /// Nobody else takes an ID until the guard is gone, and the index has every file an
    /// earlier request wrote, also one before a restart. A note that cannot be read stops
    /// nobody.
    pub(crate) async fn choosing(&self) -> R<MutexGuard<'_, ()>> {
        let ids = self.s.ids.lock().await;
        self.ensure_vault().await?;
        if !self.s.first_scan_ended.load(Ordering::SeqCst) {
            return Err(NotesError::Scanning.into());
        }
        if self.s.scan_error.load(Ordering::SeqCst) && self.rescan().await.is_err() {
            tracing::warn!("note index scan failed");
            return Err(NotesError::Scanning.into());
        }
        self.catch_up().await?;
        // A deletion can free a slot while an omitted note still owns this ID.
        // Keep the allocation lock through both the refresh and the later ID lookup.
        let omitted = self.s.omitted.lock().expect("omitted").clone();
        if !omitted.is_empty() {
            self.refresh(omitted.into_iter().collect()).await?;
            if self
                .s
                .index
                .at_capacity()
                .await
                .internal("read note index")?
                || !self.s.omitted.lock().expect("omitted").is_empty()
            {
                return Err(NotesError::NoteLimit.into());
            }
        }
        Ok(ids)
    }

    /// The refusal when a note other than the one at `path` has the row ID.
    async fn row_taken(
        &self,
        database: &str,
        id: &str,
        path: Option<&str>,
    ) -> R<Option<NotesError>> {
        let paths = self.row_paths(database, id).await?;
        let mut others = paths.into_iter().filter(|other| Some(&**other) != path);
        let Some(path) = others.next() else {
            return Ok(None);
        };
        let rows = self.rows(database).await?;
        let used = rows.iter().filter_map(|row| row.record.row.as_deref());
        let used: HashSet<&str> = used.collect();
        let free = free(id, |id| used.contains(id));
        Ok(Some(NotesError::IdTaken { path, free }))
    }
}

fn check_id(id: &str) -> R<()> {
    match valid_id(id) {
        true => Ok(()),
        false => Err(NotesError::InvalidName.into()),
    }
}

/// The front matter of a new note.
fn titled(title: &str) -> R<String> {
    set("", "title", &Put::Text(title.to_owned())).map_err(refused)
}

/// The row a note is to become. Knows nothing but texts.
struct Attached<'a> {
    definition: &'a Definition,
    id: &'a str,
    /// The values that were shown to the user.
    seen: &'a [SeenValue],
    taken: Option<NotesError>,
}

impl Attached<'_> {
    /// `text` with one line more, or as it is when it already is this row.
    fn edit(&self, text: Option<&str>) -> R<String> {
        let text = text.ok_or(NotesError::NotFound)?;
        if self.is_in(text) {
            return Ok(text.to_owned());
        }
        let front = read_front(text);
        if let Front::Closed(block) = &front
            && let Some(named) = block.get(ROW_KEY)
        {
            // Whatever is written there is the user's, also when it names no row.
            let database = read_row(text).map(|row| row.database);
            let database = database.unwrap_or_else(|| named.raw.clone());
            return Err(NotesError::AlreadyRow { database }.into());
        }
        if let Some(taken) = &self.taken {
            return Err(taken.clone().into());
        }
        // Before the values are shown: nobody is asked about a note that cannot be one.
        let new = set(text, ROW_KEY, &row_name(&self.definition.id, self.id)).map_err(refused)?;
        let values = existing_values(self.definition, &front);
        if values.is_empty() && !self.seen.is_empty() {
            return Err(crate::row_ops::changed(ChangedPart::Row));
        }
        if !same(&values, self.seen) {
            return Err(NotesError::RowHasValues { values }.into());
        }
        Ok(new)
    }

    fn is_in(&self, text: &str) -> bool {
        read_row(text).is_some_and(|row| {
            self.taken.is_none()
                && row.problem.is_none()
                && row.database == self.definition.id
                && row.row.as_deref() == Some(self.id)
        })
    }
}

/// What the note has for the properties of the definition, in their order. An empty
/// value is none, as in a view.
fn existing_values(definition: &Definition, front: &Front) -> Vec<SeenValue> {
    let Front::Closed(block) = front else {
        return Vec::new();
    };
    let fields = definition.fields.iter();
    let values = fields.filter_map(|field| {
        let entry = block.get(&field.key)?;
        let (cell, _) = typed(field, &StoredValue::of(entry));
        (cell.value.is_some() || cell.issue.is_some()).then(|| SeenValue {
            key: field.key.clone(),
            value: entry.value.clone(),
            raw: entry.raw.clone(),
        })
    });
    values.collect()
}

/// How a value is written counts only where it is not read.
fn same(now: &[SeenValue], seen: &[SeenValue]) -> bool {
    now.len() == seen.len()
        && now.iter().zip(seen).all(|(now, seen)| {
            let read = now.value.is_some();
            now.key == seen.key && now.value == seen.value && (read || now.raw == seen.raw)
        })
}
