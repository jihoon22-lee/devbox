//! What the profile's command takes from the opened folder. `--setting-sources user` does not
//! leave that out. The command is the user's own, so it is enough to notice when it may name
//! something of the folder, and asking once too often is fine.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, seen};
use std::fs;
use std::io;
use std::path::PathBuf;

const OPTIONS: [&str; 3] = ["--settings", "--mcp-config", "--plugin-dir"];
/// Starts of a value that are read here as the shell would read them.
const KNOWN: [&str; 5] = ["$PWD/", "${PWD}/", "$HOME/", "${HOME}/", "~/"];
/// With one of these outside single quotes the shell may do something else than what is written.
const SPECIAL: &str = "$`*?[{}()<>;&|\\#~\n\r";

pub(super) struct Named {
    pub(super) any: bool,
    /// Those of them to show the user.
    pub(super) there: Vec<PathBuf>,
}

pub(super) fn named(place: &Place<'_>) -> io::Result<Named> {
    let mut named = Named {
        any: false,
        there: Vec::new(),
    };
    // An option that is itself hidden in a variable is the user's own doing and stays out.
    if !OPTIONS.iter().any(|option| place.command.contains(option)) {
        return Ok(named);
    }
    if !is_plain(place.command) {
        named.any = true;
        for (at, _) in OPTIONS
            .iter()
            .flat_map(|option| place.command.match_indices(option))
        {
            let written = place.command[at..].trim_end();
            named.there.push(place.folder.join(written));
        }
        return Ok(named);
    }
    let folder = fs::canonicalize(place.folder)?;
    // JSON with spaces would fall apart into words that look like paths.
    let mut command = place.command.to_owned();
    for word in shell_words(place.command) {
        let json = word
            .split_once('=')
            .map_or(word.as_str(), |(_, value)| value);
        if is_object(json) {
            command = command.replace(&format!("'{json}'"), "'{}'");
        }
    }
    // Split twice and both counted: plain words still find an option inside a quoted command,
    // a shell's words keep a path with a space whole.
    let plain = command.split_whitespace().map(bare).collect();
    for words in [plain, shell_words(&command)] {
        for value in values(&words) {
            // JSON written out names no file.
            if value.is_empty() || is_object(&value) {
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
            // Single quotes can hide a variable for a command inside them, as after `sh -c`.
            if rest.contains(['$', '`']) {
                named.any = true;
                let written = value.trim_start_matches('/');
                named.there.push(place.folder.join(written));
                continue;
            }
            // A value that is absolute by itself replaces `start`.
            let path = start.join(rest);
            // A way with any step inside the folder is one the folder can steer. A relative
            // value always has one.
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

/// Whether the words of `command` can be taken as they stand. Nothing of the shell is worked
/// out: what is not plain is asked about.
fn is_plain(command: &str) -> bool {
    let mut outside = String::new();
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some('\'') => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            _ => outside.push(c),
        }
    }
    for start in KNOWN {
        outside = outside.replace(start, "");
    }
    // `env -C` and the like run the tool in another folder than the one that is looked at.
    !outside.contains(|c| SPECIAL.contains(c))
        && !outside
            .split_whitespace()
            .any(|word| word.starts_with("-C") || word.starts_with("--chdir"))
}

fn is_object(value: &str) -> bool {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(value).is_ok()
}

fn bare(word: &str) -> String {
    word.trim_matches(['\'', '"']).to_owned()
}

/// The words as a shell reads quotes.
fn shell_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut open = None;
    for c in command.chars() {
        match (open, c) {
            (Some(quote), _) if c == quote => open = None,
            (None, '\'' | '"') => {
                open = Some(c);
                word.get_or_insert_default();
            }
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
