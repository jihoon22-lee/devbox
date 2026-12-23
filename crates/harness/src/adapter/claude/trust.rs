//! Which files of a folder make Claude Code run something. It uses them in `-p` without asking,
//! so a file missed here is a program that runs unasked. Found by the layout of the folders
//! alone: git is not called.

use super::config_folder;
use crate::adapter::checkout::{is_file, main_checkout, pointed, present};
use crate::adapter::{Place, TrustFiles};
use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
    let mut search = Search {
        own,
        left: max_entries,
        found: BTreeSet::new(),
    };

    let home = fs::canonicalize(place.home).ok();
    for folder in opened.ancestors() {
        let mcp = folder.join(".mcp.json");
        if is_file(&mcp)? && (home.is_none() || fs::canonicalize(folder).ok() != home) {
            search.found.insert(mcp);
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
        let main = main_checkout(root)?;
        let common = other_git_folder(root)?;
        for &folder in &folders {
            let Ok(below) = folder.strip_prefix(root) else {
                continue;
            };
            if let Some(main) = &main {
                search.dot_claude(&main.join(below), false, local(folder))?;
            }
            if let Some(common) = &common {
                search.dot_claude(&common.join(below), false, false)?;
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
        if present(fs::metadata(folder.join(".git")))?.is_some() {
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

/// The common git folder of a linked worktree (its real path) when its name is not .git.
fn other_git_folder(root: &Path) -> io::Result<Option<PathBuf>> {
    let Some(gitdir) = pointed(root)? else {
        return Ok(None);
    };
    let Some(common) = present(fs::read_to_string(gitdir.join("commondir")))? else {
        return Ok(None);
    };
    let common = present(fs::canonicalize(gitdir.join(common.trim())))?;
    Ok(common.filter(|common| common.file_name() != Some(OsStr::new(".git"))))
}

struct Search {
    /// The real paths of the user's own `.claude` folders.
    own: Vec<PathBuf>,
    /// Entries that may still be looked at.
    left: usize,
    found: BTreeSet<PathBuf>,
}

impl Search {
    /// What `folder/.claude` gives. `opened`: it is the work folder itself. `local`: its local
    /// settings are read.
    fn dot_claude(&mut self, folder: &Path, opened: bool, local: bool) -> io::Result<()> {
        let claude = folder.join(".claude");
        let Some(real) = present(fs::canonicalize(&claude))? else {
            return Ok(());
        };
        // Also in the user's own folder: the tool reads these a second time as the folder's.
        for (name, read) in [
            ("settings.json", opened),
            ("settings.local.json", local),
            ("scheduled_tasks.json", opened),
        ] {
            let file = claude.join(name);
            if read && is_file(&file)? {
                self.found.insert(file);
            }
        }
        if self.own.contains(&real) {
            return Ok(());
        }
        for skill in self.entries(&claude.join("skills"))? {
            let text = skill.join("SKILL.md");
            if is_file(&text)? {
                self.found.insert(text);
            }
            let plugin = skill.join(".claude-plugin/plugin.json");
            if opened && is_file(&plugin)? {
                self.found.insert(plugin);
            }
        }
        self.markdown(&claude.join("commands"))?;
        self.markdown(&claude.join("agents"))
    }

    /// Every `*.md` at any depth, following links. A real folder is entered once, so that a link
    /// that turns in a circle ends.
    fn markdown(&mut self, top: &Path) -> io::Result<()> {
        let Some(real) = present(fs::canonicalize(top))? else {
            return Ok(());
        };
        let mut entered = BTreeSet::from([real]);
        let mut folders = VecDeque::from([top.to_owned()]);
        while let Some(folder) = folders.pop_front() {
            for path in self.entries(&folder)? {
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
            let below_home = ["~/", "$HOME/", "${HOME}/"]
                .into_iter()
                .find_map(|start| value.strip_prefix(start));
            let path = match below_home {
                Some(below) => place.home.join(below.trim_start_matches('/')),
                None => PathBuf::from(value),
            };
            let path = if path.is_absolute() {
                let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !real.starts_with(&folder) {
                    continue;
                }
                path
            } else {
                place.folder.join(path)
            };
            named.any = true;
            if present(fs::metadata(&path))?.is_some() {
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
