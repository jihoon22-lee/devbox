//! What the start script does about opencode 2's shared server. Its terminal screens share one
//! background server, which loads plugins for them all: a task needs a server of its own
//! (`--standalone`), or it gets no reports, or another window's. opencode 1 has no such option.
use crate::plan::sh_quote;
use std::path::Path;

/// Written beside the launch's phase file when its opencode is 2.x, which has no `export`
/// (`usage_plugins`).
pub(crate) const STANDALONE_MARK: &str = "opencode-standalone";

/// The longest the question may take; without an answer the option is not added.
const HELP_SECONDS: u32 = 10;

/// Whether the profile's `command` already says which server to use. The tool ends at once when
/// `--standalone` comes twice or with `--server`.
fn chooses_server(command: &str) -> bool {
    command
        .split_ascii_whitespace()
        .take_while(|word| !word.starts_with('#'))
        .any(|word| {
            let word = word.trim_matches(['\'', '"']);
            let name = word.split_once('=').map_or(word, |(name, _)| name);
            name == "--standalone" || name == "--server"
        })
}

/// The lines that run before the launch of `tool`, and what its launch line gets after the
/// command. The installed program is asked, by the script and not by devbox's daemon, without
/// the task's id and launch: nothing of this one call may report as the task.
pub(super) fn server_choice(tool: &str, phase_file: &str) -> (String, &'static str) {
    let mark = sh_quote(
        &Path::new(phase_file)
            .with_file_name(STANDALONE_MARK)
            .to_string_lossy(),
    );
    // Only opencode 2 has either option.
    if chooses_server(tool) {
        return (format!(": > {mark}\n"), "");
    }
    // A comment would swallow `--help` and the redirections, and the question would start the tool.
    if tool
        .split_ascii_whitespace()
        .any(|word| word.starts_with('#'))
    {
        return (format!("rm -f {mark}\n"), "");
    }
    // The mark of the launch before stays until the answer is in: a usage read meanwhile must not
    // run `export`. `timeout` cannot run shell syntax, so it runs a shell that does.
    let question = sh_quote(&format!("{tool} --help"));
    let lines = format!(
        "limit=\nif command -v timeout >/dev/null; then limit='timeout -k 1 {HELP_SECONDS}'; fi\nstandalone=\nhelp=$(unset DEVBOX_AGENT_ID DEVBOX_AGENT_LAUNCH; $limit bash -c {question} 2>&1 </dev/null)\ncase $?:$help in 124:*|137:*) rm -f {mark} ;; *--standalone*) standalone=--standalone; : > {mark} ;; *) rm -f {mark} ;; esac\n"
    );
    (lines, " $standalone")
}
