//! The tools Devbox holds a conversation with.

use super::{Tool, antigravity, claude, codex, omp, opencode, pi, synthetic};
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
    }
}
