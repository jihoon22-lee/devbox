//! Index updates and the committed-document ordering barrier.
use crate::index::{SinkNote, analyze};
use crate::model::{NotesChanged, NotesError};
use crate::service::{NotesService, VAULT};
use crate::tree::Snapshots;
use crate::vault::{self, hidden, is_note};
use crate::{NotesChangedTopic, R};
use devbox_protocol::{Fail, Internal};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
const CHANGED_PATHS: usize = 256;
pub(crate) const BATCH: usize = 500;

/// What one scan or refresh has to tell, kept as it goes so that a failure loses nothing.
#[derive(Default)]
struct Told {
    paths: Vec<String>,
    /// The tree's completeness flipped.
    flipped: bool,
    /// What the database views show changed.
    databases: bool,
    /// The scan was cut short or could not read a folder or a note.
    incomplete: bool,
}

impl NotesService {
    /// Do not wait for an ordinary scan. Only a different root needs the update
    /// lock and a new scan, with the usual partial answers until it finishes.
    pub(crate) async fn ensure_vault(&self) -> R<()> {
        if !self.s.index.current().await {
            let mut partial = self.s.update.lock().await;
            if self.rebind_locked(&mut partial).await? {
                let service = self.clone();
                tokio::spawn(async move {
                    if service.rescan().await.is_err() {
                        tracing::warn!("note index scan failed");
                    }
                });
            }
        }
        Ok(())
    }

    async fn rebind_locked(&self, partial: &mut Option<u64>) -> R<bool> {
        if !self.s.index.bind(true).await.internal("bind note index")? {
            return Ok(false);
        }
        self.s.first_scan_ended.store(false, Ordering::SeqCst);
        self.s.scan_failed.store(false, Ordering::SeqCst);
        self.s.scan_error.store(false, Ordering::SeqCst);
        self.s.behind.lock().expect("behind").clear();
        self.s.omitted.lock().expect("omitted").clear();
        self.s.sink.rebound();
        *self.s.pages.lock().expect("pages") = Default::default();
        self.s.image_checks.lock().expect("pictures").reset();
        *self.s.tree.lock().expect("tree") = Default::default();
        *partial = Some(self.s.docs.commit_revision());
        self.changed(&mut Told {
            databases: true,
            ..Default::default()
        });
        Ok(true)
    }

    /// Catch up to a snapshot taken before IO. An incomplete scan still
    /// consumes saves for readable files. Only rewrites need to retry the
    /// whole scan before planning links.
    pub(crate) async fn sync_committed(&self, require_links: bool) -> R<()> {
        let mut partial = self.s.update.lock().await;
        if self.rebind_locked(&mut partial).await? {
            self.rescan_locked(&mut partial, BATCH).await?;
        }
        let cursor = partial.unwrap_or_else(|| self.s.committed.load(Ordering::SeqCst));
        let changes = self.s.docs.committed_since(cursor);
        if let Some(paths) = changes.paths
            && (!require_links || partial.is_none())
        {
            if changes.revision == cursor {
                return Ok(());
            }
            let paths = paths
                .into_iter()
                .filter(|key| key.root == VAULT)
                .map(|key| key.path)
                .collect();
            self.refresh_locked(paths, &mut partial).await?;
            if let Some(revision) = partial.as_mut() {
                *revision = changes.revision;
            } else {
                self.s.committed.store(changes.revision, Ordering::SeqCst);
            }
        } else {
            self.rescan_locked(&mut partial, BATCH).await?;
        }
        if require_links && partial.is_some() {
            return Err(NotesError::LinkScanIncomplete.into());
        }
        Ok(())
    }

    /// Full scan: unchanged hashes are skipped, missing notes removed.
    pub async fn rescan(&self) -> R<()> {
        self.rescan_by(BATCH).await
    }
    /// [`Self::rescan`] writing `batch` notes at a time (tests use a small one).
    pub(crate) async fn rescan_by(&self, batch: usize) -> R<()> {
        let mut partial = self.s.update.lock().await;
        self.rescan_locked(&mut partial, batch).await
    }
    async fn rescan_locked(&self, partial: &mut Option<u64>, batch: usize) -> R<()> {
        let mut told = Told::default();
        let mut result = self.scan_vault(partial, batch, &mut told).await;
        // A sink can be waiting on the search writer when the root changes.
        // Start the new scan under this same lock. Never publish the old paths for it.
        if !self.s.index.current().await {
            told = Told::default();
            result = self.scan_vault(partial, batch, &mut told).await;
        }
        // The flags first: whoever hears the notice reads them.
        self.s.scan_error.store(result.is_err(), Ordering::SeqCst);
        let failed = result.is_err() || told.incomplete;
        told.databases |= self.s.scan_failed.swap(failed, Ordering::SeqCst) != failed;
        told.databases |= !self.s.first_scan_ended.swap(true, Ordering::SeqCst);
        self.changed(&mut told);
        result
    }
    async fn scan_vault(&self, partial: &mut Option<u64>, batch: usize, told: &mut Told) -> R<()> {
        // Binding is part of the scan. Its errors must also finish the first
        // scan and publish an incomplete result.
        self.rebind_locked(partial).await?;
        // A failed scan must not make later link planning trust an old index.
        partial.get_or_insert_with(|| self.s.committed.load(Ordering::SeqCst));
        let revision = self.s.docs.commit_revision();
        let vault = self.vault().to_path_buf();
        let source = self.s.index.source().await;
        let known = self.s.index.hashes().await.internal("read note index")?;
        let (fresh, removed, bodies, incomplete, omitted) =
            tokio::task::spawn_blocking(move || {
                let scan = vault::scan(&vault);
                let mut incomplete = !scan.omitted.is_empty() || scan.failed;
                let mut seen = std::collections::HashSet::new();
                let (mut fresh, mut bodies) = (Vec::new(), Vec::new());
                for rel in scan.files {
                    let Some((hash, text)) = vault::read_note(&vault, &rel) else {
                        incomplete = true;
                        continue;
                    };
                    seen.insert(rel.clone());
                    if known.get(&rel) == Some(&hash) {
                        continue;
                    }
                    let note = analyze(&rel, hash, text.as_deref());
                    bodies.push(text.unwrap_or_default());
                    fresh.push(note);
                }
                let removed: Vec<String> =
                    known.into_keys().filter(|p| !seen.contains(p)).collect();
                (fresh, removed, bodies, incomplete, scan.omitted)
            })
            .await
            .internal("scan note vault")?;
        *self.s.omitted.lock().expect("omitted") = omitted;
        told.incomplete = incomplete;
        // Before any note leaves the index: the tree must not call itself whole without it.
        told.flipped = incomplete && self.mark_tree(|tree| tree.scanned = false);
        // Remove failed reads before making any new batch visible.
        if !removed.is_empty() {
            self.s.sink.removed(removed.clone()).await;
        }
        let (gone, databases) = self
            .s
            .index
            .remove(removed)
            .await
            .internal("write note index")?;
        told.paths.extend(gone);
        told.databases |= databases;
        let mut fresh = fresh;
        let mut bodies = bodies;
        while !fresh.is_empty() {
            let rest = fresh.split_off(fresh.len().min(batch));
            let rest_bodies = bodies.split_off(bodies.len().min(batch));
            let sink = fresh.iter().zip(bodies).map(|(n, body)| SinkNote {
                path: n.path.clone(),
                title: n.title.clone(),
                body,
            });
            self.s.index.bound_db().await.internal("check note vault")?;
            self.s.sink.indexed(source.clone(), sink.collect()).await;
            bodies = rest_bodies;
            let paths: Vec<String> = fresh.iter().map(|n| n.path.clone()).collect();
            told.databases |= self
                .s
                .index
                .upsert(fresh)
                .await
                .internal("write note index")?;
            told.paths.extend(paths);
            fresh = rest;
            // Readers do not wait for the scan: the new tables need a new version now.
            if told.databases && !fresh.is_empty() {
                self.changed(told);
            }
        }
        if !incomplete {
            // The whole vault was read: nothing is left behind.
            let missed = self.missed();
            self.s.behind.lock().expect("behind").clear();
            told.flipped = self.mark_tree(|tree| {
                tree.scanned = true;
                tree.unread.clear();
            });
            told.databases |= self.missed() != missed;
        }
        if incomplete {
            *partial = Some(revision);
        } else {
            *partial = None;
            self.s.committed.store(revision, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Replay every readable note, then prune all other search results.
    /// Holds the update lock, so no newer refresh is overtaken.
    pub(crate) async fn replay(&self) -> R<()> {
        let mut partial = self.s.update.lock().await;
        if self.rebind_locked(&mut partial).await? {
            self.rescan_locked(&mut partial, BATCH).await?;
        }
        let result = self.replay_locked(&mut partial).await;
        if !self.s.index.current().await {
            return self.rescan_locked(&mut partial, BATCH).await;
        }
        result
    }
    async fn replay_locked(&self, partial: &mut Option<u64>) -> R<()> {
        let source = self.s.index.source().await;
        // A path can disappear or change between rescan and replay, then
        // return with its old hash. That hash would skip the next rescan.
        let known = self.s.index.hashes().await;
        let root = self.vault().to_path_buf();
        let scan = tokio::task::spawn_blocking(move || vault::scan(&root))
            .await
            .internal("scan note vault")?;
        // The same capped set as rescan is complete. A failed lookup or
        // enumeration still allows pruning, but requires another replay.
        let mut complete = known.is_ok() && !scan.failed;
        let mut known = known.unwrap_or_default();
        let mut sent = Vec::with_capacity(scan.files.len());
        for batch in scan.files.chunks(BATCH) {
            let root = self.vault().to_path_buf();
            let batch: Vec<_> = batch.iter().map(|p| (p.clone(), known.remove(p))).collect();
            let (notes, unreadable, unchanged) = tokio::task::spawn_blocking(move || {
                let mut notes = Vec::with_capacity(batch.len());
                let mut unreadable = Vec::new();
                let mut unchanged = true;
                for (rel, expected) in batch {
                    let Some((hash, text)) = vault::read_note(&root, &rel) else {
                        unreadable.push(rel);
                        continue;
                    };
                    unchanged &= expected.as_ref() == Some(&hash);
                    let title = analyze(&rel, hash, text.as_deref()).title;
                    notes.push(SinkNote {
                        path: rel,
                        title,
                        body: text.unwrap_or_default(),
                    });
                }
                (notes, unreadable, unchanged)
            })
            .await
            .internal("read note vault")?;
            complete &= unchanged && unreadable.is_empty();
            if !unreadable.is_empty() {
                self.s.sink.removed(unreadable).await;
            }
            if !notes.is_empty() {
                sent.extend(notes.iter().map(|n| n.path.clone()));
                self.s.index.bound_db().await.internal("check note vault")?;
                self.s.sink.indexed(source.clone(), notes).await;
            }
        }
        complete &= known.is_empty();
        self.s.index.bound_db().await.internal("check note vault")?;
        self.s.sink.retain(sent, complete).await;
        if !complete {
            partial.get_or_insert_with(|| self.s.committed.load(Ordering::SeqCst));
            return Err(Fail::Internal("note replay was incomplete".into()));
        }
        Ok(())
    }

    /// Refreshes again what a refresh left out. Takes no lock and reads no file when
    /// there is nothing.
    pub(crate) async fn catch_up(&self) -> R<()> {
        if self.s.behind.lock().expect("behind").is_empty() {
            return Ok(());
        }
        let mut partial = self.s.update.lock().await;
        let behind = self.s.behind.lock().expect("behind").clone();
        self.refresh_locked(behind.into_iter().collect(), &mut partial)
            .await
    }

    /// A folder or a note may be missing from the index for want of reading or writing.
    pub(crate) fn missed(&self) -> bool {
        self.s.scan_failed.load(Ordering::SeqCst)
            || !self.s.behind.lock().expect("behind").is_empty()
            || !self.s.tree.lock().expect("tree").unread.is_empty()
    }

    /// Re-reads the given vault paths (notes, or removed folders).
    pub(crate) async fn refresh(&self, paths: Vec<String>) -> R<()> {
        let mut partial = self.s.update.lock().await;
        self.refresh_locked(paths, &mut partial).await
    }
    pub(crate) async fn refresh_locked(
        &self,
        paths: Vec<String>,
        partial: &mut Option<u64>,
    ) -> R<()> {
        if self.rebind_locked(partial).await? {
            return self.rescan_locked(partial, BATCH).await;
        }
        let mut told = Told::default();
        let missed = self.missed();
        let mut done = BTreeSet::new();
        let wanted: Vec<String> = paths.iter().filter(|p| !hidden(p)).cloned().collect();
        let result = self.read_again(paths, partial, &mut told, &mut done).await;
        if !self.s.index.current().await {
            return self.rescan_locked(partial, BATCH).await;
        }
        {
            let mut behind = self.s.behind.lock().expect("behind");
            for path in wanted {
                match done.contains(&path) {
                    true => behind.remove(&path),
                    false => behind.insert(path),
                };
            }
        }
        told.databases |= self.missed() != missed;
        // Also after a failure: the next scan skips what was written here as unchanged.
        self.changed(&mut told);
        result
    }
    async fn read_again(
        &self,
        paths: Vec<String>,
        partial: &mut Option<u64>,
        told: &mut Told,
        done: &mut BTreeSet<String>,
    ) -> R<()> {
        // Read, or found to be gone: no longer missing for want of reading.
        let source = self.s.index.source().await;
        let mut settled = Vec::new();
        for path in paths {
            if hidden(&path) {
                continue;
            }
            let (root, rel) = (self.vault().to_path_buf(), path.clone());
            let read = tokio::task::spawn_blocking(move || vault::read_checked(&root, &rel))
                .await
                .internal("read note")?;
            let readable = !matches!(&read, Err(e) if e.kind() != std::io::ErrorKind::NotFound);
            if readable {
                settled.push(path.clone());
            }
            let name = path.clone();
            match read {
                Ok((hash, text)) if is_note(&path) => {
                    let known = self.s.index.hash_of(path.clone()).await;
                    let known = known.internal("read note index")?;
                    // The update lock serializes this check and insertion with all scans.
                    if known.is_none()
                        && self
                            .s
                            .index
                            .at_capacity()
                            .await
                            .internal("read note index")?
                    {
                        self.s.scan_failed.store(true, Ordering::SeqCst);
                        told.flipped |= self.mark_tree(|tree| tree.scanned = false);
                        partial.get_or_insert_with(|| self.s.committed.load(Ordering::SeqCst));
                        self.s.omitted.lock().expect("omitted").insert(name.clone());
                        done.insert(name);
                        continue;
                    }
                    if known.as_deref() == Some(hash.as_str()) {
                        self.s.omitted.lock().expect("omitted").remove(&name);
                        done.insert(name);
                        continue;
                    }
                    let note = analyze(&path, hash, text.as_deref());
                    let sink = SinkNote {
                        path: note.path.clone(),
                        title: note.title.clone(),
                        body: text.unwrap_or_default(),
                    };
                    self.s.sink.indexed(source.clone(), vec![sink]).await;
                    told.databases |= self
                        .s
                        .index
                        .upsert(vec![note])
                        .await
                        .internal("write note index")?;
                    told.paths.push(path);
                }
                Ok(_) => {}
                Err(error) => {
                    // Hide inaccessible cached content, but do not conclude
                    // that its references disappeared with the index entry.
                    if error.kind() != std::io::ErrorKind::NotFound {
                        partial.get_or_insert_with(|| self.s.committed.load(Ordering::SeqCst));
                        told.flipped |= self.mark_tree(|tree| {
                            tree.unread.insert(path.clone());
                        });
                    }
                    self.s.sink.removed(vec![path.clone()]).await;
                    let gone = self.s.index.remove(vec![path]).await;
                    let (gone, databases) = gone.internal("write note index")?;
                    told.paths.extend(gone);
                    told.databases |= databases;
                }
            }
            self.s.omitted.lock().expect("omitted").remove(&name);
            // The index has what the file says.
            if readable {
                done.insert(name);
            }
        }
        told.flipped |= self.mark_tree(|tree| {
            for path in &settled {
                tree.unread.remove(path);
            }
        });
        Ok(())
    }
    fn mark_tree(&self, change: impl FnOnce(&mut Snapshots)) -> bool {
        self.s.tree.lock().expect("tree").mark(change)
    }
    /// Screens read again on a new `rev`, so a flip of the tree's completeness is told
    /// even when no note changed.
    /// Takes what is told; `incomplete` stays for the end of the scan.
    fn changed(&self, told: &mut Told) {
        let mut paths = std::mem::take(&mut told.paths);
        let flipped = std::mem::take(&mut told.flipped);
        let databases = std::mem::take(&mut told.databases);
        if paths.is_empty() && !flipped && !databases {
            return;
        }
        paths.truncate(CHANGED_PATHS);
        let rev = self.s.rev.fetch_add(1, Ordering::SeqCst) + 1;
        // After `rev`, so that it is never above it.
        if databases {
            self.s.databases_rev.fetch_add(1, Ordering::SeqCst);
        }
        self.s.hub.publish::<NotesChangedTopic>(
            rev,
            &NotesChanged {
                rev: rev.to_string(),
                paths,
                databases,
            },
        );
    }
}
