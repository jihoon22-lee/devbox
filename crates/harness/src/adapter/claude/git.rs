//! Where the `.git` of the top of a repository leads. Git, the tool and this search may read the
//! same files differently, so every reading is followed, and one that is not the plain one says so.

use crate::adapter::checkout::{Seen, is_file, present, seen, small_file, through_proc};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

const GITDIR: &[u8] = b"gitdir:";
/// Readings of one text that are followed. Git writes one.
const MAX_MENTIONS: usize = 8;

#[derive(Default)]
pub(super) struct GitWays {
    /// The common git folder under every name the tool may go by.
    pub(super) commons: BTreeSet<PathBuf>,
    /// Something is not as git writes it: the user is asked.
    pub(super) unsure: bool,
    /// A way passes through `/proc`.
    pub(super) proc: bool,
    /// Folders whose `.git` is, or points at, the common folder beside it.
    pub(super) mains: BTreeSet<PathBuf>,
}

impl GitWays {
    pub(super) fn of(root: &Path) -> io::Result<Self> {
        let mut git = Self::default();
        let dot = root.join(".git");
        let gitdirs = match present(fs::metadata(&dot))? {
            Some(meta) if meta.is_dir() => {
                // An ordinary main checkout has none.
                if seen(&dot.join("commondir"))? == Seen::Absent {
                    return Ok(git);
                }
                git.unsure = true;
                BTreeSet::from([dot])
            }
            _ => git.pointers(root)?,
        };
        let mut followed = BTreeSet::new();
        for gitdir in gitdirs {
            followed.extend(git.ways(&gitdir)?);
        }
        for gitdir in followed {
            let file = gitdir.join("commondir");
            if git.passes_proc(&file)? {
                continue;
            }
            // A link to nothing may lead somewhere for another program.
            git.unsure |= seen(&file)? == Seen::Unsure;
            let Some(text) = small_file(&file)? else {
                continue;
            };
            for common in git.readings(&text, None)? {
                for way in git.ways(&gitdir.join(common))? {
                    git.commons.insert(cleaned(&way));
                    git.commons.extend(present(fs::canonicalize(way))?);
                }
            }
        }
        // The `.git` beside a common folder says whether that is the main checkout.
        for common in git.commons.clone() {
            let Some(folder) = common.parent() else {
                continue;
            };
            let dot = folder.join(".git");
            if git.passes_proc(&dot)? {
                continue;
            }
            let Some(real) = present(fs::canonicalize(&common))? else {
                continue;
            };
            let mut leads = BTreeSet::from([dot]);
            for target in git.pointers(folder)? {
                leads.extend(git.ways(&target)?);
            }
            for way in leads {
                if present(fs::canonicalize(way))?.as_ref() == Some(&real) {
                    git.mains.insert(folder.to_owned());
                }
            }
        }
        Ok(git)
    }

    /// The folders the `.git` file of `folder` may name. None for a `.git` that is not a file.
    fn pointers(&mut self, folder: &Path) -> io::Result<BTreeSet<PathBuf>> {
        let file = folder.join(".git");
        if !is_file(&file)? {
            return Ok(BTreeSet::new());
        }
        let Some(text) = small_file(&file)? else {
            return Ok(BTreeSet::new());
        };
        let targets = self.readings(&text, Some(GITDIR))?;
        let mut bases = vec![folder.to_owned()];
        // A relative path in a linked file may be taken from either end of the link.
        if fs::symlink_metadata(&file)?.is_symlink()
            && targets.iter().any(|target| target.is_relative())
        {
            let real = fs::canonicalize(&file)?;
            if let Some(end) = real.parent()
                && end != fs::canonicalize(folder)?
            {
                self.unsure = true;
                bases.push(end.to_owned());
            }
        }
        Ok(bases
            .iter()
            .flat_map(|base| targets.iter().map(|target| base.join(target)))
            .collect())
    }

    /// The paths a `.git` (`key` is `gitdir:`) or a `commondir` may be read to say. It is plain
    /// only when written as git writes it: the path, after `gitdir: ` in `.git`, and at most one
    /// line end.
    fn readings(&mut self, text: &[u8], key: Option<&[u8]>) -> io::Result<BTreeSet<PathBuf>> {
        let path = |bytes: &[u8]| PathBuf::from(OsStr::from_bytes(bytes));
        let line = text
            .strip_suffix(b"\n")
            .map_or(text, |line| line.strip_suffix(b"\r").unwrap_or(line));
        let written = match key {
            Some(key) => line
                .strip_prefix(key)
                .and_then(|line| line.strip_prefix(b" ")),
            None => Some(line),
        };
        if let Some(written) = written
            && std::str::from_utf8(written).is_ok_and(|written| {
                !written.is_empty()
                    // Some programs end a line at the two separators too.
                    && !written.contains(|c: char| {
                        c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
                    })
                    && written == trimmed_text(written)
            })
        {
            return Ok(BTreeSet::from([path(written)]));
        }
        let after: Vec<&[u8]> = match key {
            Some(key) => text
                .windows(key.len())
                .enumerate()
                .filter(|(_, window)| *window == key)
                .map(|(at, _)| &text[at + key.len()..])
                .take(MAX_MENTIONS + 1)
                .collect(),
            None => vec![text],
        };
        if after.len() > MAX_MENTIONS {
            return Err(io::Error::other("a .git file names too many folders"));
        }
        // A `.git` that names nothing is not asked about, unless it is not text at all.
        self.unsure |= !after.is_empty() || std::str::from_utf8(text).is_err();
        let mut readings = BTreeSet::new();
        for after in after {
            let first = after.split(|&byte| byte == b'\n').next().unwrap_or(after);
            let first = first.strip_suffix(b"\r").unwrap_or(first);
            let first = first.strip_prefix(b" ").unwrap_or(first);
            for reading in [first, trimmed(first), trimmed(after)] {
                if !reading.is_empty() {
                    readings.insert(path(reading));
                }
            }
        }
        Ok(readings)
    }

    fn passes_proc(&mut self, path: &Path) -> io::Result<bool> {
        let passes = through_proc(path)?;
        self.proc |= passes;
        Ok(passes)
    }

    /// `path` as written and cleaned of `.` and `..`, those of the two that can be followed here.
    fn ways(&mut self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let (mut open, mut ends) = (Vec::new(), Vec::new());
        for way in [path.to_owned(), cleaned(path)] {
            if !self.passes_proc(&way)? {
                ends.push(present(fs::canonicalize(&way))?);
                open.push(way);
            }
        }
        self.unsure |= !matches!(&ends[..], [Some(a), Some(b)] if a == b && a.is_dir());
        Ok(open)
    }
}

/// Without the outer whitespace some program may take off, the byte order mark among it.
fn trimmed_text(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn trimmed(bytes: &[u8]) -> &[u8] {
    match std::str::from_utf8(bytes) {
        Ok(text) => trimmed_text(text).as_bytes(),
        Err(_) => bytes.trim_ascii(),
    }
}

/// The path as written, without `.` and `..`.
fn cleaned(path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                cleaned.pop();
            }
            part => cleaned.push(part),
        }
    }
    cleaned
}
