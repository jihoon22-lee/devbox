//! External change observation: the vault (recursive) and the parent folders of
//! claimed documents (non-recursive) through inotify, batched for 300 ms.
//! A change is published only when the content hash differs (R8).
use crate::model::{DiskRev, DocKey, DocumentChanged};
use crate::scope::is_internal;
use crate::sys::{open_dir, read_at};
use devbox_core::Hub;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[path = "watch_feed.rs"]
mod feed;
use feed::{ARRIVED, Batch, GONE};

const EVENT_CHANNEL_CAP: usize = 256;
const MAX_KNOWN_PATHS: usize = 8_192;
const MAX_WATCHED_DIRS: usize = 256;
/// Notes looked at below the folders of one batch: the cap of the notes' own first scan.
const MAX_FOLDER_NOTES: usize = 20_000;

#[derive(Default)]
struct State {
    vault: Option<(String, PathBuf)>,
    dirs: HashMap<PathBuf, usize>,
    watched_dirs: HashSet<PathBuf>,
    docs: HashMap<PathBuf, DocKey>,
    paths: HashMap<DocKey, PathBuf>,
    /// Last content hash seen per path (`None` = absent).
    known: HashMap<PathBuf, Option<String>>,
}

impl State {
    fn record_known(&mut self, path: PathBuf, hash: Option<String>) {
        if !self.known.contains_key(&path) && self.known.len() >= MAX_KNOWN_PATHS {
            let docs = &self.docs;
            self.known.retain(|p, _| docs.contains_key(p));
            if self.known.len() >= MAX_KNOWN_PATHS
                && let Some(evict) = self.known.keys().next().cloned()
            {
                self.known.remove(&evict);
            }
        }
        self.known.insert(path, hash);
    }
}

pub struct Watch {
    /// Its own lock, because watching the vault walks all of it. Taken before `state`,
    /// never while `state` is held.
    watcher: Mutex<Option<RecommendedWatcher>>,
    state: Mutex<State>,
    hub: Arc<Hub>,
    rev: Arc<AtomicU64>,
    #[cfg(test)]
    feed: Mutex<Option<(mpsc::Sender<feed::Message>, Arc<feed::Signals>)>>,
}

impl Watch {
    pub fn new(hub: Arc<Hub>, rev: Arc<AtomicU64>) -> Self {
        Self {
            watcher: Mutex::default(),
            state: Mutex::default(),
            hub,
            rev,
            #[cfg(test)]
            feed: Mutex::default(),
        }
    }
    /// What the kernel sends when its queue overflowed.
    #[cfg(test)]
    fn overflow(&self) {
        let (tx, signals) = self.feed.lock().expect("feed").clone().expect("started");
        let event = notify::Event::new(notify::EventKind::Other);
        feed::forward(
            &tx,
            &signals,
            Ok(event.set_flag(notify::event::Flag::Rescan)),
        );
    }
    /// Creates the inotify watcher and its batching task (needs a tokio runtime).
    pub fn start(self: &Arc<Self>) {
        let mut slot = self.watcher.lock().expect("watcher");
        if slot.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAP);
        let signals = Arc::new(feed::Signals::default());
        #[cfg(test)]
        {
            *self.feed.lock().expect("feed") = Some((tx.clone(), signals.clone()));
        }
        let seen = signals.clone();
        let handler = move |event| feed::forward(&tx, &seen, event);
        let config = notify::Config::default().with_follow_symlinks(false);
        match RecommendedWatcher::new(handler, config) {
            Ok(watcher) => *slot = Some(watcher),
            Err(_) => {
                tracing::warn!("document watcher unavailable");
                return;
            }
        }
        tokio::spawn(feed::run(rx, signals, Arc::downgrade(self)));
    }
    pub fn watch_vault(&self, id: &str, root: &Path) {
        let mut slot = self.watcher.lock().expect("watcher");
        let Some(watcher) = slot.as_mut() else {
            return;
        };
        if watcher.watch(root, RecursiveMode::Recursive).is_ok() {
            let mut st = self.state.lock().expect("watch");
            st.watched_dirs.retain(|d| !d.starts_with(root));
            st.vault = Some((id.into(), root.into()));
        } else {
            tracing::warn!("vault watch unavailable");
        }
    }
    fn in_vault(st: &State, path: &Path) -> bool {
        st.vault
            .as_ref()
            .is_some_and(|(_, root)| path.starts_with(root))
    }
    /// Watches a claimed document's folder and remembers its current hash.
    pub fn add(&self, key: &DocKey, abs: PathBuf, hash: Option<String>) {
        let mut st = self.state.lock().expect("watch");
        st.record_known(abs.clone(), hash);
        if st.paths.contains_key(key) {
            return;
        }
        let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
        let count = st.dirs.entry(dir.clone()).or_default();
        *count += 1;
        let first = *count == 1;
        let outside = first && !Self::in_vault(&st, &dir);
        st.docs.insert(abs.clone(), key.clone());
        st.paths.insert(key.clone(), abs);
        drop(st);
        if outside {
            self.watch_folder(dir);
        }
    }
    fn watch_folder(&self, dir: PathBuf) {
        let mut slot = self.watcher.lock().expect("watcher");
        let mut st = self.state.lock().expect("watch");
        if !st.dirs.contains_key(&dir) || st.watched_dirs.contains(&dir) {
            return;
        }
        if st.watched_dirs.len() >= MAX_WATCHED_DIRS {
            tracing::debug!(
                limit = MAX_WATCHED_DIRS,
                "document folder watch limit reached"
            );
        } else if let Some(watcher) = slot.as_mut() {
            if watcher.watch(&dir, RecursiveMode::NonRecursive).is_ok() {
                st.watched_dirs.insert(dir);
            } else {
                tracing::debug!("document folder watch unavailable");
            }
        }
    }
    pub fn remove(&self, key: &DocKey) {
        let mut st = self.state.lock().expect("watch");
        let Some(abs) = st.paths.remove(key) else {
            return;
        };
        st.docs.remove(&abs);
        if !Self::in_vault(&st, &abs) {
            st.known.remove(&abs);
        }
        let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
        let last = match st.dirs.get_mut(&dir) {
            Some(count) => {
                *count -= 1;
                *count == 0
            }
            None => false,
        };
        if !last {
            return;
        }
        st.dirs.remove(&dir);
        let watched = st.watched_dirs.contains(&dir);
        drop(st);
        if !watched {
            return;
        }
        let mut slot = self.watcher.lock().expect("watcher");
        let mut st = self.state.lock().expect("watch");
        if !st.dirs.contains_key(&dir)
            && st.watched_dirs.remove(&dir)
            && !Self::in_vault(&st, &dir)
            && let Some(watcher) = slot.as_mut()
        {
            let _ = watcher.unwatch(&dir);
        }
    }
    #[cfg(test)]
    pub fn watching(&self, key: &DocKey) -> bool {
        self.state.lock().expect("watch").paths.contains_key(key)
    }
    /// Follows a move made by this service; the old path is known to be gone.
    pub fn rekey(&self, old: &DocKey, new: &DocKey, abs: PathBuf) {
        let (old_abs, hash) = {
            let st = self.state.lock().expect("watch");
            let Some(old_abs) = st.paths.get(old).cloned() else {
                return;
            };
            let hash = st.known.get(&old_abs).cloned().flatten();
            (old_abs, hash)
        };
        self.remove(old);
        self.note(&old_abs, None);
        self.add(new, abs, hash);
    }
    /// Records a revision this service wrote itself so its echo is not published.
    pub fn note(&self, abs: &Path, hash: Option<String>) {
        self.state
            .lock()
            .expect("watch")
            .record_known(abs.into(), hash);
    }
    fn key_for(st: &State, path: &Path) -> Option<DocKey> {
        if let Some(key) = st.docs.get(path) {
            return Some(key.clone());
        }
        let (id, root) = st.vault.as_ref()?;
        let rel = path.strip_prefix(root).ok()?.to_str()?;
        (!rel.is_empty()).then(|| DocKey {
            root: id.clone(),
            path: rel.into(),
        })
    }
    /// What a batch stands for, and whether that cannot tell all of it. A vault folder
    /// may have got notes before it got its watch, and a path that is gone may have been
    /// a folder with open documents.
    fn expand(&self, batch: &Batch) -> (HashSet<PathBuf>, bool) {
        let root = self.state.lock().expect("watch").vault.clone();
        let root = root.map(|(_, root)| root);
        let mut out: HashSet<PathBuf> = batch.keys().cloned().collect();
        let (mut budget, mut reread) = (MAX_FOLDER_NOTES, false);
        for (path, how) in batch {
            match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.is_dir() && how & (ARRIVED | GONE) != 0 => {
                    let Some(root) = root.as_deref() else {
                        continue;
                    };
                    let visible = path
                        .strip_prefix(root)
                        .is_ok_and(|rel| !rel.as_os_str().is_empty() && !rel.iter().any(hidden));
                    if !visible {
                        continue;
                    }
                    // Another folder under the same name: the old one's notes are gone,
                    // and only reading everything again finds which those were.
                    if how & GONE != 0 {
                        self.forget_below(path, &mut out);
                        reread = true;
                    }
                    if how & ARRIVED == 0 {
                        continue;
                    }
                    // A folder that itself arrived walks what is below it.
                    let mut above = path.ancestors().skip(1);
                    if above
                        .any(|a| a != root && batch.get(a).is_some_and(|how| how & ARRIVED != 0))
                    {
                        continue;
                    }
                    let (folders, whole) = notes_below(path, &mut out, &mut budget);
                    if !whole {
                        tracing::warn!("a vault folder was not read completely");
                        reread = true;
                    }
                    // Told as gone once: that must not hide the next time it goes.
                    let mut st = self.state.lock().expect("watch");
                    for folder in folders {
                        st.known.remove(&folder);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.forget_below(path, &mut out);
                }
                _ => {}
            }
        }
        (out, reread)
    }
    /// The folder's own event takes its notes along; forget them, so that the same bytes
    /// coming back are told again. Open documents there are looked at.
    fn forget_below(&self, path: &Path, out: &mut HashSet<PathBuf>) {
        let mut st = self.state.lock().expect("watch");
        let State { docs, known, .. } = &mut *st;
        known.retain(|p, _| p == path || docs.contains_key(p) || !p.starts_with(path));
        out.extend(docs.keys().filter(|p| p.starts_with(path)).cloned());
    }
}

impl feed::Look for Watch {
    fn check(&self, batch: Batch) -> bool {
        let (paths, reread) = self.expand(&batch);
        for path in paths {
            let Some(key) = Self::key_for(&self.state.lock().expect("watch"), &path) else {
                continue;
            };
            if is_internal(&key.path) {
                continue;
            }
            let Some(rev) = disk_rev(&path) else { continue };
            let hash = rev.as_ref().map(|r| r.hash.clone());
            {
                let mut st = self.state.lock().expect("watch");
                if st.known.get(&path) == Some(&hash) {
                    continue;
                }
                st.record_known(path.clone(), hash);
            }
            let rev_no = self.rev.fetch_add(1, Ordering::SeqCst) + 1;
            self.hub
                .publish::<crate::DocumentsChanged>(rev_no, &DocumentChanged { key, rev });
        }
        reread
    }
    /// The kernel dropped events, and folders may have missed their watch.
    fn watch_again(&self) {
        let mut slot = self.watcher.lock().expect("watcher");
        let vault = self.state.lock().expect("watch").vault.clone();
        if let (Some(watcher), Some((_, root))) = (slot.as_mut(), vault)
            && watcher.watch(&root, RecursiveMode::Recursive).is_err()
        {
            tracing::warn!("vault watch unavailable");
        }
    }
    /// What was told is unknown, so every reader is told to read again.
    fn look_again(&self) {
        let open: Batch = {
            let mut st = self.state.lock().expect("watch");
            let State { docs, known, .. } = &mut *st;
            known.retain(|p, _| docs.contains_key(p));
            docs.keys().map(|path| (path.clone(), 0)).collect()
        };
        self.hub.resync::<crate::DocumentsChanged>();
        self.check(open);
    }
}

fn hidden(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

/// Adds the notes below `dir`, following no link and entering no hidden folder. Returns
/// the folders walked, and `false` if something could not be read or was cut.
fn notes_below(
    dir: &Path,
    notes: &mut HashSet<PathBuf>,
    budget: &mut usize,
) -> (Vec<PathBuf>, bool) {
    let (mut stack, mut folders) = (vec![dir.to_path_buf()], Vec::new());
    let mut whole = true;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            whole = false;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                whole = false;
                continue;
            };
            if hidden(&entry.file_name()) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                whole = false;
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            {
                if *budget > 0 {
                    *budget -= 1;
                    notes.insert(path);
                } else {
                    whole = false;
                }
            }
        }
        folders.push(dir);
    }
    (folders, whole)
}

/// `Some(None)` = absent, `None` = not a readable regular file (skip).
fn disk_rev(path: &Path) -> Option<Option<DiskRev>> {
    let (parent, name) = (path.parent()?, path.file_name()?.to_str()?);
    let dir = match open_dir(parent) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    match read_at(&dir, name, 0) {
        Ok(file) => Some(file.map(|f| f.rev)),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_cache_prunes_unclaimed_entries_at_cap_and_preserves_claimed_docs() {
        let mut st = State::default();
        let claimed = PathBuf::from("/vault/open.md");
        st.docs.insert(
            claimed.clone(),
            DocKey {
                root: "vault".into(),
                path: "open.md".into(),
            },
        );
        st.record_known(claimed.clone(), Some("h-open".into()));
        for i in 0..MAX_KNOWN_PATHS {
            st.record_known(PathBuf::from(format!("/vault/n-{i}.md")), Some("h".into()));
        }
        assert!(st.known.len() <= MAX_KNOWN_PATHS);
        assert_eq!(st.known.get(&claimed), Some(&Some("h-open".into())));
    }

    #[tokio::test]
    async fn watched_dirs_respects_cap_and_releases_on_remove() {
        let dir = tempfile::tempdir().expect("tempdir");
        let watch = Arc::new(Watch::new(
            Arc::new(Hub::new()),
            Arc::new(AtomicU64::new(0)),
        ));
        watch.start();
        let mut keys = Vec::new();
        for i in 0..(MAX_WATCHED_DIRS + 8) {
            let sub = dir.path().join(format!("d-{i}"));
            std::fs::create_dir(&sub).expect("subdir");
            let key = DocKey {
                root: "project:p".into(),
                path: format!("d-{i}/f.txt"),
            };
            watch.add(&key, sub.join("f.txt"), None);
            keys.push(key);
        }
        let watched_count = watch.state.lock().expect("watch").watched_dirs.len();
        assert!(watched_count <= MAX_WATCHED_DIRS);
        for key in &keys {
            watch.remove(key);
        }
        assert!(watch.state.lock().expect("watch").watched_dirs.is_empty());
    }
}
#[cfg(test)]
#[path = "watch_tests.rs"]
mod watch_tests;
