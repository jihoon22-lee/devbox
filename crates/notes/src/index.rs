//! The `index.db` `notes` domain: titles, link keys, links and tags per note.
//! Rebuildable from the vault; holds no user data of its own.
use crate::database_index::{self, DatabaseRecord, RowRecord};
use crate::frontmatter::{self, DocMeta};
use crate::links::{note_link_keys, parse_markdown_links, parse_wikilinks};
use crate::vault::file_stem;
use devbox_core::{CoreError, IndexDb};
use devbox_protocol::router::BoxFuture;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

pub const NOTES_SCHEMA: &str = "
CREATE TABLE notes_vault(id BLOB NOT NULL);
CREATE TABLE notes_files(path TEXT PRIMARY KEY, title TEXT NOT NULL, hash TEXT NOT NULL,
  unread INTEGER NOT NULL);
CREATE TABLE notes_keys(key TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(key, path));
CREATE INDEX notes_keys_path ON notes_keys(path);
CREATE TABLE notes_links(src TEXT NOT NULL, raw TEXT NOT NULL, key TEXT, heading TEXT,
  kind TEXT NOT NULL, line INTEGER NOT NULL, from_utf16 INTEGER NOT NULL, to_utf16 INTEGER NOT NULL);
CREATE INDEX notes_links_key ON notes_links(key);
CREATE INDEX notes_links_src ON notes_links(src);
CREATE TABLE notes_tags(path TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(path, tag));
CREATE TABLE notes_databases(path TEXT PRIMARY KEY, id TEXT, title TEXT NOT NULL, data TEXT NOT NULL);
CREATE INDEX notes_databases_id ON notes_databases(id);
CREATE TABLE notes_rows(path TEXT PRIMARY KEY, database TEXT NOT NULL, row TEXT, title TEXT NOT NULL,
  data TEXT NOT NULL);
CREATE INDEX notes_rows_database ON notes_rows(database,path);";
/// 2: links in code blocks and HTML comments are no longer indexed (rebuilds older indexes).
/// 3: a leading BOM is not part of the analyzed text (titles, UTF-16 link offsets).
/// 4: Markdown paths have exact, case-sensitive keys separate from wiki names.
/// 5: databases, their rows and the notes not read as text.
/// 6: vault identity and the revised front matter reader.
const SCHEMA_VERSION: u32 = 6;

/// A note as the index read it, for search (Task 7). `body` has no BOM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkNote {
    pub path: String,
    pub title: String,
    pub body: String,
}
/// Receives indexed notes so search can index note bodies. Calls are awaited
/// under the index update lock, so they arrive in index order. `indexed` runs
/// before the note index write and `removed` before the removal, so a daemon
/// exit in between is repaired by the next scan. Search requests a replay on
/// the next start if it missed a write.
pub trait NoteSink: Send + Sync {
    /// The vault bound before the batch was read, even if the path has since changed.
    fn indexed(&self, source: Vec<u8>, notes: Vec<SinkNote>) -> BoxFuture<()>;
    /// Invalidate open results even when the new vault has no batches.
    fn rebound(&self) {}
    /// Paths of notes or folders (everything below them is gone too).
    fn removed(&self, paths: Vec<String>) -> BoxFuture<()>;
    /// Keep only paths actually sent during replay. An incomplete feed must
    /// still prune stale results, but cannot clear the request to replay.
    fn retain(&self, _paths: Vec<String>, _complete: bool) -> BoxFuture<()> {
        Box::pin(async {})
    }
}
pub struct NoSink;
impl NoteSink for NoSink {
    fn indexed(&self, _: Vec<u8>, _: Vec<SinkNote>) -> BoxFuture<()> {
        Box::pin(async {})
    }
    fn removed(&self, _: Vec<String>) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRow {
    pub raw: String,
    pub key: Option<String>,
    pub heading: Option<String>,
    pub kind: &'static str,
    pub line: usize,
    pub from_utf16: usize,
    pub to_utf16: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analyzed {
    pub path: String,
    pub hash: String,
    pub title: String,
    pub keys: Vec<String>,
    pub links: Vec<LinkRow>,
    pub tags: Vec<String>,
    /// Not read as text: too large or not UTF-8.
    pub unread: bool,
    pub database: Option<DatabaseRecord>,
    pub row: Option<RowRecord>,
}

/// AR-F10: a blank or missing frontmatter title falls back to the file name; the
/// note itself is never rewritten.
pub fn title_of(meta: &DocMeta, path: &str) -> String {
    meta.title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| file_stem(path))
}

pub fn analyze(path: &str, hash: String, text: Option<&str>) -> Analyzed {
    let unread = text.is_none();
    let text = text.unwrap_or("");
    let (meta, _) = frontmatter::parse(text);
    let title = title_of(&meta, path);
    let mut links: Vec<LinkRow> = parse_wikilinks(text)
        .into_iter()
        .map(|l| LinkRow {
            raw: l.target,
            key: l.target_key,
            heading: l.heading,
            kind: "wiki",
            line: l.line,
            from_utf16: l.from_utf16,
            to_utf16: l.to_utf16,
        })
        .collect();
    links.extend(
        parse_markdown_links(text, Some(path))
            .into_iter()
            .map(|l| LinkRow {
                raw: l.raw,
                key: l.target_key,
                heading: l.heading,
                kind: "md",
                line: l.line,
                from_utf16: l.from_utf16,
                to_utf16: l.to_utf16,
            }),
    );
    let mut tags = meta.tags;
    tags.sort();
    tags.dedup();
    let (row, uncertain) = database_index::indexed_row_record(text);
    Analyzed {
        keys: note_link_keys(path, &title),
        path: path.into(),
        hash,
        title,
        links,
        tags,
        unread: unread || uncertain,
        database: database_index::read_database(text),
        row,
    }
}

/// A link that may point at a note: `(src, kind, key, line, from, to)`.
pub type LinkHit = (String, String, String, u32, u32, u32);

#[derive(Clone)]
pub struct NoteIndex {
    db: IndexDb,
    vault: std::path::PathBuf,
    bound: std::sync::Arc<tokio::sync::Mutex<Option<Vec<u8>>>>,
}
impl NoteIndex {
    /// Synchronous; call once at service creation (a version change empties the domain).
    pub fn open(db: IndexDb, vault: std::path::PathBuf) -> Result<Self, CoreError> {
        db.ensure_domain("notes", SCHEMA_VERSION, NOTES_SCHEMA)?;
        Ok(Self {
            db,
            vault,
            bound: Default::default(),
        })
    }

    /// Only called under the update lock after binding, before reading any files.
    pub(crate) async fn source(&self) -> Vec<u8> {
        self.bound.lock().await.clone().expect("bound note vault")
    }

    pub(crate) async fn current(&self) -> bool {
        self.bound
            .lock()
            .await
            .as_ref()
            .is_none_or(|id| *id == devbox_documents::vault_identity(&self.vault))
    }

    /// Only the service holding the update lock can switch a live index.
    /// Readers that race a swap never bind an old scan to the new directory.
    pub(crate) async fn bind(&self, switch: bool) -> Result<bool, CoreError> {
        let mut bound = self.bound.lock().await;
        let id = devbox_documents::vault_identity(&self.vault);
        if bound.as_ref() == Some(&id) {
            return Ok(false);
        }
        if bound.is_some() && !switch {
            return Err(CoreError::DbInput("note vault changed".into()));
        }
        let id = self
            .db
            .write(move |tx| {
                let same: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM notes_vault WHERE id=?1)",
                    [&id],
                    |row| row.get(0),
                )?;
                if !same {
                    tx.execute_batch(
                        "DELETE FROM notes_rows; DELETE FROM notes_databases;
                     DELETE FROM notes_keys; DELETE FROM notes_links; DELETE FROM notes_tags;
                     DELETE FROM notes_files; DELETE FROM notes_vault;",
                    )?;
                    tx.execute("INSERT INTO notes_vault(id) VALUES (?1)", [&id])?;
                }
                Ok(id)
            })
            .await?;
        Ok(bound.replace(id).is_some())
    }

    pub(crate) async fn bound_db(&self) -> Result<&IndexDb, CoreError> {
        self.bind(false).await?;
        Ok(&self.db)
    }
    pub async fn hashes(&self) -> Result<HashMap<String, String>, CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                let mut st = tx.prepare("SELECT path, hash FROM notes_files")?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
            })
            .await
    }
    /// `true` when what the database views see changed.
    pub async fn upsert(&self, notes: Vec<Analyzed>) -> Result<bool, CoreError> {
        self.bound_db().await?
            .write(move |tx| {
                let mut databases = false;
                for n in &notes {
                    let before = database_index::seen(tx, &n.path)?;
                    delete(tx, &n.path)?;
                    tx.execute(
                        "INSERT INTO notes_files(path,title,hash,unread) VALUES (?1,?2,?3,?4)",
                        params![n.path, n.title, n.hash, n.unread],
                    )?;
                    let (database, row) = (n.database.as_ref(), n.row.as_ref());
                    database_index::insert(tx, &n.path, &n.title, database, row)?;
                    databases |= before != database_index::seen(tx, &n.path)?;
                    for key in &n.keys {
                        tx.execute(
                            "INSERT OR IGNORE INTO notes_keys(key,path) VALUES (?1,?2)",
                            params![key, n.path],
                        )?;
                    }
                    for l in &n.links {
                        tx.execute(
                            "INSERT INTO notes_links(src,raw,key,heading,kind,line,from_utf16,to_utf16) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                            params![n.path, l.raw, l.key, l.heading, l.kind, l.line as i64, l.from_utf16 as i64, l.to_utf16 as i64],
                        )?;
                    }
                    for tag in &n.tags {
                        tx.execute(
                            "INSERT OR IGNORE INTO notes_tags(path,tag) VALUES (?1,?2)",
                            params![n.path, tag],
                        )?;
                    }
                }
                Ok(databases)
            })
            .await
    }
    /// Removes the notes at `paths` and every note below them (a removed folder).
    /// Also tells whether what the database views see changed.
    pub async fn remove(&self, paths: Vec<String>) -> Result<(Vec<String>, bool), CoreError> {
        self.bound_db().await?
            .write(move |tx| {
                let mut gone = Vec::new();
                let mut databases = false;
                for path in &paths {
                    let mut st = tx.prepare(
                        "SELECT path FROM notes_files WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/'",
                    )?;
                    let found: Vec<String> = st
                        .query_map([path], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    for p in found {
                        let before = database_index::seen(tx, &p)?;
                        delete(tx, &p)?;
                        databases |= before != database_index::seen(tx, &p)?;
                        gone.push(p);
                    }
                }
                Ok((gone, databases))
            })
            .await
    }
    pub async fn at_capacity(&self) -> Result<bool, CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                tx.query_row(
                    "SELECT COUNT(*) >= ?1 FROM notes_files",
                    [crate::vault::MAX_NOTES],
                    |row| row.get(0),
                )
            })
            .await
    }
    pub async fn hash_of(&self, path: String) -> Result<Option<String>, CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                tx.query_row(
                    "SELECT hash FROM notes_files WHERE path = ?1",
                    [path],
                    |r| r.get(0),
                )
                .optional()
            })
            .await
    }
    pub async fn candidates(&self, key: String) -> Result<Vec<String>, CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut st = tx.prepare("SELECT path FROM notes_keys WHERE key = ?1")?;
                st.query_map([key], |r| r.get(0))?.collect()
            })
            .await
    }
    pub async fn title(&self, path: String) -> Result<Option<String>, CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                tx.query_row(
                    "SELECT title FROM notes_files WHERE path = ?1",
                    [path],
                    |r| r.get(0),
                )
                .optional()
            })
            .await
    }
    /// Links whose key is one of `path`'s keys, with the source title.
    pub async fn links_to(&self, path: String) -> Result<Vec<(LinkHit, String)>, CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut st = tx.prepare(
                    "SELECT l.src, l.kind, l.key, l.line, l.from_utf16, l.to_utf16, f.title
                     FROM notes_links l JOIN notes_keys k ON k.key = l.key
                     JOIN notes_files f ON f.path = l.src
                     WHERE k.path = ?1 ORDER BY l.src, l.from_utf16",
                )?;
                st.query_map([path], |r| {
                    Ok((
                        (
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ),
                        r.get(6)?,
                    ))
                })?
                .collect()
            })
            .await
    }
    /// Notes holding a link whose key is one of `keys`, sorted.
    pub async fn sources(&self, keys: Vec<String>) -> Result<Vec<String>, CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut st = tx.prepare("SELECT DISTINCT src FROM notes_links WHERE key = ?1")?;
                let mut out = std::collections::BTreeSet::new();
                for key in &keys {
                    for src in st.query_map([key], |r| r.get::<_, String>(0))? {
                        out.insert(src?);
                    }
                }
                Ok(out.into_iter().collect())
            })
            .await
    }
    pub async fn tags(&self) -> Result<Vec<(String, u32)>, CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                let mut st = tx.prepare(
                    "SELECT tag, COUNT(*) FROM notes_tags GROUP BY tag ORDER BY COUNT(*) DESC, tag",
                )?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
            })
            .await
    }
    /// Read tagged notes in path order, stopping before decoding more titles than fit.
    pub async fn with_tag(
        &self,
        tag: String,
        after: Option<String>,
    ) -> Result<(Vec<crate::TaggedNote>, bool), CoreError> {
        self.bound_db()
            .await?
            .read(move |tx| {
                let mut st = tx.prepare(
                    "SELECT f.path, f.title FROM notes_tags t JOIN notes_files f ON f.path = t.path
                     WHERE t.tag = ?1 AND (?2 IS NULL OR f.path > ?2) ORDER BY f.path LIMIT ?3",
                )?;
                let mut rows =
                    st.query(params![tag, after, (crate::service::MAX_ROWS + 1) as i64])?;
                let mut items = Vec::new();
                let mut bytes = 0;
                while let Some(row) = rows.next()? {
                    if items.len() == crate::service::MAX_ROWS {
                        return Ok((items, true));
                    }
                    let mut item = crate::TaggedNote {
                        path: row.get(0)?,
                        title: row.get(1)?,
                    };
                    let size = item.page_size();
                    if bytes + size > crate::tree::PAGE_BYTES {
                        if !items.is_empty() {
                            return Ok((items, true));
                        }
                        // A single imported title can exceed a page. Keep its path
                        // and shorten only the displayed title to guarantee progress.
                        item.title.truncate(
                            item.title
                                .floor_char_boundary(crate::vault::MAX_TITLE_BYTES),
                        );
                        item.title.push('…');
                        bytes += item.page_size();
                    } else {
                        bytes += size;
                    }
                    items.push(item);
                }
                Ok((items, false))
            })
            .await
    }
    /// Every note `(path, title)` sorted by path.
    pub async fn list(&self) -> Result<Vec<(String, String)>, CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                let mut st = tx.prepare("SELECT path, title FROM notes_files ORDER BY path")?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
            })
            .await
    }
}

fn delete(tx: &rusqlite::Transaction<'_>, path: &str) -> rusqlite::Result<()> {
    for table in [
        "notes_files",
        "notes_keys",
        "notes_tags",
        "notes_databases",
        "notes_rows",
    ] {
        tx.execute(&format!("DELETE FROM {table} WHERE path = ?1"), [path])?;
    }
    tx.execute("DELETE FROM notes_links WHERE src = ?1", [path])?;
    Ok(())
}
