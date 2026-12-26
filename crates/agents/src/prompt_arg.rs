//! `promptArg`: how a profile with `hooks = "none"` or `"omp"` gets the task's prompt as an
//! argument. The other families pass the prompt their own fixed way
//! (`start::render_start_script`).
//!
//! | `promptArg` | appended to the command |
//! |---|---|
//! | `"--flag"` or `"-f"` | ` --flag "<prompt>"` |
//! | `"--flag="` | ` --flag="<prompt>"` (one argument) |
//! | `"--"` | ` -- "<prompt>"` |
//! | `""` | ` "<prompt>"` (the prompt alone) |
use crate::plan::sh_quote;
use crate::profile::{ProfileError, ToolProfile};

/// The longest flag accepted.
const MAX_FLAG_BYTES: usize = 64;

/// Whether `flag` is the empty string, `--`, or one option name: `-` or `--`, a letter or digit,
/// then letters, digits, `-` and `_`, with an optional `=` at the end. The flag goes into the
/// start script as written, so nothing a shell reads specially is accepted.
fn valid(flag: &str) -> bool {
    if flag.is_empty() || flag == "--" {
        return true;
    }
    let name = flag.strip_suffix('=').unwrap_or(flag);
    let Some(name) = name.strip_prefix("--").or_else(|| name.strip_prefix('-')) else {
        return false;
    };
    flag.len() <= MAX_FLAG_BYTES
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A profile's `promptArg` is one of the accepted forms, and only a profile nothing is connected
/// to has one: the other tool families pass the prompt their own way.
pub(crate) fn check(profile: &ToolProfile) -> Result<(), ProfileError> {
    let Some(flag) = &profile.prompt_arg else {
        return Ok(());
    };
    let reason = if !profile.hooks.plain() {
        "only a profile with hooks = \"none\" or \"omp\" takes it"
    } else if !valid(flag) {
        "must be \"\", \"--\" or one option such as \"--prompt\", \"-p\" or \"--prompt=\""
    } else {
        return Ok(());
    };
    Err(ProfileError::PromptArg {
        profile: profile.id.clone(),
        reason,
    })
}

/// The `promptArg` a launch of `profile` uses for `prompt`: none for an empty prompt, so nothing is
/// appended, and none for a tool family that passes it its own way.
pub(crate) fn for_launch(profile: &ToolProfile, prompt: &str) -> Option<String> {
    (profile.hooks.plain() && !prompt.trim().is_empty())
        .then(|| profile.prompt_arg.clone())
        .flatten()
}

/// A prompt the profile gets as an argument of its own, the prompt alone (`""`) or the value of a
/// separate flag (`"--flag"`, `"-f"`), may not start with `-`: the tool could read it as an
/// option. Leading blanks and line breaks do not hide the first character. The joined form
/// (`"--flag="`) and `"--"` keep any prompt an argument. Checked before anything is reserved.
pub(crate) fn admit(profile: &ToolProfile, prompt: &str) -> Result<(), crate::model::AgentsError> {
    let Some(flag) = for_launch(profile, prompt) else {
        return Ok(());
    };
    let own = flag.is_empty() || (flag != "--" && !flag.ends_with('='));
    let text = prompt.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if own && text.starts_with('-') {
        return Err(crate::model::AgentsError::PromptOption {
            tool: profile.label.clone(),
        });
    }
    Ok(())
}

/// What the start script appends for `flag`: the prompt read from `prompt_file`, in double quotes
/// as one argument, the way the tool families pass it.
pub(crate) fn rendered(flag: &str, prompt_file: &str) -> String {
    let prompt = format!("\"$(cat {})\"", sh_quote(prompt_file));
    match flag {
        "" => format!(" {prompt}"),
        joined if joined.ends_with('=') => format!(" {joined}{prompt}"),
        flag => format!(" {flag} {prompt}"),
    }
}

#[cfg(test)]
#[path = "prompt_arg_tests.rs"]
mod tests;
