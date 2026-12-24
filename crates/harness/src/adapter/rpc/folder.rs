//! What the two tools look for in a folder before they are started in it. Only the names and the
//! layout are read, never the contents.

use crate::adapter::checkout::{Seen, present, seen};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// More entries than this are asked about as their folder: nobody reads such a list.
const MAX_LISTED: usize = 200;

/// What `folder` holds under these names, as absolute paths. `each`: a file, or whatever lies
/// directly in the folder of that name, or that folder itself above [`MAX_LISTED`] of them.
/// `whole`: a folder that is not empty, once. Links are followed; a name the tool may take for
/// something else ([`Seen::Unsure`]) is listed as it is and not looked into. In path order, each
/// once.
pub fn found(folder: &Path, each: &[&str], whole: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut found = BTreeSet::new();
    for (names, one_by_one) in [(each, true), (whole, false)] {
        for name in names {
            let path = folder.join(name);
            match seen(&path)? {
                Seen::Absent => {}
                Seen::Unsure => {
                    found.insert(path);
                }
                Seen::There => look_into(&path, one_by_one, &mut found)?,
            }
        }
    }
    Ok(found.into_iter().collect())
}

fn look_into(path: &Path, one_by_one: bool, found: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let Some(meta) = present(fs::metadata(path))? else {
        return Ok(());
    };
    // A file under the name of a folder is listed too: the tool only asks whether it is there.
    if !meta.is_dir() {
        found.insert(path.to_owned());
        return Ok(());
    }
    let Some(entries) = present(fs::read_dir(path))? else {
        return Ok(());
    };
    let limit = if one_by_one { MAX_LISTED } else { 0 };
    let entries: Vec<PathBuf> = entries
        .take(limit + 1)
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    if entries.len() > limit {
        found.insert(path.to_owned());
    } else {
        found.extend(entries);
    }
    Ok(())
}
