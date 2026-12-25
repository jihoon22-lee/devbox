//! What the profile's command takes from the opened folder, and the folders it adds.
//! `--setting-sources user` does not leave the files out. A shell is not imitated: a command is
//! read only when it is plainly the words it looks like, and any other that names one of the
//! options is asked about as written.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, seen};
use crate::model::text::sha256_hex;
use std::fs;
use std::io;
use std::path::PathBuf;

/// A file in `-p`, or the agents themselves as JSON.
const AGENTS: &str = "--agents";
/// The tool reads the skills, commands and agents of these folders as those of a project.
const ADD_DIR: &str = "--add-dir";
const OPTIONS: [&str; 5] = [
    "--settings",
    "--mcp-config",
    "--plugin-dir",
    AGENTS,
    ADD_DIR,
];

/// Characters of a value that are shown.
const MAX_SHOWN: usize = 80;

#[derive(Default)]
pub(super) struct Named {
    /// The command names something that `--setting-sources user` may not leave out.
    pub(super) any: bool,
    pub(super) unresolved: bool,
    /// What to show the user as it is.
    pub(super) there: Vec<PathBuf>,
    /// The folders it adds, wherever they are.
    pub(super) added: Vec<PathBuf>,
}

pub(super) fn named(place: &Place<'_>) -> io::Result<Named> {
    let mut named = Named::default();
    let parsed = crate::profile::invocation(place.command, Some(place.home));
    let literal = parsed.as_ref().filter(|line| {
        !line.unresolved
            && line.words[0].rsplit('/').next() == Some("claude")
            && !OPTIONS.iter().any(|option| line.prefix.contains(option))
    });
    let Some(line) = literal else {
        for option in OPTIONS {
            for (at, _) in place.command.match_indices(option) {
                let written = place.command[at..].trim_end();
                if option == AGENTS && is_json(&written[option.len()..]) {
                    continue;
                }
                named.any = true;
                named.unresolved = true;
                named.there.push(place.folder.join(cut(option, written)));
            }
        }
        if !named.any && parsed.as_ref().is_some_and(|line| line.unresolved) {
            named.any = true;
            named.unresolved = true;
            named.there.push(place.folder.join(format!(
                "설정 경로 ({})",
                &sha256_hex(place.command.as_bytes())[..16]
            )));
        }
        return Ok(named);
    };
    let words: Vec<_> = line.words.iter().map(String::as_str).collect();
    let folder = fs::canonicalize(place.folder)?;
    for (option, value) in values(&words) {
        if value.is_empty() || option == AGENTS && value.starts_with('{') {
            continue;
        }
        // Inline JSON can carry a key. Keep the same bounded preview without losing other
        // literal paths in this command.
        if matches!(option, "--settings" | "--mcp-config") && value.starts_with('{') {
            let written = format!("{option} '{value}'");
            named.any = true;
            named.there.push(place.folder.join(cut(option, &written)));
            continue;
        }
        // An absolute path replaces the folder.
        let path = place.folder.join(value);
        if option == ADD_DIR {
            named.added.push(path);
            continue;
        }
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
    Ok(named)
}

/// The option and the start of what is written after it, which may hold a key and is shown and
/// stored. The hash is of all of it: another text is another question.
fn cut(option: &str, written: &str) -> String {
    let after = &written[option.len()..];
    let value = after.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    let Some((end, _)) = value.char_indices().nth(MAX_SHOWN) else {
        return written.to_owned();
    };
    let start = &written[..written.len() - value.len() + end];
    let hash = sha256_hex(written.as_bytes());
    format!("{start}… ({})", &hash[..16])
}

/// Whether the agents themselves follow, in quotes: without them the shell would take the text
/// apart, and `{a,b}` would name files.
fn is_json(after: &str) -> bool {
    let value = after.trim_start_matches([' ', '\t', '=']);
    let text = value.trim_start_matches(['\'', '"', '\\']);
    text.len() < value.len() && text.starts_with('{')
}

/// Each value of the [`OPTIONS`], with its option.
fn values<'a>(words: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut values = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value)),
            None => (*word, None),
        };
        let many = match option {
            "--mcp-config" | ADD_DIR => true,
            "--settings" | "--plugin-dir" | AGENTS => false,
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
        values.extend(
            following
                .copied()
                .chain(attached)
                .map(|value| (option, value)),
        );
    }
    values
}
