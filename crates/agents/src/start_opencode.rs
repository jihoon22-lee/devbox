//! What the start script does about opencode 2's shared server. Its terminal screens share one
//! background server, which loads plugins for them all: a task needs a server of its own
//! (`--standalone`), or it gets no reports, or another window's. opencode 1 has no such option.
use super::StartPlan;
use crate::{opencode_config::with_plugin, plan::sh_quote};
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

const WARNING: &str =
    "[devbox] OPENCODE_CONFIG_CONTENT를 읽지 못해 이 작업은 devbox의 연결만 씁니다.";
pub(super) const CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

fn policy(p: &StartPlan) -> Option<&str> {
    p.variables
        .iter()
        .find(|(key, _)| *key == CONTENT)
        .map(|(_, value)| value.as_str())
}

fn policy_path(p: &StartPlan) -> String {
    format!("{}.opencode", p.phase_file)
}

// A handover policy already includes the user's settings. Neither form belongs in start.sh.
// Only the tool gets the plugin. The version check gets the policy alone.
#[must_use]
pub(crate) struct PolicyFile(Option<String>);

impl PolicyFile {
    // The script owns removal from this point on.
    pub(crate) fn launched(mut self) {
        self.0 = None;
    }
}

impl Drop for PolicyFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) fn write_policy(p: &StartPlan) -> std::io::Result<PolicyFile> {
    let Some(content) = policy(p) else {
        return Ok(PolicyFile(None));
    };
    let mut before = content.to_owned();
    let mut config = String::new();
    if let Some(path) = &p.hook_file {
        let url = super::file_url(path);
        if let Some(merged) = with_plugin(content, &url) {
            config = merged;
        } else {
            // A malformed plugin list must not discard the adapter's permission rules.
            let mut settings: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
                serde_json::from_str(content)?;
            settings.remove("plugin");
            before = serde_json::to_string(&settings)?;
            config = with_plugin(&before, &url).ok_or(std::io::ErrorKind::InvalidData)?;
        }
    }
    let path = policy_path(p);
    crate::prepare::private_file(Path::new(&path), &format!("{before}\0{config}\0"), false)?;
    Ok(PolicyFile(Some(path)))
}

pub(super) fn load_policy(p: &StartPlan) -> String {
    let path = sh_quote(&policy_path(p));
    format!(
        r#"{{ IFS= read -r -d '' devbox_before && IFS= read -r -d '' devbox_policy; }} < {path}
read_status=$?
/bin/rm -f -- {path}
[ "$read_status" = 0 ] || exit 1
"#
    )
}

pub(super) fn plugin_lines(p: &StartPlan, url: &str, dv: &str) -> String {
    if let Some(content) = policy(p) {
        let warning = if with_plugin(content, url).is_none() {
            format!("echo '{WARNING}'\n")
        } else {
            String::new()
        };
        return format!(
            "{warning}export OPENCODE_CONFIG_CONTENT=\"$devbox_policy\"\nunset devbox_policy\n"
        );
    }
    let default = sh_quote(&with_plugin("{}", url).expect("empty settings"));
    let plugin = sh_quote(url);
    format!(
        r#"devbox_config=${{OPENCODE_CONFIG_CONTENT:-}}
export OPENCODE_CONFIG_CONTENT={default}
if [ -n "$devbox_config" ]; then
  if merged=$(OPENCODE_CONFIG_CONTENT="$devbox_config" {dv} agent opencode-config --plugin {plugin}); then
    export OPENCODE_CONFIG_CONTENT="$merged"
  else
    echo '{WARNING}'
  fi
  unset merged
fi
unset devbox_config
"#
    )
}
