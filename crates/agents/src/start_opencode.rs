//! What the start script does about opencode 2's shared server. Its terminal screens share one
//! background server, which loads plugins for them all: a task needs a server of its own
//! (`--standalone`), or it gets no reports, or another window's. opencode 1 has no such option.
use crate::plan::sh_quote;
use std::path::Path;

/// Written beside the launch's phase file when its opencode is 2.x, which has no `export`
/// (`usage_plugins`).
pub(crate) const STANDALONE_MARK: &str = "opencode-standalone";

/// Whether the profile's `command` already says which server to use. The tool ends at once when
/// `--standalone` comes twice or with `--server`.
fn chooses_server(command: &str) -> bool {
    command.split_ascii_whitespace().any(|word| {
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
    // The mark of the launch before stays until the answer is in: a usage read meanwhile must not
    // run `export`. The line break keeps a comment at the end of the command from swallowing the rest.
    let lines = format!(
        "standalone=\nhelp=$(unset DEVBOX_AGENT_ID DEVBOX_AGENT_LAUNCH; {tool} --help 2>&1 </dev/null\n)\ncase $help in *--standalone*) standalone=--standalone; : > {mark} ;; *) rm -f {mark} ;; esac\n"
    );
    (lines, " $standalone")
}
