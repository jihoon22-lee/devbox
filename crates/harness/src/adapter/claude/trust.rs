//! Which files of a folder make Claude Code run something. It uses them in `-p` without asking,
//! so a file missed here is a program that runs unasked. Found by the layout of the folders
//! alone: git is not called.

use super::command::named;
use super::config_folder;
use super::git::GitWays;
use crate::adapter::checkout::{Seen, is_file, present, seen, small_file, through_proc};
use crate::adapter::{Place, TrustFiles};
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Of folder entries, in one call.
const MAX_ENTRIES: usize = 10_000;
/// Said with the question: the tool starts these by itself, before anything is sent.
const SCHEDULED: &str = "저장된 예약은 대화를 열면 지시 없이 스스로 시작합니다.";
const NO_GUIDE: &str = "Claude Code는 설정 없이 열면 CLAUDE.md도 읽지 않습니다.";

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
        if git.unsure || git.proc {
            search.found.insert(root.join(".git"));
        }
        let (mut mains, mut others) = (git.mains, BTreeSet::new());
        for common in git.commons {
            if common.file_name() == Some(OsStr::new(".git")) {
                mains.extend(common.parent().map(Path::to_owned));
            } else {
                others.insert(common);
            }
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

    let schedule = opened.join(".claude/scheduled_tasks.json");
    let scheduled = search.found.contains(&schedule).then_some(SCHEDULED);
    let named = named(place)?;
    search.found.extend(named.there);
    let mut without = !named.any;
    for folder in &named.added {
        without &= search.added(folder);
    }
    let guide = (without && !search.found.is_empty()).then_some(NO_GUIDE);
    let ask_each_time = !named.unresolved.is_empty();
    let unclear = ask_each_time
        .then_some("명령에 적은 파일이나 폴더의 설정을 확인할 수 없어 대화를 열 때마다 묻습니다.");
    let note: Vec<&str> = scheduled.into_iter().chain(guide).chain(unclear).collect();
    Ok(TrustFiles {
        files: search.found.into_iter().collect(),
        asks: false,
        without,
        ask_each_time,
        unresolved: named.unresolved,
        note: (!note.is_empty()).then(|| note.join(" ")),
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
        if let Some(meta) = present(fs::metadata(git))? {
            // Anything else would stand for a top here and hide the repository above.
            if !meta.is_file() && !meta.is_dir() {
                return Err(io::Error::other(".git is neither a file nor a folder"));
            }
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

/// Whether a settings file of an added folder gives the tool plugins, which is all it takes from
/// there. An error for one that cannot be read as settings.
fn names_plugins(file: &Path) -> io::Result<bool> {
    if seen(file)? == Seen::Unsure {
        return Err(io::Error::other("a link that leads nowhere from here"));
    }
    let text = small_file(file)?.unwrap_or_default();
    if text.trim_ascii().is_empty() {
        return Ok(false);
    }
    let settings: Value = serde_json::from_slice(&text)?;
    let keys = ["enabledPlugins", "extraKnownMarketplaces"];
    Ok(keys.iter().any(|key| settings.get(key).is_some()))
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

    /// What a folder gives that the command adds. One that cannot be looked at counts as found.
    /// Whether all of it can be left out: nobody has seen that `--setting-sources user` does that
    /// with the plugins its settings name, and what was not looked at may name some.
    fn added(&mut self, named: &Path) -> bool {
        let looked = match seen(named) {
            Ok(Seen::Absent) => return true,
            // Under its real path: `../x` is another folder for each folder the tool starts in.
            Ok(Seen::There) => fs::canonicalize(named).ok(),
            Ok(Seen::Unsure) | Err(_) => None,
        };
        let Some(folder) = looked else {
            self.found.insert(named.join(".claude"));
            return false;
        };
        let claude = folder.join(".claude");
        if self.dot_claude(&folder, false, false).is_err() {
            self.found.insert(claude.clone());
        }
        let real = fs::canonicalize(&claude);
        if self.own_names.contains(&claude) || real.is_ok_and(|real| self.own.contains(&real)) {
            return true;
        }
        let mut without = true;
        for name in ["settings.json", "settings.local.json"] {
            let file = claude.join(name);
            let plugins = names_plugins(&file);
            if matches!(plugins, Ok(false)) {
                continue;
            }
            without = false;
            // The whole folder may be there already as one that cannot be looked at.
            if plugins.is_ok() || !self.found.contains(&claude) {
                self.found.insert(file);
            }
        }
        without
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
