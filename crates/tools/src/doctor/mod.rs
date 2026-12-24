mod agent_tools;
mod checks;
mod extended;
mod probe;
mod tool_row;
pub mod wsl;

pub use checks::{Scope, checks, checks_for, checks_only, tmux_at_least};
pub use probe::{
    AgentAuth, AgentCommand, AgentTool, DockerProbe, Probe, ProbeIssue, Probed, RustVersions,
    ToolLookup,
};

#[cfg(test)]
mod checks_tests;

#[cfg(test)]
mod extension_tests;

#[cfg(test)]
mod tool_row_tests;
