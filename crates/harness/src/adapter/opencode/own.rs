//! What the settings a conversation reads already say about asking.

use super::trust::{FOLDERS, SETTINGS};
use super::{CONTENT, DISABLE_PROJECT, PROJECT_DISABLE};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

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

/// The settings in a file: `None` when there is none, an error when what it says cannot be known.
pub(super) fn read(path: &Path) -> io::Result<Option<Object>> {
    let unknown = || io::Error::new(ErrorKind::InvalidData, "a settings file cannot be read");
    match seen(path)? {
        Seen::Absent => return Ok(None),
        Seen::There => {}
        Seen::Unsure => return Err(unknown()),
    }
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Ok(None);
    }
    // Anything but a file could hang or never end.
    if !meta.is_file() {
        return Err(unknown());
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_SIZE {
        return Err(unknown());
    }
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

/// Something is where OpenCode looks for agent files in a folder of its settings, or cannot be
/// looked at. What it forbids or allows is not read.
pub(super) fn agent_files(folder: &Path) -> bool {
    ["agent", "agents", "mode", "modes"].iter().any(|name| {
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

/// The settings files this conversation reads, apart from the variable, in the order OpenCode
/// reads them. `every` adds those below home although the project is left out, so that what they
/// forbid is not lost with them.
pub(super) fn files(place: &Place<'_>, open: &Open, every: bool) -> Vec<PathBuf> {
    let var = |name: &str| {
        (place.var)(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let config = var("OPENCODE_CONFIG_DIR").unwrap_or_else(|| {
        var("XDG_CONFIG_HOME")
            .unwrap_or_else(|| place.home.join(".config"))
            .join("opencode")
    });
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
        .chain(var("OPENCODE_CONFIG"))
        .chain(project)
        // A relative path of a variable counts from where the tool is started.
        .map(|file| place.folder.join(file))
        .collect()
}

/// Some settings file that this conversation reads says at its top level what is asked.
pub(super) fn says_what_is_asked(system: &Path, place: &Place<'_>, open: &Open) -> bool {
    let variable = (place.var)(CONTENT)
        .and_then(|text| object(text.to_str()?))
        .is_some_and(|config| says(&config));
    // A command that leaves the project out drops the same files as `Without` does.
    let left_out = [DISABLE_PROJECT, PROJECT_DISABLE]
        .iter()
        .any(|name| place.command.contains(name));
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
