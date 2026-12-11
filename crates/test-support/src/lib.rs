//! Fixture helpers shared by test code across the workspace. Never a runtime dependency.

mod executable;
mod tmux;

pub use executable::write_executable;
pub use tmux::{TmuxCleanup, kill_tmux_server};
