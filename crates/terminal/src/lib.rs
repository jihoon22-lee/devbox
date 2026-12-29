//! Devbox-owned tmux terminal sessions, metadata and typed RPC declarations.
mod attach;
mod attach_gate;
#[cfg(unix)]
mod attach_history;
#[cfg(target_os = "linux")]
mod attach_input;
mod foreground;
mod limits;
pub mod model;
mod program;
mod service;
mod store;
pub mod tmux;
use devbox_core::Migration;
use devbox_protocol::{Exporter, method, topic};
pub use limits::{MAX_COMMAND_BYTES, validate_command};
pub use model::*;
pub use service::{TerminalService, canonical_cwd, validate_title};
pub const TMUX_CONF: &str = include_str!("../assets/tmux.conf");
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        domain: "terminal",
        version: 1,
        sql: store::MIGRATION_1,
    },
    Migration {
        domain: "terminal",
        version: 2,
        sql: store::MIGRATION_2,
    },
];
method!(pub TerminalAttach = "terminal.attach", stream, AttachSession => TerminalAttached, TerminalError);
method!(pub TerminalWaitInput = "terminal.wait_input", query, WaitTerminalInput => TerminalInputDrained, TerminalError);
method!(pub TerminalResize = "terminal.resize", mutation, ResizeStream => devbox_protocol::Done, TerminalError);
method!(pub TerminalList = "terminal.list", query, ListSessions => SessionList, TerminalError);
method!(pub TerminalCreate = "terminal.create", mutation, CreateSession => TerminalSession, TerminalError);
method!(pub TerminalRename = "terminal.rename", mutation, RenameSession => devbox_protocol::Done, TerminalError);
method!(pub TerminalClose = "terminal.close", mutation(always), CloseSession => devbox_protocol::Done, TerminalError);
method!(pub TerminalSetProject = "terminal.set_project", mutation, SetSessionProject => devbox_protocol::Done, TerminalError);
method!(pub TerminalCurrentDirectory = "terminal.current_directory", query, SessionDirectory => CurrentDirectory, TerminalError);
method!(pub TerminalZellijList = "terminal.zellij_list", query, devbox_protocol::system::PingParams => ZellijSessions, TerminalError);
method!(pub Profiles = "terminal.profiles", query, devbox_protocol::system::PingParams => TerminalProfiles, TerminalError);
topic!(pub TerminalChangedTopic = "terminal.changed", TerminalChanged);
pub fn export<X: Exporter>(exporter: &mut X) {
    exporter.method::<TerminalAttach>();
    exporter.method::<TerminalWaitInput>();
    exporter.method::<TerminalResize>();
    exporter.method::<TerminalList>();
    exporter.method::<TerminalCreate>();
    exporter.method::<TerminalRename>();
    exporter.method::<TerminalClose>();
    exporter.method::<TerminalSetProject>();
    exporter.method::<TerminalCurrentDirectory>();
    exporter.method::<TerminalZellijList>();
    exporter.method::<Profiles>();
    exporter.topic::<TerminalChangedTopic>();
}
