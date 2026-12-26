//! What the daemon tells a host to run. It goes through a file because it can hold secrets, and
//! the host removes that file as soon as it has read it.

use crate::delegate::ServerParent;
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
    pub tool: ToolCommand,
    /// `PATH` for the tool only. `None` leaves the inherited one.
    pub path: Option<String>,
    /// Variables for the tool only.
    pub environment: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<crate::settings_hash::FolderCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskStart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskStart {
    pub socket: PathBuf,
    pub program: PathBuf,
    pub parent: ServerParent,
    /// Whether another server may take the place of one that left this generation.
    #[serde(default)]
    pub again: bool,
    pub file: Option<AskFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskFile {
    pub path: PathBuf,
    pub text: String,
}

/// How the tool is started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolCommand {
    /// One shell line, as the user wrote it.
    Line(String),
    /// A program and its arguments. No shell reads any of them.
    Program(String, Vec<String>),
}

impl From<String> for ToolCommand {
    fn from(line: String) -> Self {
        Self::Line(line)
    }
}

impl From<&str> for ToolCommand {
    fn from(line: &str) -> Self {
        Self::Line(line.to_owned())
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_written_as_before_and_a_program_is_told_apart() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("start.json");
        let program = ToolCommand::Program("/bin/goose".into(), vec!["$HOME".into()]);
        for (tool, written) in [
            (ToolCommand::from("claude $X"), r#""claude $X""#),
            (program, r#"["/bin/goose",["$HOME"]]"#),
        ] {
            let start = StartFile {
                ask: None,
                check: None,
                protocol: 1,
                socket: "/s".into(),
                folder: "/w".into(),
                prepare: Vec::new(),
                tool,
                path: None,
                environment: Vec::new(),
            };
            write(&path, &start).expect("write");
            let text = fs::read_to_string(&path).expect("read");
            assert!(!text.contains("\"check\""));
            assert!(text.contains(&format!(r#""tool":{written},"#)), "{text}");
            assert_eq!(take(&path).expect("take"), start);
        }
    }
}
