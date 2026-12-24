//! A read-only view of the folder a task or a shell works in. The caller names the task or
//! the shell and the daemon finds the folder; a view holds that folder's descriptor, and
//! everything below it is opened without following a link. Paths and contents are never logged.
mod changes;
mod find;
mod model;
mod read;
mod root;
mod service;
mod tree;

use devbox_protocol::{Exporter, method};
pub use model::*;
pub use service::FoldersService;

method!(pub FoldersOpen = "folders.open", query, FolderTarget => FolderView, FoldersError);
method!(pub FoldersTree = "folders.tree", query, FolderTreeQuery => FolderTree, FoldersError);
method!(pub FoldersRead = "folders.read", query, FolderFileQuery => FolderFile, FoldersError);
method!(pub FoldersFind = "folders.find", query, FolderFind => FolderHits, FoldersError);
method!(pub FoldersChanges = "folders.changes", query, FolderViewRef => FolderChanges, FoldersError);
method!(pub FoldersPatch = "folders.patch", query, FolderFileQuery => FolderPatch, FoldersError);

pub fn export<X: Exporter>(x: &mut X) {
    x.method::<FoldersOpen>();
    x.method::<FoldersTree>();
    x.method::<FoldersRead>();
    x.method::<FoldersFind>();
    x.method::<FoldersChanges>();
    x.method::<FoldersPatch>();
}

pub type Result<T> = std::result::Result<T, devbox_protocol::Fail<FoldersError>>;
