//! What the daemon and a tool host say to each other over the host's socket.
//!
//! The two are different processes and may be different builds: changing any of these messages
//! means raising [`PROTOCOL`].
//!
//! A frame is the header length (u32 LE), the body length (u32 LE), the header as JSON and then
//! the body as raw bytes.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL: u32 = 2;
pub const MAX_HEADER: usize = 64 * 1024;
pub const MAX_BODY: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToHost {
    Hello {
        protocol: u32,
        task: String,
        generation: u32,
        /// The last entry the daemon has stored. It counts as an [`ToHost::Ack`] as well.
        after: u64,
    },
    /// The body is what goes to the tool's standard input, line feed included.
    Write {
        id: u64,
    },
    Ack {
        seq: u64,
    },
    /// The body is the answer text.
    Answer {
        call: String,
        error: bool,
    },
    CloseInput,
    Terminate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromHost {
    Hello {
        protocol: u32,
        task: String,
        generation: u32,
        host_pid: u32,
        first_seq: u64,
        next_seq: u64,
        /// The highest write the host has accepted. A higher one never reaches the tool.
        last_write: u64,
    },
    Refused {
        protocol: u32,
        reason: RefuseReason,
    },
    Entry {
        seq: u64,
        at_ms: i64,
        entry: Entry,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefuseReason {
    /// The host speaks another protocol.
    Protocol,
    /// Another task or generation, or an entry number this host never gave.
    Target,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    /// The body is one line without its line feed. The same for `Err` and `Prep`.
    Out,
    Err,
    /// One line written by a preparation command, or the host's own reason why it could not start
    /// one.
    Prep,
    PrepEnd {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// The tool is running. Its output only comes after this; an `Err` without it says why the tool
    /// could not be started.
    Started {
        pid: u32,
    },
    /// Every accepted write ends in exactly one `Wrote` or `WriteFailed`.
    Wrote {
        id: u64,
    },
    WriteFailed {
        id: u64,
    },
    Lost {
        from: u64,
        to: u64,
    },
    TooLong {
        stream: Stream,
        bytes: u64,
    },
    Asker {
        state: AskerState,
    },
    /// The body is the JSON arguments. The call number lasts for this generation.
    Asked {
        call: String,
        name: String,
    },
    AskOver {
        call: String,
    },
    Told {
        call: String,
    },
    /// Neither a code nor a signal: the tool was not started or, after `Started`, the system could
    /// not say how it ended.
    End {
        code: Option<i32>,
        signal: Option<i32>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskerRefusal {
    Program,
    Parent,
    Input,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskerState {
    Came,
    Left,
    Refused { why: AskerRefusal },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    Out,
    Err,
}

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("host connection failed: {0}")]
    Io(#[from] Error),
    #[error("frame or send queue is over its limit")]
    TooLarge,
    #[error("frame was cut off")]
    Truncated,
    #[error("frame header cannot be read")]
    Header,
}

/// `None` when the stream ends between two frames. Not safe to cancel.
pub async fn read_frame<H: DeserializeOwned>(
    r: &mut (impl AsyncRead + Unpin),
) -> Result<Option<(H, Vec<u8>)>, WireError> {
    let mut lengths = [0; 8];
    let mut have = 0;
    while have < lengths.len() {
        match r.read(&mut lengths[have..]).await? {
            0 if have == 0 => return Ok(None),
            0 => return Err(WireError::Truncated),
            read => have += read,
        }
    }
    let [a, b, c, d, e, f, g, h] = lengths;
    let header_len = u32::from_le_bytes([a, b, c, d]) as usize;
    let body_len = u32::from_le_bytes([e, f, g, h]) as usize;
    // Before anything is allocated for what the other side only claims.
    if header_len > MAX_HEADER || body_len > MAX_BODY {
        return Err(WireError::TooLarge);
    }
    let header = read_part(r, header_len).await?;
    let body = read_part(r, body_len).await?;
    let header = serde_json::from_slice(&header).map_err(|_| WireError::Header)?;
    Ok(Some((header, body)))
}

async fn read_part(r: &mut (impl AsyncRead + Unpin), len: usize) -> Result<Vec<u8>, WireError> {
    let mut part = vec![0; len];
    match r.read_exact(&mut part).await {
        Ok(_) => Ok(part),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Err(WireError::Truncated),
        Err(error) => Err(error.into()),
    }
}

pub async fn write_frame<H: Serialize>(
    w: &mut (impl AsyncWrite + Unpin),
    header: &H,
    body: &[u8],
) -> Result<(), WireError> {
    let header = serde_json::to_vec(header).map_err(|_| WireError::Header)?;
    if header.len() > MAX_HEADER || body.len() > MAX_BODY {
        return Err(WireError::TooLarge);
    }
    let mut start = Vec::with_capacity(8 + header.len());
    start.extend((header.len() as u32).to_le_bytes());
    start.extend((body.len() as u32).to_le_bytes());
    start.extend(header);
    w.write_all(&start).await?;
    w.write_all(body).await?;
    w.flush().await?;
    Ok(())
}
