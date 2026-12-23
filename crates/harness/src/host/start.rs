//! What the daemon tells a host to run. It goes through a file because it can hold secrets, and
//! the host removes that file as soon as it has read it.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartFile {
    pub protocol: u32,
    pub socket: PathBuf,
    pub folder: PathBuf,
    /// Shell lines that run before the tool, with the meaning they have in a start script.
    pub prepare: Vec<String>,
    /// The tool as one shell line.
    pub tool: String,
    /// `PATH` for the tool only. `None` leaves the inherited one.
    pub path: Option<String>,
    /// Variables for the tool only.
    pub environment: Vec<(String, String)>,
}

pub fn write(path: &Path, start: &StartFile) -> io::Result<()> {
    let text = serde_json::to_vec(start)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(&text)
}

/// Reads and removes the file, also when its content cannot be read.
pub fn take(path: &Path) -> io::Result<StartFile> {
    let text = fs::read(path)?;
    fs::remove_file(path)?;
    // Not serde's message: it can quote what the file says.
    serde_json::from_slice(&text).map_err(|_| io::ErrorKind::InvalidData.into())
}
