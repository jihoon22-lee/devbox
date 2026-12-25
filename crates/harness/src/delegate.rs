//! How a conversation can be given Devbox's delegation tools.
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegateWay {
    No,
    Server { parent: ServerParent, again: bool },
    OwnLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerParent {
    Tool,
    ToolsChild,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delegate {
    pub server: String,
    pub program: String,
    pub arguments: Vec<String>,
}

/// A name that a project's server list cannot anticipate. Fail the opening
/// if the system cannot provide randomness.
pub fn new_server_name() -> String {
    let mut bytes = [0; 4];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .expect("randomness for a delegation server");
    format!("devbox_delegate_{:08x}", u32::from_ne_bytes(bytes))
}
