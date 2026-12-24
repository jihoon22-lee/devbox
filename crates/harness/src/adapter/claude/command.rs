//! What the profile's command takes from the opened folder. `--setting-sources user` does not
//! leave that out. A shell is not imitated: a command is read only when it is plainly the words
//! it looks like, and any other that names one of the options is asked about as written.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, seen};
use std::fs;
use std::io;
use std::path::PathBuf;

const OPTIONS: [&str; 3] = ["--settings", "--mcp-config", "--plugin-dir"];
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
    let Some(words) = plain_words(place.command) else {
        named.any = true;
        for (at, _) in OPTIONS
            .iter()
            .flat_map(|option| place.command.match_indices(option))
        {
            let written = place.command[at..].trim_end();
            named.there.push(place.folder.join(written));
        }
        return Ok(named);
    };
    let folder = fs::canonicalize(place.folder)?;
    for value in values(&words) {
        if value.is_empty() {
            continue;
        }
        // An absolute path replaces the folder.
        let path = match value.strip_prefix("~/") {
            Some(below) => place.home.join(below.trim_start_matches('/')),
            None => place.folder.join(value),
        };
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

/// The words of a command that the shell takes as they stand: only characters it leaves alone,
/// `~` only where it starts a path below home, and nothing but assignments before `claude`,
/// with the options after it.
fn plain_words(command: &str) -> Option<Vec<&str>> {
    let words: Vec<&str> = command.split([' ', '\t']).collect();
    let left_alone = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    let plain = |word: &&str| {
        let rest = word.strip_prefix('~').filter(|rest| rest.starts_with('/'));
        !word.is_empty() && rest.unwrap_or(word).chars().all(left_alone)
    };
    let assignment = |word: &&str| {
        word.split_once('=').is_some_and(|(name, _)| {
            name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let names_option = |word: &&str| OPTIONS.iter().any(|option| word.contains(option));
    // `FOO=$BAR claude` and the like never get here: they name no option.
    let tool = words.iter().position(|word| !assignment(word))?;
    let is_claude = words[tool].rsplit('/').next() == Some("claude");
    (words.iter().all(plain) && is_claude && !words[..tool].iter().any(names_option))
        .then_some(words)
}

/// The values of the options that name files the tool reads with any `--setting-sources`.
fn values<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let mut values = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value)),
            None => (*word, None),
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
        values.extend(following.copied());
        values.extend(attached);
    }
    values
}
