//! Which files of a folder make Claude Code run something. It uses them in `-p` without asking,
//! so a file missed here is a program that runs unasked. Found by the layout of the folders
//! alone: git is not called.

use super::config_folder;
use crate::adapter::checkout::{
    Seen, is_file, main_checkout, pointed, present, seen, through_proc,
};
use crate::adapter::{Place, TrustFiles};
use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Of folder entries, in one call.
const MAX_ENTRIES: usize = 10_000;

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    files_within(place, MAX_ENTRIES)
}

pub(super) fn files_within(place: &Place<'_>, max_entries: usize) -> io::Result<TrustFiles> {
    let opened = place.folder;
    let root = root_of(opened)?;
    let own = [config_folder(place), Some(place.home.join(".claude"))]
        .into_iter()
        .flatten()
        .filter_map(|folder| fs::canonicalize(folder).ok())
        .collect();
    let home = fs::canonicalize(place.home).ok();
    let own_names = [
        config_folder(place),
        Some(place.home.join(".claude")),
        home.as_ref().map(|home| home.join(".claude")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut search = Search {
        own,
        own_names,
        left: max_entries,
        found: BTreeSet::new(),
    };

    for folder in opened.ancestors() {
        if home.is_none() || fs::canonicalize(folder).ok() != home {
            search.file(folder.join(".mcp.json"))?;
        }
    }

    // Up to the top of the repository, or all the way up without one.
    let folders: Vec<&Path> = opened
        .ancestors()
        .take_while(|folder| root.is_none_or(|root| folder.starts_with(root)))
        .collect();
    let local = |folder: &Path| folder == opened || Some(folder) == root;
    for &folder in &folders {
        search.dot_claude(folder, folder == opened, local(folder))?;
    }
    if let Some(root) = root {
        let git = GitWays::of(root)?;
        let file = root.join(".git");
        if (git.unsure || git.proc) && is_file(&file)? {
            search.found.insert(file);
        }
        let (mut mains, mut others) = (git.mains, BTreeSet::new());
        for common in git.commons {
            if common.file_name() == Some(OsStr::new(".git")) {
                mains.extend(common.parent().map(Path::to_owned));
            } else {
                others.insert(common);
            }
        }
        // Also the checkout that only points at its common folder, whatever that one is called.
        // Through `/proc` it would be looked for in the daemon's place.
        if !git.proc {
            mains.extend(main_checkout(root)?);
        }
        for &folder in &folders {
            let Ok(below) = folder.strip_prefix(root) else {
                continue;
            };
            for main in &mains {
                search.dot_claude(&main.join(below), false, local(folder))?;
            }
            for other in &others {
                search.dot_claude(&other.join(below), false, false)?;
            }
        }
    }

    let named = named(place)?;
    search.found.extend(named.there);
    Ok(TrustFiles {
        files: search.found.into_iter().collect(),
        without: !named.any,
    })
}

/// The first folder upwards with anything named .git, even an empty folder: what Claude Code
/// takes for the top of a repository.
fn root_of(folder: &Path) -> io::Result<Option<&Path>> {
    for folder in folder.ancestors() {
        let git = folder.join(".git");
        // What it leads to cannot be looked at, and it is not "no repository" either.
        if through_proc(&git)? {
            return Err(io::Error::other(".git is reached through /proc"));
        }
        if present(fs::metadata(git))?.is_some() {
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

/// Where the `.git` file of a top leads, and whether the tool could be led elsewhere.
#[derive(Default)]
struct GitWays {
    /// The common git folder under every name the tool may go by.
    commons: BTreeSet<PathBuf>,
    /// A way does not end in one real folder, whether it is taken as written or cleaned first.
    unsure: bool,
    /// A way passes through `/proc`.
    proc: bool,
    /// Folders whose `.git` points at the common folder beside it.
    mains: BTreeSet<PathBuf>,
}

impl GitWays {
    fn of(root: &Path) -> io::Result<Self> {
        let mut git = Self::default();
        let Some(gitdir) = pointed(root)? else {
            return Ok(git);
        };
        for gitdir in git.ways(&gitdir)? {
            let file = gitdir.join("commondir");
            if git.passes_proc(&file)? {
                continue;
            }
            let Some(common) = present(fs::read_to_string(file))? else {
                continue;
            };
            for common in git.ways(&gitdir.join(common.trim()))? {
                git.commons.insert(plain(&common));
                git.commons.extend(present(fs::canonicalize(common))?);
            }
        }
        // The `.git` beside a common folder says whether that is the main checkout.
        for common in git.commons.clone() {
            let Some(folder) = common.parent() else {
                continue;
            };
            if git.passes_proc(&folder.join(".git"))? {
                continue;
            }
            let Some(target) = pointed(folder)? else {
                continue;
            };
            let real = present(fs::canonicalize(&common))?;
            for way in git.ways(&target)? {
                if real.is_some() && present(fs::canonicalize(way))? == real {
                    git.mains.insert(folder.to_owned());
                }
            }
        }
        Ok(git)
    }

    fn passes_proc(&mut self, path: &Path) -> io::Result<bool> {
        let passes = through_proc(path)?;
        self.proc |= passes;
        Ok(passes)
    }

    /// `path` as written and cleaned of `.` and `..`, those of the two that can be followed here.
    fn ways(&mut self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let (mut open, mut ends) = (Vec::new(), Vec::new());
        for way in [path.to_owned(), plain(path)] {
            if !self.passes_proc(&way)? {
                ends.push(present(fs::canonicalize(&way))?);
                open.push(way);
            }
        }
        self.unsure |= !matches!(&ends[..], [Some(a), Some(b)] if a == b && a.is_dir());
        Ok(open)
    }
}

/// The path as written, without `.` and `..`.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

struct Search {
    /// The real paths of the user's own `.claude` folders.
    own: Vec<PathBuf>,
    /// Their names, for one that has no real path here.
    own_names: Vec<PathBuf>,
    /// Entries that may still be looked at.
    left: usize,
    found: BTreeSet<PathBuf>,
}

impl Search {
    /// Whether `path` can be looked into. A name the tool may take for something else is listed
    /// as it is instead.
    fn enter(&mut self, path: &Path) -> io::Result<bool> {
        Ok(match seen(path)? {
            Seen::Absent => false,
            Seen::There => true,
            Seen::Unsure => {
                self.found.insert(path.to_owned());
                false
            }
        })
    }

    /// Lists `path` if it is a file or may be one.
    fn file(&mut self, path: PathBuf) -> io::Result<()> {
        if self.enter(&path)? && is_file(&path)? {
            self.found.insert(path);
        }
        Ok(())
    }

    /// What `folder/.claude` gives. `opened`: it is the work folder itself. `local`: its local
    /// settings are read.
    fn dot_claude(&mut self, folder: &Path, opened: bool, local: bool) -> io::Result<()> {
        let claude = folder.join(".claude");
        // The user's own stays left out, unless the tool reads it as the folder's settings.
        if !(opened || local) && self.own_names.contains(&claude) {
            return Ok(());
        }
        if !self.enter(&claude)? {
            return Ok(());
        }
        let Some(real) = present(fs::canonicalize(&claude))? else {
            return Ok(());
        };
        // Also in the user's own folder: the tool reads these a second time as the folder's.
        for (name, read) in [
            ("settings.json", opened),
            ("settings.local.json", local),
            ("scheduled_tasks.json", opened),
        ] {
            if read {
                self.file(claude.join(name))?;
            }
        }
        if self.own.contains(&real) {
            return Ok(());
        }
        let skills = claude.join("skills");
        if self.enter(&skills)? {
            for skill in self.entries(&skills)? {
                if !self.enter(&skill)? {
                    continue;
                }
                self.file(skill.join("SKILL.md"))?;
                if opened {
                    self.file(skill.join(".claude-plugin/plugin.json"))?;
                }
            }
        }
        self.markdown(&claude.join("commands"))?;
        self.markdown(&claude.join("agents"))
    }

    /// Every `*.md` at any depth, following links. A real folder is entered once, so that a link
    /// that turns in a circle ends.
    fn markdown(&mut self, top: &Path) -> io::Result<()> {
        if !self.enter(top)? {
            return Ok(());
        }
        let Some(real) = present(fs::canonicalize(top))? else {
            return Ok(());
        };
        let mut entered = BTreeSet::from([real]);
        let mut folders = VecDeque::from([top.to_owned()]);
        while let Some(folder) = folders.pop_front() {
            for path in self.entries(&folder)? {
                if !self.enter(&path)? {
                    continue;
                }
                let Some(meta) = present(fs::metadata(&path))? else {
                    continue;
                };
                if meta.is_dir() {
                    if entered.insert(fs::canonicalize(&path)?) {
                        folders.push_back(path);
                    }
                } else if meta.is_file()
                    && path
                        .file_name()
                        .is_some_and(|name| name.as_encoded_bytes().ends_with(b".md"))
                {
                    self.found.insert(path);
                }
            }
        }
        Ok(())
    }

    /// In name order, so that the same tree always gives the same names. Empty for a folder that
    /// is not there.
    fn entries(&mut self, folder: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        let Some(entries) = present(fs::read_dir(folder))? else {
            return Ok(paths);
        };
        for entry in entries {
            self.left = self
                .left
                .checked_sub(1)
                .ok_or_else(|| io::Error::other("too many files to look through"))?;
            paths.push(entry?.path());
        }
        paths.sort();
        Ok(paths)
    }
}

/// What the profile's command takes from the opened folder. `--setting-sources user` does not
/// leave that out.
struct Named {
    any: bool,
    /// Those of them that are there.
    there: Vec<PathBuf>,
}

fn named(place: &Place<'_>) -> io::Result<Named> {
    let folder = fs::canonicalize(place.folder)?;
    let mut named = Named {
        any: false,
        there: Vec::new(),
    };
    // Split twice and both counted: plain words still find an option inside a quoted command,
    // a shell's words keep a path with a space whole.
    let plain = place.command.split_whitespace().map(bare).collect();
    for words in [plain, shell_words(place.command)] {
        for value in values(&words) {
            // JSON written out names no file.
            if value.is_empty() || value.starts_with('{') {
                continue;
            }
            let below = |starts: [&str; 2]| {
                starts
                    .into_iter()
                    .find_map(|start| value.strip_prefix(start))
                    .map(|below| below.trim_start_matches('/'))
            };
            let (start, rest) = if let Some(rest) = below(["$PWD/", "${PWD}/"]) {
                (place.folder, rest)
            } else if let Some(rest) = below(["$HOME/", "${HOME}/"]) {
                (place.home, rest)
            } else if let Some(rest) = value.strip_prefix("~/") {
                (place.home, rest.trim_start_matches('/'))
            } else {
                (place.folder, value.as_str())
            };
            // What a variable or a command stands for cannot be known, so the user is asked.
            if rest.contains(['$', '`']) {
                named.any = true;
                let written = value.trim_start_matches('/');
                named.there.push(place.folder.join(written));
                continue;
            }
            // A value that is absolute by itself replaces `start`.
            let path = start.join(rest);
            // A way with any step inside the folder is one the folder can steer. A relative value
            // always has one.
            let inside = path.ancestors().any(|step| {
                fs::canonicalize(step)
                    .unwrap_or_else(|_| step.to_owned())
                    .starts_with(&folder)
            });
            if !inside {
                continue;
            }
            named.any = true;
            if seen(&path)? != Seen::Absent {
                named.there.push(path);
            }
        }
    }
    Ok(named)
}

fn bare(word: &str) -> String {
    word.trim_matches(['\'', '"']).to_owned()
}

/// The words as a shell reads quotes and backslashes.
fn shell_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut open = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (open, c) {
            (Some(quote), _) if c == quote => open = None,
            (None, '\'' | '"') => {
                open = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().extend(chars.next()),
            (None, _) if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// The values of the options that name files the tool reads with any `--setting-sources`.
fn values(words: &[String]) -> Vec<String> {
    let mut values = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) => (option, Some(bare(value))),
            None => (word.as_str(), None),
        };
        let many = match option {
            "--mcp-config" => true,
            "--settings" | "--plugin-dir" => false,
            _ => continue,
        };
        let following = words[at + 1..]
            .iter()
            .take_while(|next| !many || !next.starts_with('-'))
            .take(match (many, &attached) {
                (true, _) => usize::MAX,
                (false, None) => 1,
                (false, Some(_)) => 0,
            });
        values.extend(following.cloned());
        values.extend(attached);
    }
    values
}
