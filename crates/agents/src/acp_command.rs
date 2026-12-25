//! `acp`: the program and the arguments a profile with `hooks = "none"` is started with as a
//! conversation. No shell reads them: each text reaches the tool as it is written.
use crate::profile::{Hooks, ProfileError, ToolProfile};
use serde::{Deserialize, Deserializer, de};
use std::path::Path;

/// Normalize all spellings before validating, binding consent or launching the tool.
pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Command {
        Words(Vec<String>),
        Program(String, Vec<String>),
        Line(String),
    }
    let Some(command) = Option::<Command>::deserialize(input)? else {
        return Ok(None);
    };
    let words = match command {
        Command::Words(words) => words,
        Command::Program(program, args) => std::iter::once(program).chain(args).collect(),
        Command::Line(line) => devbox_harness::profile::registered_words(&line)
            .ok_or_else(|| de::Error::custom("acp must name one program with literal arguments"))?,
    };
    Ok(Some(words))
}

/// The most texts, the program among them.
const MAX_TEXTS: usize = 32;
/// The longest text, in bytes.
const MAX_TEXT: usize = 4 * 1024;

/// A name to look up, or a path that says the same from any folder.
fn startable(program: &str) -> bool {
    let inside_home = |rest: &str| !rest.is_empty() && !rest.starts_with('/');
    !program.contains('/') && !matches!(program, "." | "..")
        || program.starts_with('/')
        || program.strip_prefix("~/").is_some_and(inside_home)
}

/// A profile's `acp` can be started, and only a profile nothing is connected to has one: the
/// conversations of the other tools are started by their `command`.
pub(crate) fn check(profile: &ToolProfile) -> Result<(), ProfileError> {
    let Some(texts) = &profile.acp else {
        return Ok(());
    };
    let program = texts.first().map(String::as_str).unwrap_or_default();
    let reason = if profile.hooks != Hooks::None {
        "only a profile with hooks = \"none\" takes it"
    } else if texts.len() > MAX_TEXTS || texts.iter().any(|text| text.len() > MAX_TEXT) {
        "takes up to 32 texts of up to 4 KiB each"
    } else if texts.iter().any(|text| text.chars().any(char::is_control)) {
        "must not have control characters"
    } else if program.trim().is_empty() {
        "must start with the program to run"
    } else if !startable(program) {
        "the program must be a name, an absolute path or a path that starts with ~/"
    } else {
        return Ok(());
    };
    Err(ProfileError::Acp {
        profile: profile.id.clone(),
        reason,
    })
}

/// The program to look up: `~/` stands for the user's home folder.
pub(crate) fn program(program: &str, home: &Path) -> String {
    program.strip_prefix("~/").map_or_else(
        || program.to_owned(),
        |rest| home.join(rest).to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
#[path = "acp_command_tests.rs"]
mod tests;
