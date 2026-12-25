//! What the user's command and settings file of omp already say of the approval mode. Where
//! either could mean something else, nothing is read from the file: asking once more costs less
//! than running unasked.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, file_within, seen};
use crate::profile::Invocation;
use std::path::{Path, PathBuf};

const MODES: [&str; 4] = ["always-ask", "always-ask-cached", "write", "yolo"];
/// Narrower than every other: it also asks before a file is read.
const CACHED: &str = "always-ask-cached";
/// For a mode the command gives and we cannot read, as a variable is: the narrowest the screen
/// offers, and never the file's, unless that is [`CACHED`].
const UNREAD: &str = "always-ask";
const MAX_FILE: u64 = 1024 * 1024;

pub(super) fn mode(word: &str) -> Option<&'static str> {
    MODES.into_iter().find(|mode| *mode == word)
}

fn unquoted(word: &str) -> &str {
    ['\'', '"']
        .into_iter()
        .find_map(|quote| word.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(word)
}

/// `name`, also with `=` and a value.
fn is_flag(word: &str, name: &str) -> bool {
    word.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

/// The command ends approvals: a later `--approval-mode` loses to these words. `--plan-yolo` is
/// not one: omp still asks under `--approval-mode always-ask`.
pub(super) fn unasked(args: &[String]) -> bool {
    args.iter()
        .any(|word| is_flag(word, "--yolo") || is_flag(word, "--auto-approve"))
}

/// The value of the command's last --approval-mode, after removing shell quotes.
pub(super) fn named(args: &[String]) -> Option<&'static str> {
    let mut said = None;
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == "--approval-mode" {
            said = Some(words.next().and_then(mode).unwrap_or(UNREAD));
        } else if let Some(value) = word.strip_prefix("--approval-mode=") {
            said = Some(mode(value).unwrap_or(UNREAD));
        }
    }
    said
}

/// The command may make omp read other settings than the file we find.
fn redirects(line: &Invocation<'_>) -> bool {
    line.assignments
        .iter()
        .any(|(name, _)| name == "HOME" || name.starts_with("PI_") || name.starts_with("OMP_"))
        || line.words[1..]
            .iter()
            .any(|word| is_flag(word, "--profile") || is_flag(word, "--config"))
}

/// An `.env` omp loads may name settings files that are laid over the user's, or move the folder
/// they are read from. One that cannot be read may do either.
fn moved(dotenv: &Path) -> bool {
    if matches!(seen(dotenv), Ok(Seen::Absent)) {
        return false;
    }
    let Ok(Some(bytes)) = file_within(dotenv, MAX_FILE) else {
        return true;
    };
    let text = String::from_utf8_lossy(&bytes);
    let names = ["CONFIG_FILES", "CODING_AGENT_DIR", "CONFIG_DIR", "PROFILE"];
    // omp takes `OMP_` in such a file for `PI_`.
    ["PI_", "OMP_"].iter().any(|start| {
        names
            .iter()
            .any(|name| text.contains(&format!("{start}{name}")))
    })
}

/// The mode the user's own settings file decides. `None` whenever the file could mean anything
/// else.
pub(super) fn written(place: &Place<'_>, line: &Invocation<'_>) -> Option<&'static str> {
    let others = [
        "OMP_PROFILE",
        "PI_PROFILE",
        "PI_CONFIG_DIR",
        "PI_CONFIG_FILES",
        "OMP_CONFIG_FILES",
    ];
    if redirects(line) || others.iter().any(|n| (place.var)(n).is_some()) {
        return None;
    }
    let folder = agent(place);
    let dotenvs = [
        place.home.join(".env"),
        place.home.join(".omp/.env"),
        folder.join(".env"),
    ];
    if dotenvs.iter().any(|dotenv| moved(dotenv)) {
        return None;
    }
    in_file(&folder)
}

/// [`CACHED`] where the command or the user's file plainly gives it, even one that is not to be
/// trusted: no other mode asks more.
pub(super) fn narrowest(place: &Place<'_>, args: &[String]) -> Option<&'static str> {
    [named(args), in_file(&agent(place))]
        .contains(&Some(CACHED))
        .then_some(CACHED)
}

fn agent(place: &Place<'_>) -> PathBuf {
    let folder = (place.var)("PI_CODING_AGENT_DIR").filter(|value| !value.is_empty());
    folder.map_or_else(|| place.home.join(".omp/agent"), PathBuf::from)
}

/// The mode `config.yml` of an agent folder gives, whatever else omp may read.
fn in_file(folder: &Path) -> Option<&'static str> {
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
pub(super) fn program(line: Option<&Invocation<'_>>) -> String {
    let name = line.and_then(|line| line.words[0].rsplit('/').next());
    let plain = |c: char| c.is_alphanumeric() || "._-".contains(c);
    name.filter(|name| !name.is_empty() && name.chars().all(plain))
        .unwrap_or("omp")
        .to_owned()
}
