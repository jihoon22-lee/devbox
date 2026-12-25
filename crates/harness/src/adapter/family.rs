//! The tools Devbox holds a conversation with.

use super::{Tool, antigravity, claude, codex, omp, opencode, pi, registered, synthetic};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Family {
    Codex,
    Claude,
    Synthetic,
    Antigravity,
    OpenCode,
    Pi,
    Omp,
    /// A tool the user registered: any that speaks the Agent Client Protocol.
    Registered,
}

pub fn tool(family: Family) -> &'static dyn Tool {
    match family {
        Family::Codex => &codex::Codex,
        Family::Claude => &claude::Claude,
        Family::Synthetic => &synthetic::Synthetic,
        Family::Antigravity => &antigravity::Antigravity,
        Family::OpenCode => &opencode::OpenCode,
        Family::Pi => &pi::Pi,
        Family::Omp => &omp::Omp,
        Family::Registered => &registered::Registered,
    }
}
