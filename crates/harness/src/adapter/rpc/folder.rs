//! What the two tools look for in a folder before they are started in it. Only the names and the
//! layout are read, never the contents.

use crate::adapter::checkout::{Seen, present, seen, through_proc};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Entries used as the identity of a folder are never shortened here. The actor
/// limits the number it shows only after computing the digest of the full list.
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
    for entry in entries {
        let entry = entry?;
        if !one_by_one {
            found.insert(path.to_owned());
            break;
        }
        found.insert(entry.path());
    }
    Ok(())
}

pub fn uncertain(files: &BTreeSet<PathBuf>) -> io::Result<bool> {
    for file in files {
        if seen(file)? == Seen::Unsure {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Resolve all existing components, including the last link. Session files are
/// often announced before their parent folder exists.
pub fn destination(path: &Path) -> io::Result<PathBuf> {
    let bad = || io::Error::from(io::ErrorKind::InvalidInput);
    if !path.is_absolute() || through_proc(path)? || seen(path)? == Seen::Unsure {
        return Err(bad());
    }
    let mut base = path;
    while !base.try_exists()? {
        base = base.parent().ok_or_else(bad)?;
    }
    let rest = path.strip_prefix(base).map_err(|_| bad())?;
    if rest
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(bad());
    }
    let mut real = fs::canonicalize(base)?;
    if !rest.as_os_str().is_empty() {
        real.push(rest);
    }
    Ok(real)
}
