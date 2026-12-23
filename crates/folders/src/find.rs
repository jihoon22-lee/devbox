//! Files and folders of a view by name. The list of files is Git's, or a walk without Git; only
//! the entries that are answered are looked at on disk.
use crate::changes::refusal;
use crate::root::{Private, Root, check, is_git};
use crate::*;
use devbox_documents::EntryKind;
use devbox_git::untrusted::{UntrustedError, UntrustedFolder};
use devbox_protocol::Fail;
use rustix::fs::{AtFlags, Dir, FileType, OFlags, fstat, statat};
use std::cmp::Reverse;
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_FILES: usize = 20_000;
const MAX_FOLDERS: usize = 20_000;
const MAX_HITS: u32 = 200;
/// A walk answers what it has by then: the search runs while the user types.
const WALK_TIME: Duration = Duration::from_secs(2);
const KEPT: Duration = Duration::from_secs(30);

pub(crate) struct Listing {
    files: Vec<String>,
    /// The folders above the files, those nearest to the top first.
    folders: Vec<String>,
    truncated: bool,
}

impl Listing {
    /// Level by level, because an index can name millions of folders, one below the other.
    fn new(files: Vec<String>, mut truncated: bool) -> Self {
        let mut folders = Vec::new();
        let mut deeper: Vec<_> = files.iter().map(|f| (f, f.match_indices('/'))).collect();
        'levels: while !deeper.is_empty() {
            let mut level = BTreeSet::new();
            deeper.retain_mut(|(file, ends)| {
                ends.next()
                    .map(|(at, _)| level.insert(&file[..at]))
                    .is_some()
            });
            for folder in level {
                if folders.len() == MAX_FOLDERS {
                    truncated = true;
                    break 'levels;
                }
                folders.push(folder.to_owned());
            }
        }
        Self {
            files,
            folders,
            truncated,
        }
    }
}

/// The list of the view searched last, for typing on in the same view.
pub(crate) type Cache = Arc<Mutex<Option<Cached>>>;

pub(crate) struct Cached {
    view: String,
    at: Instant,
    listing: Arc<Listing>,
}

impl FoldersService {
    pub async fn find(&self, query: FolderFind) -> Result<FolderHits> {
        if !(1..=MAX_HITS).contains(&query.limit) {
            return Err(FoldersError::InvalidInput.into());
        }
        // Also when the list is kept: the view must still be there and readable.
        let folder = self.within(&query.view, |root, _| root.readable()).await?;
        let listing = {
            // A call that arrives while the list is being made waits for it.
            let gate = self.listing_gate(&query.view)?;
            let _making = gate.lock().await;
            match self.kept(&query.view) {
                Some(listing) => listing,
                None => {
                    let listing = Arc::new(self.listing(&query.view, folder).await?);
                    self.keep(query.view.clone(), listing.clone());
                    listing
                }
            }
        };
        self.within(&query.view, move |root, private| {
            hits(root, private, &listing, &query.query, query.limit as usize)
        })
        .await
    }

    async fn listing(&self, view: &str, folder: std::fs::File) -> Result<Listing> {
        #[cfg(test)]
        self.lists_made
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match UntrustedFolder::open(folder).await {
            Ok(Some(repository)) => {
                let found = repository.files(MAX_FILES).await.map_err(refusal)?;
                Ok(Listing::new(found.paths, found.truncated))
            }
            Ok(None) | Err(UntrustedError::OldGit) => {
                self.within(view, |root, private| walk(root, private, WALK_TIME))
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
/// with what it has.
fn walk(root: &Root, private: &Private, time: Duration) -> Result<Listing> {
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
                FileType::RegularFile if files.len() < MAX_FILES => files.push(path),
                FileType::RegularFile => return Ok(Listing::new(files, true)),
                _ => {}
            }
        }
    }
    Ok(Listing::new(files, truncated))
}

/// The best `limit` entries of the list and its folders that are there and may be shown.
fn hits(
    root: &Root,
    private: &Private,
    listing: &Listing,
    query: &str,
    limit: usize,
) -> Result<FolderHits> {
    let files = listing.files.iter().map(|f| (f.as_str(), EntryKind::File));
    let folders = listing.folders.iter();
    let folders = folders.map(|f| (f.as_str(), EntryKind::Directory));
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
    let mut items = Vec::new();
    for (_, _, path, kind) in ranked {
        if items.len() == limit {
            break;
        }
        if is_there(root, private, path, kind)? {
            items.push(FolderHit {
                path: path.to_owned(),
                kind,
            });
        }
    }
    Ok(FolderHits {
        items,
        truncated: listing.truncated,
    })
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
        let ended = walk(&root, &private, Duration::ZERO).expect("walk");
        assert!(ended.files.is_empty() && ended.truncated);
        let whole = walk(&root, &private, Duration::MAX).expect("walk");
        assert_eq!(whole.files, ["file"]);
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
}
