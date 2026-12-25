//! What the profile's command leaves of what Devbox gives OpenCode. It is read as text: this is no
//! shell. So nothing counts as OpenCode itself but a form that surely is.

use super::{CONTENT, DISABLE_PROJECT, PROJECT_DISABLE};

/// The variables that say where OpenCode's settings are.
const MOVING: [&str; 4] = [
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "HOME",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    /// OpenCode itself, which reads the settings looked at here and gets our variables.
    Itself,
    /// OpenCode may read other settings, or not get our variables.
    Unsure,
    /// `env` empties the environment first: nothing we give arrives.
    Empty,
}

/// The command sets a variable of ours itself, and `name=value command` wins over what we give.
pub(super) fn overrides(command: &str) -> bool {
    [DISABLE_PROJECT, PROJECT_DISABLE, CONTENT]
        .iter()
        .any(|name| command.contains(name))
}

/// Without any character that means something to the shell.
fn plain(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_alphanumeric() || "_-./,:=@%+~".contains(c))
}

/// OpenCode after nothing but assignments, or after `env` and assignments. Reading a variable, as
/// in `$HOME/bin/opencode`, moves nothing.
pub(super) fn start(command: &str) -> Start {
    // Any other character may start a second command.
    let known = |c: char| plain(c.encode_utf8(&mut [0; 4])) || " \t'\"${}".contains(c);
    if !command.chars().all(known) {
        return Start::Unsure;
    }
    let mut words = command.split([' ', '\t']).filter(|word| !word.is_empty());
    let (mut env, mut empty, mut unsure) = (false, false, false);
    while let Some(word) = words.next() {
        // What is quoted may hold spaces, and then the words are not what they look like.
        if word.contains(['\'', '"']) {
            break;
        }
        if let Some((name, value)) = assignment(word) {
            // Only in an argument of `env` a variable that is read may become more words.
            unsure |= MOVING.contains(&name) || env && !plain(value);
        } else if !env && plain(word) && (word == "env" || word.ends_with("/env")) {
            env = true;
        } else if env && word.starts_with('-') {
            unsure = true;
            match word {
                "-" | "-i" | "--ignore-environment" => empty = true,
                // Their value is the next word.
                "-u" | "--unset" | "-C" | "--chdir" | "-a" | "--argv0" => _ = words.next(),
                _ => {}
            }
        } else if !is_opencode(word) {
            break;
        } else if empty {
            return Start::Empty;
        } else if unsure {
            break;
        } else {
            return Start::Itself;
        }
    }
    Start::Unsure
}

fn assignment(word: &str) -> Option<(&str, &str)> {
    word.split_once('=').filter(|(name, _)| {
        !name.starts_with(|c: char| c.is_ascii_digit())
            && !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_opencode(word: &str) -> bool {
    // `$HOMEBREW/bin/opencode` reads another variable.
    let path = ["$HOME", "${HOME}"]
        .iter()
        .find_map(|home| word.strip_prefix(home).filter(|rest| rest.starts_with('/')))
        .unwrap_or(word);
    // `HOME+=/x/opencode` is no program: it adds to a variable.
    (path == "opencode" || path.ends_with("/opencode")) && plain(path) && !path.contains('=')
}
