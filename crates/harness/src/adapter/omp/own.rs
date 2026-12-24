//! What the user's command and settings file of omp already say of the approval mode. Where
//! either could mean something else, nothing is read from the file: asking once more costs less
//! than running unasked.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, file_within, seen};
use std::path::PathBuf;

const MODES: [&str; 4] = ["always-ask", "always-ask-cached", "write", "yolo"];
/// For a mode the command gives and we cannot read, as a variable is: the narrowest, and never
/// the file's.
const UNREAD: &str = "always-ask";
const MAX_FILE: u64 = 1024 * 1024;

fn mode(word: &str) -> Option<&'static str> {
    MODES.into_iter().find(|mode| *mode == word)
}

fn unquoted(word: &str) -> &str {
    ['\'', '"']
        .into_iter()
        .find_map(|quote| word.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(word)
}

fn words(command: &str) -> impl Iterator<Item = &str> {
    command.split_whitespace().map(unquoted)
}

/// `name`, also with `=` and a value.
fn is_flag(word: &str, name: &str) -> bool {
    word.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

/// The command ends approvals: a later `--approval-mode` loses to these words.
pub(super) fn unasked(command: &str) -> bool {
    let ending = ["--yolo", "--auto-approve", "--plan-yolo"];
    words(command).any(|word| ending.iter().any(|name| is_flag(word, name)))
}

/// The mode the words of the profile's command decide.
pub(super) fn said(command: &str) -> Option<&'static str> {
    if unasked(command) {
        return Some("yolo");
    }
    let mut said = None;
    let mut words = words(command);
    while let Some(word) = words.next() {
        if word == "--approval-mode" {
            said = Some(words.next().and_then(mode).unwrap_or(UNREAD));
        } else if let Some(value) = word.strip_prefix("--approval-mode=") {
            said = Some(mode(unquoted(value)).unwrap_or(UNREAD));
        }
    }
    said
}

/// The command may make omp read other settings than the file we find.
fn redirects(word: &str) -> bool {
    let variable = ["PI_", "OMP_", "HOME="]
        .iter()
        .any(|start| word.starts_with(start));
    is_flag(word, "--profile") || is_flag(word, "--config") || (variable && word.contains('='))
}

/// The mode the user's own settings file decides. `None` whenever the file could mean anything
/// else.
pub(super) fn written(place: &Place<'_>) -> Option<&'static str> {
    let profiles = ["OMP_PROFILE", "PI_PROFILE", "PI_CONFIG_DIR"];
    if words(place.command).any(redirects) || profiles.iter().any(|n| (place.var)(n).is_some()) {
        return None;
    }
    let folder = (place.var)("PI_CODING_AGENT_DIR").filter(|value| !value.is_empty());
    let folder = folder.map_or_else(|| place.home.join(".omp/agent"), PathBuf::from);
    // A relative one is relative to where omp starts.
    if !folder.is_absolute() || !matches!(seen(&folder.join("config.yaml")), Ok(Seen::Absent)) {
        return None;
    }
    let bytes = file_within(&folder.join("config.yml"), MAX_FILE).ok()??;
    parsed(std::str::from_utf8(&bytes).ok()?)
}

/// `approvalMode` one level below the only `tools:` of the first column, as omp writes it itself.
/// No YAML is parsed: every other shape is not read.
fn parsed(text: &str) -> Option<&'static str> {
    // YAML also ends a line at a lone CR.
    if text.replace("\r\n", "\n").contains('\r') {
        return None;
    }
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !matches!(line.trim_start().chars().next(), None | Some('#')))
        .collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let tabbed = |line: &&str| line[..indent(line)].contains('\t');
    let count = |found: fn(&str) -> bool| lines.iter().filter(|line| found(line)).count();
    if lines.iter().any(tabbed)
        || count(|line| line.contains("approvalMode")) != 1
        || count(|line| line.starts_with("tools:")) != 1
    {
        return None;
    }
    let at = lines.iter().position(|line| line.starts_with("tools:"))?;
    let after = &lines[at]["tools:".len()..];
    let opens = after.trim().is_empty() || after.starts_with(' ') && after.trim().starts_with('#');
    if !opens {
        return None;
    }
    let mut below = lines[at + 1..]
        .iter()
        .take_while(|line| line.starts_with(' '))
        .peekable();
    let child = indent(below.peek()?);
    let value = below
        .filter(|line| indent(line) == child)
        .find_map(|line| line.trim_start().strip_prefix("approvalMode: "))?;
    let value = value.split_once(" #").map_or(value, |(value, _)| value);
    mode(unquoted(value.trim()))
}

/// The name of the program the command starts, for a text.
pub(super) fn program(command: &str) -> String {
    let assigns = |word: &&str| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let started = command.split_whitespace().find(|word| !assigns(word));
    let name = started.and_then(|word| unquoted(word).rsplit('/').next());
    let plain = |c: char| c.is_alphanumeric() || "._-".contains(c);
    name.filter(|name| !name.is_empty() && name.chars().all(plain))
        .unwrap_or("omp")
        .to_owned()
}
