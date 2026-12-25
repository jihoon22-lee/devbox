//! How the tool of a conversation is started: as the shell line of its profile or, when the user
//! registered it, as a program with arguments that no shell reads.

use crate::{
    command_path::{ResolvedCommand, program_of, plain_words, tool_arguments, tool_path},
    plan::sh_quote,
    profile::ToolProfile,
    reserve::program_name,
};
use devbox_harness::{
    adapter::{Family, rpc::overrides},
    host::start::ToolCommand,
};
use std::path::Path;

/// The tool and its `PATH`.
pub(super) struct ToolLine {
    pub tool: ToolCommand,
    pub path: Option<String>,
    pub remove: &'static [&'static str],
}

/// More arguments, each of them one word for the tool.
pub(super) fn with(tool: &ToolCommand, arguments: &[String]) -> ToolCommand {
    match tool {
        ToolCommand::Line(line) => {
            let mut line = line.clone();
            for argument in arguments {
                line.push(' ');
                line.push_str(&sh_quote(argument));
            }
            line.into()
        }
        ToolCommand::Program(program, own) => {
            ToolCommand::Program(program.clone(), [own, arguments].concat())
        }
    }
}

/// `found` is the program the lookup gave for the profile.
pub(super) fn tool_line(
    profile: &ToolProfile,
    found: Option<ResolvedCommand>,
    arguments: &[String],
) -> ToolLine {
    let tool = match (profile.acp.as_deref(), &found) {
        (Some([_, own @ ..]), Some(found)) => {
            ToolCommand::Program(found.program.to_string_lossy().into_owned(), own.to_vec())
        }
        _ => profile.command.as_str().into(),
    };
    // A command whose program cannot be told keeps the inherited `PATH`.
    let path = found
        .filter(|_| profile.acp.is_some() || profile.lookup_program().is_some())
        .and_then(|found| {
            let service = std::env::var_os("PATH").unwrap_or_default();
            tool_path(&found.program, &service).into_string().ok()
        });
    ToolLine {
        tool: with(&tool, arguments),
        path,
        remove: &[],
    }
}

pub(super) const REDIRECTS: &[&str] = &[
    "PI_CODING_AGENT_DIR",
    "PI_CONFIG_DIR",
    "PI_CONFIG_FILES",
    "PI_PROFILE",
    "PI_SHELL_PREFIX",
    "PI_SESSION_DIR",
    "PI_CODING_AGENT_SESSION_DIR",
    "OMP_CODING_AGENT_DIR",
    "OMP_CONFIG_DIR",
    "OMP_CONFIG_FILES",
    "OMP_PROFILE",
    "OMP_SHELL_PREFIX",
    "OMP_SESSION_DIR",
];

/// Whether a negative login or model answer must wait for the real
/// opening, where the user's settings and credentials will be available.
pub(super) fn prepare_probe(
    line: &mut ToolLine,
    profile: &ToolProfile,
    family: Family,
    home: &Path,
) -> Option<bool> {
    if !matches!(family, Family::Claude | Family::Pi | Family::Omp) {
        return Some(false);
    }
    let parsed = devbox_harness::profile::invocation(&profile.command, None)?;
    let options = parsed
        .words
        .iter()
        .skip(1)
        .any(|arg| matches!(arg.split('=').next(), Some("--settings" | "--config")));
    if family == Family::Claude {
        line.tool = parsed.prefix.into();
        return Some(options);
    }
    let private = family == Family::Omp && overrides::private_home(home);
    let mut removed = REDIRECTS.to_vec();
    removed.push("HOME");
    let omitted = parsed
        .assignments
        .iter()
        .any(|(key, _)| removed.contains(&key.as_str()))
        || REDIRECTS.iter().any(|key| std::env::var_os(key).is_some());
    line.remove = REDIRECTS;
    line.tool = parsed.probe_prefix(&removed, private)?.into();
    Some(private || omitted || options)
}

/// A chat may have a wrapper or an unfamiliar option. A prompt or subcommand
/// would consume the protocol arguments instead of starting the conversation.
pub(super) fn action(family: Family, command: &str) -> bool {
    if matches!(family, Family::Synthetic | Family::Registered) {
        return false;
    }
    let program = program_name(family);
    tool_arguments(command, &program).any(|args| !options(family, &args, false))
}

/// Reading requires a known program and known options, even when a chat could open.
pub(super) fn reader(family: Family, command: &str) -> bool {
    let Some(words) = plain_words(command) else {
        return false;
    };
    let Some((program, args)) = words.split_first() else {
        return false;
    };
    let name = program_name(family);
    let direct = program == &name
        || ((program.starts_with('/') || program.starts_with("~/"))
            && program.rsplit('/').next() == Some(name.as_str())
            && !program.contains('='));
    direct && options(family, args, true)
}

fn options(family: Family, args: &[String], reading: bool) -> bool {
    use Family::*;
    let mut args = args.iter().map(String::as_str);
    while let Some(word) = args.next() {
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        match (family, name) {
            (_, "--" | "-" | "--prompt" | "--print") | (Claude | Pi | Omp, "-p") => return false,
            (Codex, "--no-alt-screen" | "--no-daemon")
            | (Claude | Pi | Omp, "--verbose")
            | (
                Antigravity,
                "--sandbox" | "--dangerously-skip-permissions" | "--disable-telemetry",
            ) if inline.is_none() => {}
            (Codex, "--model" | "--sandbox" | "--ask-for-approval")
            | (OpenCode, "--log-level")
            | (Claude, "--model" | "--permission-mode" | "--effort")
            | (Antigravity, "--mode" | "--model" | "--effort")
            | (Pi | Omp, "--mode" | "--model") => {
                if inline
                    .or_else(|| args.next())
                    .is_none_or(|value| value.is_empty() || value.starts_with('-'))
                {
                    return false;
                }
            }
            _ if !reading && name.starts_with('-') => {
                if inline.is_none() && chat_value(family, name) {
                    args.next();
                }
            }
            _ => return false,
        }
    }
    true
}

/// A separate word after these options belongs to the option.
fn chat_value(family: Family, name: &str) -> bool {
    use Family::*;
    matches!(
        (family, name),
        (
            Codex,
            "-c" | "--config"
                | "-m"
                | "-s"
                | "-a"
                | "-C"
                | "--cd"
                | "--profile"
                | "-p"
                | "--enable"
                | "--disable"
                | "--add-dir"
        ) | (
            Claude,
            "--settings"
                | "--plugin-dir"
                | "--mcp-config"
                | "--add-dir"
                | "--agent"
                | "--permission-prompt-tool"
        ) | (
            OpenCode,
            "-m" | "--model" | "--agent" | "--port" | "--hostname"
        ) | (
            Antigravity,
            "--add-dir" | "--agent" | "--log-file" | "--ide-mcp-port"
        ) | (
            Pi | Omp,
            "--extension" | "-e" | "--provider" | "--thinking" | "--session-dir" | "--tools"
        )
    )
}
