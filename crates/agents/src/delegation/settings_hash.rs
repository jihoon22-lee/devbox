//! The contents, under exactly the names used in the folder trust question.

use super::store::SeenFile;
use devbox_git::checked_out::Checkout;
pub(crate) use devbox_harness::settings_hash::of_folder;
use devbox_harness::settings_hash::{Directory, FILE, FILES, Kind, TOTAL, digest};
#[cfg(test)]
pub(crate) use devbox_harness::settings_hash::{of_worktree, still};
use std::path::{Path, PathBuf};

pub(crate) async fn at_branch(
    project: &Path,
    base: &str,
    files: &[(String, PathBuf)],
) -> Option<Vec<SeenFile>> {
    let owned = files.to_owned();
    let mut seen = tokio::task::spawn_blocking(move || of_folder(&owned))
        .await
        .ok()??;
    let checkout = Checkout::open(project, base).await.ok()?;
    // An absolute name is outside the project. It can only have a folder copy.
    for (name, _) in files
        .iter()
        .filter(|(name, _)| !Path::new(name).is_absolute())
    {
        let contents = checkout.read(name, FILES, TOTAL, FILE).await.ok()?;
        let hash = match contents.as_slice() {
            [] => continue,
            [file] if file.path == *name => digest(&file.bytes),
            _ => {
                let mut directory = Directory::default();
                for file in contents {
                    let relative = Path::new(&file.path).strip_prefix(name).ok()?;
                    directory.add(relative, Kind::File, &file.bytes)?;
                }
                directory.finish()
            }
        };
        seen.push(SeenFile {
            name: name.clone(),
            branch: true,
            hash,
        });
    }
    seen.sort_by(|a, b| a.name.cmp(&b.name));
    Some(seen)
}
