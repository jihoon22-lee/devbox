//! The host's end of a connection to the daemon.

use crate::client::peer_is;
use crate::wire::{FromHost, PROTOCOL, RefuseReason, ToHost, read_frame, write_frame};
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;

const HELLO_WAIT: Duration = Duration::from_secs(5);
const LAST_WORD_WAIT: Duration = Duration::from_secs(1);

/// A peer that has said `Hello` and has not been answered.
pub struct Greeting {
    pub stream: UnixStream,
    pub protocol: u32,
    pub task: String,
    pub generation: u32,
    pub after: u64,
}

/// `None` closes the connection without an answer. A peer of another user is not even read.
pub async fn admit(mut stream: UnixStream, uid: u32) -> Option<Greeting> {
    if !peer_is(&stream, uid) {
        return None;
    }
    let hello = timeout(HELLO_WAIT, read_frame::<ToHost>(&mut stream)).await;
    let Ok(Ok(Some((hello, _)))) = hello else {
        return None;
    };
    let ToHost::Hello {
        protocol,
        task,
        generation,
        after,
    } = hello
    else {
        return None;
    };
    Some(Greeting {
        stream,
        protocol,
        task,
        generation,
        after,
    })
}

/// Accepts for as long as the host lives. Nobody who is slow to greet holds up the next one.
pub async fn listen(listener: UnixListener, uid: u32, greetings: mpsc::Sender<Greeting>) {
    while !greetings.is_closed() {
        let Ok((stream, _)) = listener.accept().await else {
            // Out of file descriptors, which passes.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let greetings = greetings.clone();
        tokio::spawn(async move {
            if let Some(greeting) = admit(stream, uid).await {
                let _ = greetings.send(greeting).await;
            }
        });
    }
}

pub fn refuse(mut stream: UnixStream, reason: RefuseReason) {
    tokio::spawn(async move {
        let refused = FromHost::Refused {
            protocol: PROTOCOL,
            reason,
        };
        let _ = write_frame(&mut stream, &refused, &[]).await;
    });
}

/// The connection in use. Dropping it stops reading and writing: what has not been taken from
/// `incoming` by then never happens.
pub struct Conn {
    pub incoming: mpsc::Receiver<(ToHost, Vec<u8>)>,
    pub outgoing: mpsc::Sender<(FromHost, Vec<u8>)>,
    /// The number of the last entry handed to `outgoing`.
    pub sent: u64,
    _reader: JoinSet<()>,
    writer: JoinSet<()>,
}

impl Conn {
    pub fn open(stream: UnixStream) -> Self {
        let (mut read, mut write) = stream.into_split();
        let (messages, incoming) = mpsc::channel(1);
        let (outgoing, mut queued) = mpsc::channel::<(FromHost, Vec<u8>)>(4);
        let mut reader = JoinSet::new();
        reader.spawn(async move {
            while let Ok(Some(message)) = read_frame::<ToHost>(&mut read).await {
                if messages.send(message).await.is_err() {
                    break;
                }
            }
        });
        let mut writer = JoinSet::new();
        writer.spawn(async move {
            while let Some((header, body)) = queued.recv().await {
                if write_frame(&mut write, &header, &body).await.is_err() {
                    break;
                }
            }
        });
        Self {
            incoming,
            outgoing,
            sent: 0,
            _reader: reader,
            writer,
        }
    }

    /// Gives what is queued a moment to leave.
    pub async fn close(self) {
        let Self {
            outgoing,
            mut writer,
            ..
        } = self;
        drop(outgoing);
        let _ = timeout(LAST_WORD_WAIT, writer.join_next()).await;
    }
}
