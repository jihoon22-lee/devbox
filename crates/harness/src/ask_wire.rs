//! Frames on the private socket between a host and a delegation server.
//! The header and raw body use the same framing as the daemon connection.
use serde::{Deserialize, Serialize};

pub const ASK_PROTOCOL: u32 = 1;
pub const MAX_ASK: usize = 128 * 1024;
pub const MAX_ASKS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromServer {
    Hello {
        protocol: u32,
        input: InputKind,
    },
    /// Body: JSON arguments. The id is local to this server.
    Call {
        id: u64,
        name: String,
    },
    Told {
        id: u64,
    },
    Cancel {
        id: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputKind {
    Pipe,
    Socket { peer: u32 },
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToServer {
    Welcome,
    Closed,
    /// Body: the text for the tool.
    Answer {
        id: u64,
        error: bool,
    },
}
