//! What the settings a conversation reads already say about asking.

use super::CONTENT;
use super::trust::{FOLDERS, SETTINGS};
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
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

fn says(text: &str) -> bool {
    object(text)
        .is_some_and(|own| own.contains_key("permissions") || own.contains_key("permission"))
}

/// A file the tool may see otherwise than we do decides nothing, and neither does one that cannot
/// be read: then it is asked.
fn file_says(path: &Path) -> bool {
    if !matches!(seen(path), Ok(Seen::There)) || !fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_SIZE + 1).read_to_string(&mut text))
        .is_ok()
        && text.len() as u64 <= MAX_SIZE
        && says(&text)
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

/// Some settings file that this conversation reads says at its top level what is asked.
pub(super) fn says_what_is_asked(place: &Place<'_>, open: &Open) -> bool {
    if (place.var)(CONTENT).is_some_and(|text| text.to_str().is_some_and(says)) {
        return true;
    }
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
    let mut folders = vec![config];
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    if open.trust != FolderSettings::Without && place.folder.starts_with(&home) {
        folders.push(home.join(".opencode"));
        folders.push(home);
    }
    let shown = open
        .shown
        .iter()
        .filter(|file| open.trust == FolderSettings::Use && is_settings(file));
    var("OPENCODE_CONFIG")
        .into_iter()
        .chain(
            folders
                .iter()
                .flat_map(|f| SETTINGS.map(|name| f.join(name))),
        )
        .chain(shown.cloned())
        // A relative path of a variable counts from where the tool is started.
        .any(|file| file_says(&place.folder.join(file)))
}
