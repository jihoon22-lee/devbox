//! Claude Code: JSON lines over pipes, one conversation per process.

pub mod past;
pub mod trust;

#[cfg(test)]
mod past_tests;
#[cfg(test)]
mod trust_tests;

use super::Place;
use std::path::{Path, PathBuf};

/// The folder Claude Code keeps its settings and histories in: named in the profile's command,
/// else `$CLAUDE_CONFIG_DIR`, else `~/.claude`. `None` when that is not an absolute path we can
/// read.
fn config_folder(place: &Place<'_>) -> Option<PathBuf> {
    const NAMED: &str = "CLAUDE_CONFIG_DIR=";
    let command = place.command;
    let named = command
        .match_indices(NAMED)
        .filter(|(at, _)| {
            !command[..*at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
        .last();
    let folder = match named {
        Some((at, _)) => spelled(&command[at + NAMED.len()..], place.home)?,
        None => (place.var)("CLAUDE_CONFIG_DIR")
            .map_or_else(|| place.home.join(".claude"), PathBuf::from),
    };
    folder.is_absolute().then_some(folder)
}

/// The path written at the start of `rest`, up to the end of that shell word. `None` when a shell
/// would do more to it than put the home folder in front: we do not guess.
fn spelled(rest: &str, home: &Path) -> Option<PathBuf> {
    let mut open = None;
    let end = rest.find(|c| match open {
        Some(quote) => {
            if c == quote {
                open = None;
            }
            false
        }
        None if c == '\'' || c == '"' => {
            open = Some(c);
            false
        }
        None => " \t\n;&|".contains(c),
    });
    let word = &rest[..end.unwrap_or(rest.len())];
    let (quote, value) = ['\'', '"']
        .into_iter()
        .find_map(|quote| {
            let inside = word.strip_prefix(quote)?.strip_suffix(quote)?;
            Some((Some(quote), inside))
        })
        .unwrap_or((None, word));
    let below = [
        ("~/", quote.is_none()),
        ("$HOME/", quote != Some('\'')),
        ("${HOME}/", quote != Some('\'')),
    ]
    .into_iter()
    .find_map(|(start, replaced)| value.strip_prefix(start).filter(|_| replaced));
    if below.unwrap_or(value).contains(['$', '`', '\\', '\'', '"']) {
        return None;
    }
    Some(match below {
        Some(below) => home.join(below.trim_start_matches('/')),
        None => PathBuf::from(value),
    })
}
