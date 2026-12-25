//! The words used for the start window and the profile check.

use devbox_harness::profile::invocation;

pub(crate) fn plain_words(command: &str) -> Option<Vec<String>> {
    let line = invocation(command, None)?;
    (!line.unresolved).then_some(line.words)
}

/// A short option that takes a value consumes the rest of the word. In particular,
/// `codex -cweb_search=live` is a config value, not a worktree option.
fn changes_folder(program: &str, word: &str) -> bool {
    let option = word.split('=').next().unwrap_or_default();
    if option.starts_with("--") {
        return matches!(
            option,
            "--cd"
                | "--cwd"
                | "--chdir"
                | "--dir"
                | "--directory"
                | "--workdir"
                | "--working-dir"
                | "--working-directory"
                | "--worktree"
                | "--project-dir"
                | "--project"
                | "--prefix"
        );
    }
    let Some(short) = option.strip_prefix('-') else {
        return false;
    };
    for flag in short.chars() {
        match (program, flag) {
            ("codex", 'c' | 'm' | 's' | 'a' | 'i' | 'p') => return false,
            ("claude", 'w') | (_, 'C' | 'D') => return true,
            _ => {}
        }
    }
    false
}

/// Check the actual command line, including launcher options. A user's own program can
/// have a different name from the tool it starts.
pub(crate) fn end_reaches(command: &str, program: &str) -> bool {
    let Some(line) = invocation(command, None) else {
        return false;
    };
    let name = line.words[0].rsplit('/').next().unwrap_or_default();
    let args = &line.words[1..];
    if super::SHELL_WORDS.contains(&name)
        || matches!(name, "bash" | "sh" | "dash" | "zsh" | "fish" | "ksh")
    {
        return false;
    }
    if args.iter().any(|word| changes_folder(program, word)) {
        return false;
    }
    if matches!(name, "python" | "python3" | "node") {
        return program == "synthetic"
            && name == "python3"
            && args
                .first()
                .is_some_and(|script| !script.starts_with('-') && script.ends_with(".py"));
    }
    true
}
