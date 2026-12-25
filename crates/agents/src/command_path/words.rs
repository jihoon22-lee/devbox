//! The words used for the start window and the profile check.

use devbox_harness::profile::invocation;

pub(crate) fn plain_words(command: &str) -> Option<Vec<String>> {
    let line = invocation(command, None)?;
    (!line.unresolved).then_some(line.words)
}

/// A conversation needs a known program in the task's folder. Unknown wrappers, shell syntax
/// and options that can move it are terminal-only.
pub(crate) fn end_reaches(command: &str, program: &str) -> bool {
    let Some(line) = invocation(command, None) else {
        return false;
    };
    let name = line.words[0].rsplit('/').next().unwrap_or_default();
    let args = &line.words[1..];
    // The synthetic family is only enabled in test instances and acceptance.
    let scripted = program == "synthetic"
        && (args.is_empty()
            || name == "python3"
                && args
                    .first()
                    .is_some_and(|script| !script.starts_with('-') && script.ends_with(".py")));
    (name == program || scripted && !super::SHELL_WORDS.contains(&name))
        && !args.iter().any(|word| {
            let option = word.split('=').next().unwrap_or_default();
            matches!(
                option,
                "--cd"
                    | "--cwd"
                    | "--chdir"
                    | "--directory"
                    | "--workdir"
                    | "--working-directory"
                    | "--worktree"
                    | "--project-dir"
                    | "--project"
            ) || option
                .strip_prefix('-')
                .is_some_and(|short| !short.starts_with('-') && short.contains(['C', 'w']))
        })
}
