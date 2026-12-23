use crate::find;
use crate::root::{Private, Root};
use crate::*;
use devbox_protocol::{Fail, Internal};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Each view holds one descriptor.
const MAX_VIEWS: usize = 64;

struct View {
    id: String,
    root: Root,
    /// The file list being made, so that one is made at a time.
    making: find::Making,
}

pub struct FoldersService {
    private: Vec<PathBuf>,
    /// The least recently used first.
    views: Mutex<VecDeque<Arc<View>>>,
    pub(crate) listed: find::Cache,
    #[cfg(test)]
    pub(crate) lists_made: std::sync::atomic::AtomicUsize,
    /// Told when a walk begins, which then waits for `walk_hold`.
    #[cfg(test)]
    pub(crate) walk_entered: Arc<tokio::sync::Notify>,
    #[cfg(test)]
    pub(crate) walk_hold: Arc<tokio::sync::Mutex<()>>,
}

impl FoldersService {
    pub fn new(private: Vec<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            private,
            views: Mutex::default(),
            listed: find::Cache::default(),
            #[cfg(test)]
            lists_made: Default::default(),
            #[cfg(test)]
            walk_entered: Default::default(),
            #[cfg(test)]
            walk_hold: Default::default(),
        })
    }

    /// `folder` is one the daemon found, with no symbolic link in it. A live view of the same
    /// folder is answered again.
    pub async fn open(&self, folder: PathBuf) -> Result<FolderView> {
        let private = self.private.clone();
        let (root, git) = blocking(move || {
            let root = Root::open(folder)?;
            if Private::resolve(&private).holds(&root.path) {
                let path = root.path.to_string_lossy().into_owned();
                return Err(FoldersError::Private { path }.into());
            }
            let git = root.in_git();
            Ok((root, git))
        })
        .await?;
        let path = root.path.to_string_lossy().into_owned();
        let mut views = self.views();
        let view = match views.iter().position(|v| v.root.same(&root)) {
            Some(at) => views.remove(at),
            None => None,
        }
        .unwrap_or_else(|| {
            Arc::new(View {
                id: uuid::Uuid::new_v4().simple().to_string(),
                root,
                making: Default::default(),
            })
        });
        let id = view.id.clone();
        views.push_back(view);
        if views.len() > MAX_VIEWS {
            views.pop_front();
        }
        Ok(FolderView { id, path, git })
    }

    pub async fn tree(&self, query: FolderTreeQuery) -> Result<FolderTree> {
        let id = query.view.clone();
        self.within(&id, move |root, private| tree::list(root, private, query))
            .await
    }

    pub async fn read(&self, query: FolderFileQuery) -> Result<FolderFile> {
        let id = query.view.clone();
        self.within(&id, move |root, private| {
            read::file(root, private, &query.path)
        })
        .await
    }

    /// Runs `work` in the view's folder, after seeing that its path still leads there.
    pub(crate) async fn within<T: Send + 'static>(
        &self,
        id: &str,
        work: impl FnOnce(&Root, &Private) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let view = {
            let mut views = self.views();
            let at = views.iter().position(|v| v.id == id);
            let view = at.and_then(|at| views.remove(at));
            let view = view.ok_or(FoldersError::NotFound)?;
            views.push_back(view.clone());
            view
        };
        let private = self.private.clone();
        let result = blocking(move || {
            view.root.still_there()?;
            work(&view.root, &Private::resolve(&private))
        })
        .await;
        if let Err(Fail::Domain(FoldersError::Gone { .. })) = &result {
            self.views().retain(|v| v.id != id);
        }
        result
    }

    pub(crate) fn making(&self, id: &str) -> Result<find::Making> {
        let views = self.views();
        let view = views.iter().find(|v| v.id == id);
        Ok(view.ok_or(FoldersError::NotFound)?.making.clone())
    }

    fn views(&self) -> MutexGuard<'_, VecDeque<Arc<View>>> {
        // Every change leaves the list whole, so a poisoned lock is still good.
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .internal("join a folder view")?
}
