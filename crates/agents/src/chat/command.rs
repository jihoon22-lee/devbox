//! How the tool of a conversation is started: as the shell line of its profile or, when the user
//! registered it, as a program with arguments that no shell reads.

use crate::{
    command_path::{ResolvedCommand, tool_path},
    plan::sh_quote,
    profile::ToolProfile,
};
use devbox_harness::host::start::ToolCommand;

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
    "OMP_CODING_AGENT_DIR",
    "OMP_CONFIG_DIR",
    "OMP_CONFIG_FILES",
    "OMP_PROFILE",
    "OMP_SHELL_PREFIX",
    "OMP_SESSION_DIR",
];

/// Keep quoting and program selection but drop settings before folder consent.
pub(super) fn isolate(
    line: &mut ToolLine,
    parsed: &devbox_harness::profile::Invocation<'_>,
) -> Option<()> {
    line.remove = REDIRECTS;
    let mut assigned = REDIRECTS.to_vec();
    assigned.push("HOME");
    line.tool = parsed.without_assignments(&assigned)?.into();
    Some(())
}
