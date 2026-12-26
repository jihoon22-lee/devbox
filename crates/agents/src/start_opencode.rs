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

/// The lines that run before the launch of `tool`, and what its launch line gets after the
/// command. The installed program is asked, by the script and not by devbox's daemon, without
/// the task's id and launch: nothing of this one call may report as the task.
pub(super) fn server_choice(tool: &str, phase_file: &str) -> (String, &'static str) {
    let mark = sh_quote(
        &Path::new(phase_file)
            .with_file_name(STANDALONE_MARK)
            .to_string_lossy(),
    );
    let skip = || (format!("rm -f {mark}\n"), "");
    let Some(line) = devbox_harness::profile::invocation(tool, None) else {
        return skip();
    };
    let program = &line.words[0];
    if program.rsplit('/').next() != Some("opencode") || line.unresolved {
        return skip();
    }
    if line.words[1..]
        .iter()
        .any(|arg| matches!(arg.split('=').next(), Some("--standalone" | "--server")))
    {
        return (format!(": > {mark}\n"), "");
    }
    // A different lookup could identify a different binary. No profile text goes to a shell.
    if line
        .assignments
        .iter()
        .any(|(name, _)| matches!(name.as_str(), "HOME" | "PATH"))
    {
        return skip();
    }
    let executable = match program.strip_prefix("~/") {
        Some(path) => format!("\"$HOME\"/{}", sh_quote(path)),
        None => sh_quote(program),
    };
    let lines = format!(
        "limit=\nif command -v timeout >/dev/null; then limit='timeout -k 1 {HELP_SECONDS}'; fi\nstandalone=\nhelp=$(unset DEVBOX_AGENT_ID DEVBOX_AGENT_LAUNCH; $limit {executable} --help 2>&1 </dev/null)\ncase $?:$help in 124:*|137:*) rm -f {mark} ;; *--standalone*) standalone=--standalone; : > {mark} ;; *) rm -f {mark} ;; esac\n"
    );
    (lines, " $standalone")
}

/// The server check sees the policy alone. Only the terminal loads the plugin.
pub(super) fn with_plugin(content: Option<&str>, plugin: String) -> String {
    use serde_json::value::RawValue;
    use std::collections::BTreeMap;
    let mut config: BTreeMap<String, Box<RawValue>> = content
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let mut plugins: Vec<Box<RawValue>> = config
        .remove("plugin")
        .and_then(|raw| serde_json::from_str(raw.get()).ok())
        .unwrap_or_default();
    plugins.push(serde_json::value::to_raw_value(&plugin).expect("plugin URL"));
    config.insert(
        "plugin".into(),
        serde_json::value::to_raw_value(&plugins).expect("plugin list"),
    );
    serde_json::to_string(&config).expect("adapter settings")
}
