//! Files and folders of a view by name. The list of files is Git's, or a walk without Git; only
//! the entries that are answered are looked at on disk.
use crate::changes::refusal;
use crate::root::{Private, Root, check, is_git};
use crate::service::blocking;
use crate::*;
use devbox_documents::EntryKind;
use devbox_git::untrusted::{MAX_NAME_BYTES, MAX_NAMES_BYTES, UntrustedError, UntrustedFolder};
use devbox_protocol::{Fail, Internal};
use rustix::fs::{AtFlags, Dir, FileType, OFlags, fstat, statat};
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MAX_FILES: usize = 20_000;
const MAX_FOLDERS: usize = 20_000;
const MAX_HITS: u32 = 200;
/// A walk and a check of names on disk answer what they have by then: the search runs while
/// the user types, and a repository can hold names that are slow to look at.
pub(crate) const WALK_TIME: Duration = Duration::from_secs(2);
const KEPT: Duration = Duration::from_secs(30);

pub(crate) struct Listing {
    /// Sorted by name.
    files: Vec<String>,
    /// The folders above the files, those nearest to the top first: each is the beginning of a
    /// file's name, as that file's index and the folder's length. A copy of each could add up to
    /// gigabytes for the names an index can hold.
    folders: Vec<(u32, u32)>,
    truncated: bool,
}

impl Listing {
    fn new(mut files: Vec<String>, mut truncated: bool) -> Self {
        files.sort_unstable();
        // How many folders each level has, and then which of them are kept: those of the levels
        // that fit, and the first ones of the level that does not.
        let mut counts: Vec<usize> = Vec::new();
        each_folder(&files, |_, level, _| {
            if level == counts.len() {
                counts.push(0);
            }
            counts[level] += 1;
        });
        let mut room = MAX_FOLDERS;
        for count in &mut counts {
            truncated |= *count > room;
            *count = (*count).min(room);
            room -= *count;
        }
        let mut kept = Vec::with_capacity(MAX_FOLDERS - room);
        each_folder(&files, |file, level, end| {
            if counts[level] > 0 {
                counts[level] -= 1;
                kept.push((level, file as u32, end as u32));
            }
        });
        // Stable, so names keep their order within a level.
        kept.sort_by_key(|&(level, ..)| level);
        Self {
            folders: kept.into_iter().map(|(_, file, end)| (file, end)).collect(),
            files,
            truncated,
        }
    }

    fn folders(&self) -> impl Iterator<Item = &str> {
        let folders = self.folders.iter();
        folders.map(|&(file, end)| &self.files[file as usize][..end as usize])
    }
}

/// Calls `found` once for every folder above sorted names, with the index of the first name in
/// it, its level (0 at the top) and its length. A folder is new where a name stops being like the
/// one before it, so the work is that of reading the names once.
fn each_folder(files: &[String], mut found: impl FnMut(usize, usize, usize)) {
    let mut before: &[u8] = &[];
    for (file, name) in files.iter().enumerate() {
        let name = name.as_bytes();
        let same = name.iter().zip(before).take_while(|(a, b)| a == b).count();
        let ends = name.iter().enumerate().filter(|&(_, byte)| *byte == b'/');
        for (level, (end, _)) in ends.enumerate() {
            if end >= same {
                found(file, level, end);
            }
        }
        before = name;
    }
}

/// What the calls waiting for one list are told: the list, or why there is none.
type Made = std::result::Result<Arc<Listing>, Arc<Fail<FoldersError>>>;

/// A view's list while it is being made.
pub(crate) type Making = Arc<Mutex<Option<watch::Receiver<Option<Made>>>>>;

/// The list of the view searched last, for typing on in the same view.
pub(crate) type Cache = Arc<Mutex<Option<Cached>>>;

pub(crate) struct Cached {
    view: String,
    at: Instant,
    listing: Arc<Listing>,
}

impl FoldersService {
    pub async fn find(self: &Arc<Self>, query: FolderFind) -> Result<FolderHits> {
        if !(1..=MAX_HITS).contains(&query.limit) {
            return Err(FoldersError::InvalidInput.into());
        }
        // Also when the list is kept: the view must still be there and readable.
        let folder = self.within(&query.view, |root, _| root.readable()).await?;
        let listing = self.list(&query.view, folder).await?;
        self.within(&query.view, move |root, private| {
            let limit = query.limit as usize;
            hits(root, private, &listing, &query.query, limit, WALK_TIME)
        })
        .await
    }

    /// The kept list, or the one being made. It is made in a task of its own, because a call
    /// can be dropped while the walk goes on: the next one then waits for that walk.
    async fn list(self: &Arc<Self>, view: &str, folder: std::fs::File) -> Result<Arc<Listing>> {
        let mut made = {
            let making = self.making(view)?;
            let mut slot = making.lock().unwrap_or_else(PoisonError::into_inner);
            // Looked at under the slot's lock, where a finished list moves to the kept one.
            if let Some(listing) = self.kept(view) {
                return Ok(listing);
            }
            match slot.as_ref() {
                // A closed channel with nothing in it is a task that ended without an answer.
                Some(made) if made.has_changed().is_ok() => made.clone(),
                _ => {
                    let (send, made) = watch::channel(None);
                    *slot = Some(made.clone());
                    let (service, view, making) = (self.clone(), view.to_owned(), making.clone());
                    tokio::spawn(async move {
                        let listing = service.listing(&view, folder).await;
                        let result = listing.map(Arc::new).map_err(Arc::new);
                        let mut slot = making.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Ok(listing) = &result {
                            service.keep(view, listing.clone());
                        }
                        *slot = None;
                        send.send_replace(Some(result));
                    });
                    made
                }
            }
        };
        let result = made.wait_for(Option::is_some).await;
        let result = result.internal("wait for a file list")?.clone();
        match result {
            Some(Ok(listing)) => Ok(listing),
            Some(Err(failure)) => Err(match &*failure {
                Fail::Domain(error) => Fail::Domain(error.clone()),
                Fail::Internal(message) => Fail::Internal(message.clone()),
            }),
            None => Err(Fail::Internal("a file list without an answer".into())),
        }
    }

    async fn listing(&self, view: &str, folder: std::fs::File) -> Result<Listing> {
        #[cfg(test)]
        self.lists_made
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match UntrustedFolder::open(folder).await {
            Ok(Some(repository)) => {
                let found = repository.files(MAX_FILES).await.map_err(refusal)?;
                blocking(move || Ok(Listing::new(found.paths, found.truncated))).await
            }
            Ok(None) | Err(UntrustedError::OldGit) => {
                #[cfg(test)]
                let (entered, hold) = (self.walk_entered.clone(), self.walk_hold.clone());
                self.within(view, move |root, private| {
                    #[cfg(test)]
                    let _held = {
                        entered.notify_one();
                        hold.blocking_lock_owned()
                    };
                    walk(root, private, WALK_TIME, MAX_NAMES_BYTES)
                })
                .await
            }
            Err(error) => Err(refusal(error)),
        }
    }

    fn kept(&self, view: &str) -> Option<Arc<Listing>> {
        let cache = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .as_ref()
            .filter(|cached| cached.view == view && cached.at.elapsed() < KEPT)
            .map(|cached| cached.listing.clone())
    }

    fn keep(&self, view: String, listing: Arc<Listing>) {
        let at = Instant::now();
        let cache = self.listed.clone();
        *cache.lock().unwrap_or_else(PoisonError::into_inner) = Some(Cached { view, at, listing });
        // Dropped then, rather than held until the next search, which may never come.
        tokio::spawn(async move {
            tokio::time::sleep(KEPT).await;
            let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
            if cache.as_ref().is_some_and(|cached| cached.at == at) {
                *cache = None;
            }
        });
    }
}

/// The files below a folder without Git, nearest first. No link, private folder or hidden name
/// is entered or listed, and a folder that cannot be read is passed over. After `time` it ends
/// with what it has. `bytes` is the total of the names it may keep.
fn walk(root: &Root, private: &Private, time: Duration, mut bytes: usize) -> Result<Listing> {
    let started = Instant::now();
    let (mut files, mut truncated) = (Vec::new(), false);
    let mut queue = VecDeque::from([String::new()]);
    let mut folders = 0;
    while let Some(dir) = queue.pop_front() {
        let folder = match root.below(&dir, OFlags::RDONLY | OFlags::DIRECTORY) {
            Ok(folder) => folder,
            Err(Fail::Domain(_)) => continue,
            Err(error) => return Err(error),
        };
        let Ok(rows) = Dir::read_from(&folder) else {
            continue;
        };
        for row in rows.map_while(std::result::Result::ok) {
            if started.elapsed() >= time {
                return Ok(Listing::new(files, true));
            }
            let Ok(name) = row.file_name().to_str() else {
                continue;
            };
            if name.starts_with('.') || is_git(name) {
                continue;
            }
            let path = if dir.is_empty() {
                name.to_owned()
            } else {
                format!("{dir}/{name}")
            };
            if private.named(&root.path.join(&path)) {
                continue;
            }
            let Ok(stat) = statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            if private.is(stat.st_dev, stat.st_ino) {
                continue;
            }
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::Directory if folders < MAX_FOLDERS => {
                    folders += 1;
                    queue.push_back(path);
                }
                FileType::Directory => truncated = true,
                FileType::RegularFile if path.len() >= MAX_NAME_BYTES => truncated = true,
                FileType::RegularFile if files.len() < MAX_FILES && path.len() <= bytes => {
                    bytes -= path.len();
                    files.push(path);
                }
                FileType::RegularFile => return Ok(Listing::new(files, true)),
                _ => {}
            }
        }
    }
    Ok(Listing::new(files, truncated))
}

/// The best `limit` entries of the list and its folders that are there and may be shown, as
/// far as `time` allows looking at them.
fn hits(
    root: &Root,
    private: &Private,
    listing: &Listing,
    query: &str,
    limit: usize,
    time: Duration,
) -> Result<FolderHits> {
    let files = listing.files.iter().map(|f| (f.as_str(), EntryKind::File));
    let folders = listing.folders().map(|f| (f, EntryKind::Directory));
    let query = query.trim();
    let mut ranked: Vec<_> = files
        .chain(folders)
        .filter_map(|(path, kind)| {
            if query.is_empty() {
                return Some((Reverse(0), 0, path, kind));
            }
            let (score, _) = devbox_search::files::score(query, path, false)?;
            Some((Reverse(score), path.len(), path, kind))
        })
        .collect();
    ranked.sort_unstable_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    let (mut items, mut truncated) = (Vec::new(), listing.truncated);
    let started = Instant::now();
    for (_, _, path, kind) in ranked {
        if items.len() == limit {
            break;
        }
        if started.elapsed() >= time {
            truncated = true;
            break;
        }
        if is_there(root, private, path, kind)? {
            items.push(FolderHit {
                path: path.to_owned(),
                kind,
            });
        }
    }
    Ok(FolderHits { items, truncated })
}

/// Git lists deleted files, links and submodules, and names below a private folder.
fn is_there(root: &Root, private: &Private, path: &str, kind: EntryKind) -> Result<bool> {
    let found = check(root, private, path).and_then(|()| root.below(path, OFlags::PATH));
    match found {
        Ok(fd) => {
            let stat = fstat(&fd).map_err(|e| Fail::Internal(format!("stat a found file: {e}")))?;
            let found = FileType::from_raw_mode(stat.st_mode);
            Ok(match kind {
                EntryKind::Directory => found == FileType::Directory,
                _ => found == FileType::RegularFile,
            })
        }
        Err(Fail::Domain(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn a_walk_ends_at_its_time_limit() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        std::fs::write(path.join("file"), "").expect("fixture file");
        let root = Root::open(path).expect("fixture");
        let private = Private::resolve(&[]);
        let ended = walk(&root, &private, Duration::ZERO, MAX_NAMES_BYTES).expect("walk");
        assert!(ended.files.is_empty() && ended.truncated);
        let whole = walk(&root, &private, Duration::MAX, MAX_NAMES_BYTES).expect("walk");
        assert_eq!(whole.files, ["file"]);
        assert!(!whole.truncated);
    }

    #[test]
    fn looking_at_found_names_ends_at_its_time_limit() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        std::fs::write(path.join("file"), "").expect("fixture file");
        let root = Root::open(path).expect("fixture");
        let private = Private::resolve(&[]);
        let listing = Listing::new(vec!["file".into()], false);
        let ended = hits(&root, &private, &listing, "", 10, Duration::ZERO).expect("hits");
        assert!(ended.items.is_empty() && ended.truncated);
        let whole = hits(&root, &private, &listing, "", 10, Duration::MAX).expect("hits");
        assert_eq!(whole.items.len(), 1);
        assert!(!whole.truncated);
    }

    #[tokio::test]
    async fn one_list_of_a_view_is_made_at_a_time() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        let service = FoldersService::new(Vec::new());
        let view = service.open(path).await.expect("open").id;
        let query = FolderFind {
            view,
            query: String::new(),
            limit: 1,
        };
        let (first, second) = tokio::join!(service.find(query.clone()), service.find(query));
        assert!(first.is_ok() && second.is_ok());
        assert_eq!(service.lists_made.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn a_dropped_call_starts_no_second_walk() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        std::fs::write(path.join("file"), "").expect("fixture file");
        let service = FoldersService::new(Vec::new());
        let view = service.open(path).await.expect("open").id;
        let query = FolderFind {
            view,
            query: String::new(),
            limit: 1,
        };
        let held = service.walk_hold.clone().lock_owned().await;
        tokio::select! {
            _ = service.find(query.clone()) => panic!("the walk is held"),
            () = service.walk_entered.notified() => {}
        }
        let (second, ()) = tokio::join!(service.find(query), async { drop(held) });
        assert_eq!(second.expect("find").items.len(), 1);
        assert_eq!(service.lists_made.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn waiting_calls_share_a_failure() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        let made = std::process::Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(&path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .expect("fixture Git");
        assert!(made.success());
        std::fs::write(path.join(".git/index"), "broken").expect("fixture index");
        let service = FoldersService::new(Vec::new());
        let view = service.open(path).await.expect("open").id;
        let query = FolderFind {
            view,
            query: String::new(),
            limit: 1,
        };
        let (first, second) = tokio::join!(service.find(query.clone()), service.find(query));
        for answer in [first, second] {
            assert!(matches!(answer, Err(Fail::Domain(FoldersError::GitFailed))));
        }
        assert_eq!(service.lists_made.load(Ordering::Relaxed), 1);
    }

    /// Every folder is a part of a file's name, not a copy of it.
    fn borrowed(listing: &Listing) -> bool {
        listing.folders().all(|folder| {
            listing
                .files
                .iter()
                .any(|file| std::ptr::eq(file.as_ptr(), folder.as_ptr()))
        })
    }

    #[test]
    fn folders_are_parts_of_the_names_nearest_first() {
        let files = ["a-b/x", "a/c/y", "a/c/z", "a/d/w", "e"].map(String::from);
        let listing = Listing::new(files.into(), false);
        let folders: Vec<_> = listing.folders().collect();
        assert_eq!(folders, ["a-b", "a", "a/c", "a/d"]);
        assert!(!listing.truncated);
        assert!(borrowed(&listing));
    }

    #[test]
    fn one_name_with_very_many_levels_keeps_no_more_folders_than_the_cap() {
        let listing = Listing::new(vec![format!("{}f", "d/".repeat(MAX_FOLDERS + 1))], false);
        let folders: Vec<_> = listing.folders().collect();
        assert_eq!(folders.len(), MAX_FOLDERS);
        assert_eq!((folders[0], folders[1]), ("d", "d/d"));
        assert!(listing.truncated);
        assert!(borrowed(&listing));
    }

    #[test]
    fn a_long_chain_shared_by_many_names_is_one_folder_per_level() {
        let chain = "d/".repeat(2_000);
        let files = (0..2_000).map(|i| format!("{chain}f{i:04}")).collect();
        let listing = Listing::new(files, false);
        assert_eq!(listing.folders().count(), 2_000);
        assert!(!listing.truncated);
        assert!(borrowed(&listing));
    }

    #[test]
    fn a_walk_keeps_the_total_of_names() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        for name in ["aaaa", "bbbb", "cccc"] {
            std::fs::write(path.join(name), "").expect("fixture file");
        }
        let root = Root::open(path).expect("fixture");
        let private = Private::resolve(&[]);
        let cut = walk(&root, &private, Duration::MAX, 8).expect("walk");
        assert_eq!(cut.files.len(), 2);
        assert!(cut.truncated);
        let whole = walk(&root, &private, Duration::MAX, 12).expect("walk");
        assert_eq!(whole.files.len(), 3);
        assert!(!whole.truncated);
    }
}
