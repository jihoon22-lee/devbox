//! What the settings a conversation reads already say about asking.

use super::CONTENT;
use super::denials::AGENTS;
use super::trust::{FOLDERS, SETTINGS};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

/// Calls inside execute are asked as execute, never under the nested tool's name.
pub(super) fn delegated(open: &Open, name: &str, title: Option<&str>) -> Option<&'static str> {
    if title != Some(name) {
        return None;
    }
    let server = &open.delegate.as_ref()?.server;
    let tool = name.strip_prefix(server)?.strip_prefix('_')?;
    crate::delegate::own_tool(Some(server), tool, open)
}

/// The values are kept as written: in a permission object the last match wins, so the order of
/// its keys is part of what it says.
pub(super) type Object = BTreeMap<String, Box<RawValue>>;

const MAX_SIZE: u64 = 1 << 20;

/// `None` for what is not an object.
pub(super) fn object(text: &str) -> Option<Object> {
    serde_json::from_str(&plain(text)).ok()
}

/// `text` without the comments and trailing commas a settings file may have.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(next) = chars.next() {
        if in_string {
            out.push(next);
            match next {
                '\\' => out.extend(chars.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match next {
            '/' if chars.peek() == Some(&'/') => {
                while chars.next_if(|next| *next != '\n').is_some() {}
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let (mut star, mut closed) = (false, false);
                for next in chars.by_ref() {
                    if star && next == '/' {
                        closed = true;
                        break;
                    }
                    star = next == '*';
                }
                // One that never ends leaves something no parser takes.
                out.push(if closed { ' ' } else { '*' });
            }
            '}' | ']' => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.remove(end - 1);
                }
                out.push(next);
            }
            _ => {
                in_string = next == '"';
                out.push(next);
            }
        }
    }
    out
}

pub(super) const EFFECTS: [&str; 3] = ["allow", "ask", "deny"];

/// Only what OpenCode keeps is a decision: what it throws away leaves everything unasked.
fn says(config: &Object) -> bool {
    let value =
        |name: &str| -> Option<Value> { serde_json::from_str(config.get(name)?.get()).ok() };
    let effect = |value: &Value| value.as_str().is_some_and(|word| EFFECTS.contains(&word));
    let rule = |rule: &Value| {
        rule["action"].is_string() && rule["resource"].is_string() && effect(&rule["effect"])
    };
    let new = value("permissions").is_some_and(|list| {
        list.as_array()
            .is_some_and(|list| !list.is_empty() && list.iter().all(rule))
    });
    let words =
        |tools: &serde_json::Map<String, Value>| !tools.is_empty() && tools.values().all(effect);
    let old = value("permission").is_some_and(|old| match old.as_object() {
        Some(tools) => {
            !tools.is_empty()
                && tools
                    .values()
                    .all(|tool| effect(tool) || tool.as_object().is_some_and(words))
        }
        None => effect(&old),
    });
    new || old
}

/// The text of a file that is not too large.
fn small(path: &Path) -> io::Result<String> {
    let unknown = || io::Error::new(ErrorKind::InvalidData, "a settings file cannot be read");
    // Anything but a file could hang or never end.
    if !fs::metadata(path)?.is_file() {
        return Err(unknown());
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_SIZE {
        return Err(unknown());
    }
    Ok(text)
}

/// The settings in a file: `None` when there is none, an error when what it says cannot be known.
pub(super) fn read(path: &Path) -> io::Result<Option<Object>> {
    let unknown = || io::Error::new(ErrorKind::InvalidData, "a settings file cannot be read");
    match seen(path)? {
        Seen::Absent => return Ok(None),
        Seen::There => {}
        Seen::Unsure => return Err(unknown()),
    }
    if fs::metadata(path)?.is_dir() {
        return Ok(None);
    }
    let text = small(path)?;
    let text = plain(text.trim_start_matches('\u{feff}'));
    if text.trim().is_empty() {
        return Ok(Some(Object::new()));
    }
    serde_json::from_str(&text).map(Some).map_err(|_| unknown())
}

/// A file the tool may see otherwise than we do decides nothing, and neither does one that cannot
/// be read: then it is asked.
fn file_says(path: &Path) -> bool {
    read(path)
        .ok()
        .flatten()
        .is_some_and(|config| says(&config))
}

/// A file of the folder that OpenCode reads as settings, not a plugin or the like of that name.
fn is_settings(file: &Path) -> bool {
    let is_one_of = |name: Option<&OsStr>, names: &[&str]| {
        name.is_some_and(|name| names.iter().any(|one| name == OsStr::new(one)))
    };
    let parent = file.parent();
    let listed = is_one_of(parent.and_then(Path::file_name), &FOLDERS)
        && is_one_of(
            parent.and_then(Path::parent).and_then(Path::file_name),
            &[".opencode"],
        );
    is_one_of(file.file_name(), &SETTINGS) && !listed
}

/// The folders in the user's home whose settings OpenCode reads as those of a level above the
/// folder, in its order.
pub(super) fn below_home(place: &Place<'_>) -> Vec<PathBuf> {
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    if !place.folder.starts_with(&home) {
        return Vec::new();
    }
    vec![home.clone(), home.join(".opencode")]
}

const AGENT_FOLDERS: [&str; 4] = ["agent", "agents", "mode", "modes"];

/// Something is where OpenCode looks for agent files in a folder of its settings, or cannot be
/// looked at. What it forbids or allows is not read.
pub(super) fn agent_files(folder: &Path) -> bool {
    AGENT_FOLDERS.iter().any(|name| {
        let agents = folder.join(name);
        match seen(&agents) {
            Ok(Seen::Absent) => false,
            Ok(Seen::There) => {
                fs::read_dir(agents).map_or(true, |mut entries| entries.next().is_some())
            }
            Ok(Seen::Unsure) | Err(_) => true,
        }
    })
}

/// The configuration directory and the optional settings file, as seen by the child.
pub(super) fn locations(place: &Place<'_>) -> (PathBuf, Option<PathBuf>) {
    let var = |name| {
        super::command::effective(place, name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let config = var("OPENCODE_CONFIG_DIR").unwrap_or_else(|| {
        var("XDG_CONFIG_HOME")
            .unwrap_or_else(|| {
                let home = var("HOME").unwrap_or_else(|| place.home.to_owned());
                home.join(".config")
            })
            .join("opencode")
    });
    (
        place.folder.join(config),
        var("OPENCODE_CONFIG").map(|path| place.folder.join(path)),
    )
}

/// An agent file of the user's own settings is for one of [`AGENTS`], or cannot be looked at. What
/// it forbids is not read.
pub(super) fn built_in_files(place: &Place<'_>) -> bool {
    let (own, _) = locations(place);
    let mut folders = AGENT_FOLDERS.iter().map(|name| own.join(name));
    folders.any(|folder| for_built_in(&folder, 0).unwrap_or(true))
}

/// The line names an agent like one of [`AGENTS`], or has no plain name: YAML allows it on the next
/// line and in other forms, which are not read.
fn may_name_ours(line: &str) -> bool {
    let quotes = ['"', '\''];
    let line = line.trim_start_matches(|c: char| !c.is_alphanumeric() && !"-_/".contains(c));
    let Some(rest) = line.strip_prefix("name") else {
        return false;
    };
    let rest = rest.trim_start_matches(quotes).trim();
    let Some(value) = rest.strip_prefix(':') else {
        // `? name` has its value on the next line.
        return rest.is_empty();
    };
    let value = value.trim();
    let name = quotes
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value);
    let plain = name.starts_with(char::is_alphanumeric)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_/.".contains(c));
    !plain || name.split(' ').any(|word| AGENTS.contains(&word))
}

/// How deep a folder of agent files is searched.
const DEEPEST: usize = 8;

/// OpenCode names an agent by the path of its file, unless the file says a `name`.
fn for_built_in(folder: &Path, depth: usize) -> io::Result<bool> {
    match seen(folder)? {
        Seen::Absent => return Ok(false),
        Seen::There if depth < DEEPEST => {}
        Seen::There | Seen::Unsure => return Ok(true),
    }
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let found = if fs::metadata(&path)?.is_dir() {
            for_built_in(&path, depth + 1)?
        } else if path.extension() == Some(OsStr::new("md")) {
            let stem = path.file_stem().and_then(OsStr::to_str);
            depth == 0 && stem.is_some_and(|stem| AGENTS.contains(&stem))
                || small(&path)?.lines().any(may_name_ours)
        } else {
            false
        };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The settings files this conversation reads, apart from the variable, in the order OpenCode
/// reads them. `every` adds those below home although the project is left out, so that what they
/// forbid is not lost with them.
pub(super) fn files(place: &Place<'_>, open: &Open, every: bool) -> Vec<PathBuf> {
    let (config, named) = locations(place);
    let mut project = Vec::new();
    if every || open.trust != FolderSettings::Without {
        for folder in below_home(place) {
            project.extend(SETTINGS.map(|name| folder.join(name)));
        }
    }
    project.extend(
        open.shown
            .iter()
            .filter(|file| open.trust == FolderSettings::Use && is_settings(file))
            .cloned(),
    );
    // The plain files from the farthest level in, then those of the `.opencode` folders.
    project.sort_by_key(|file| {
        let own = file.parent().and_then(Path::file_name) == Some(OsStr::new(".opencode"));
        (own, file.components().count(), file.clone())
    });
    SETTINGS
        .iter()
        .map(|name| config.join(name))
        .chain(named)
        .chain(project)
        .collect()
}

/// Some settings file that this conversation reads says at its top level what is asked.
pub(super) fn says_what_is_asked(system: &Path, place: &Place<'_>, open: &Open) -> bool {
    let variable = (place.var)(CONTENT)
        .and_then(|text| object(text.to_str()?))
        .is_some_and(|config| says(&config));
    // A command that leaves the project out drops the same files as `Without` does.
    let left_out = super::command::project_disabled(place);
    let mut read = open.clone();
    if left_out {
        read.trust = FolderSettings::Without;
    }
    variable
        || files(place, &read, false)
            .into_iter()
            .chain(SETTINGS.map(|name| system.join(name)))
            .any(|file| file_says(&file))
}
