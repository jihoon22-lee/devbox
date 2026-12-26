//! The daemon's end of the connection to a tool host.
//!
//! Reading and writing have a task each, so that neither waits for the other.

use crate::wire::{
    Entry, FromHost, MAX_BODY, PROTOCOL, RefuseReason, ToHost, WireError, read_frame, write_frame,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::io::{Error, ErrorKind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf, UCred};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::timeout;

const HELLO_WAIT: Duration = Duration::from_secs(5);
/// Entries held for the daemon. When they are full, the socket is not read.
const UNREAD: usize = 256;
const MAX_QUEUED: usize = 32 * 1024 * 1024;
/// What a queued message costs beside its body, so that empty ones are bounded too. So 31 messages
/// of 1 MiB fit, not 32.
const QUEUED_EXTRA: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTarget {
    pub socket: PathBuf,
    pub task: String,
    pub generation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub host_pid: u32,
    pub first_seq: u64,
    pub next_seq: u64,
    pub last_write: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub seq: u64,
    pub at_ms: i64,
    pub entry: Entry,
    pub body: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("no host listens")]
    Absent,
    #[error("the socket belongs to another user")]
    Foreign,
    #[error("the host refused the connection (protocol {protocol}, {reason:?})")]
    Refused { protocol: u32, reason: RefuseReason },
    #[error(transparent)]
    Wire(#[from] WireError),
}

#[derive(Default)]
struct Shared {
    closed: AtomicBool,
    unknown: AtomicBool,
    queued: AtomicUsize,
}

pub struct HostClient {
    entries: mpsc::Receiver<Received>,
    queue: mpsc::UnboundedSender<(ToHost, Vec<u8>)>,
    shared: Arc<Shared>,
    /// Dropping the client stops both tasks. A writer that is already running may still finish its
    /// piece: a write whose result never arrives is settled by `last_write` of the next `Hello`.
    _tasks: JoinSet<()>,
}

pub fn own_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Both ends ask this before they say anything.
pub(crate) fn peer_is(stream: &UnixStream, uid: u32) -> bool {
    stream.peer_cred().is_ok_and(|peer| same_user(&peer, uid))
}

pub(crate) fn same_user(peer: &UCred, uid: u32) -> bool {
    peer.uid() == uid
}

impl HostClient {
    pub async fn connect(target: &HostTarget, after: u64) -> Result<(Self, Hello), ConnectError> {
        connect_as(target, after, own_uid()).await
    }

    /// `None` once the connection is gone. Safe to cancel.
    pub async fn next(&mut self) -> Option<Received> {
        self.entries.recv().await
    }

    /// Snapshot of records already queued for this client. None once
    /// disconnected and drained, like next().
    pub fn queued(&self) -> Option<usize> {
        let closed = self.entries.is_closed();
        let count = self.entries.len();
        (!closed || count != 0).then_some(count)
    }

    /// A worker may outlive this connection. Neither retaining this check
    /// nor calling it keeps the client or its writer open.
    pub fn connected(&self) -> impl Fn() -> bool + Clone + Send + use<> {
        let shared = self.shared.clone();
        let client = self.queue.downgrade();
        move || client.strong_count() != 0 && !shared.closed.load(Ordering::SeqCst)
    }

    /// Queues the message. `Ok` does not say that the host got it: the next Hello does.
    pub fn send(&self, message: ToHost, body: Vec<u8>) -> Result<(), WireError> {
        if self.shared.closed.load(Ordering::SeqCst) {
            return Err(gone());
        }
        if body.len() > MAX_BODY {
            return Err(WireError::TooLarge);
        }
        let cost = body.len() + QUEUED_EXTRA;
        self.shared
            .queued
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |queued| {
                Some(queued + cost).filter(|total| *total <= MAX_QUEUED)
            })
            .map_err(|_| WireError::TooLarge)?;
        self.queue.send((message, body)).map_err(|_| gone())
    }

    /// The connection was dropped because of an entry this build cannot read.
    pub fn unknown(&self) -> bool {
        self.shared.unknown.load(Ordering::SeqCst)
    }
}

fn gone() -> WireError {
    Error::from(ErrorKind::BrokenPipe).into()
}

pub(crate) async fn connect_as(
    target: &HostTarget,
    after: u64,
    uid: u32,
) -> Result<(HostClient, Hello), ConnectError> {
    let mut stream =
        UnixStream::connect(&target.socket)
            .await
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound | ErrorKind::ConnectionRefused => ConnectError::Absent,
                _ => ConnectError::Wire(error.into()),
            })?;
    if !peer_is(&stream, uid) {
        return Err(ConnectError::Foreign);
    }
    let hello = timeout(HELLO_WAIT, greet(&mut stream, target, after))
        .await
        .map_err(|_| WireError::Truncated)??;

    let (read, write) = stream.into_split();
    let shared = Arc::new(Shared::default());
    let (queue, queued) = mpsc::unbounded_channel();
    let (received, entries) = mpsc::channel(UNREAD);
    let mut tasks = JoinSet::new();
    let writer = tasks.spawn(write_queued(write, queued, shared.clone()));
    tasks.spawn(read_entries(read, received, shared.clone(), writer));
    let client = HostClient {
        entries,
        queue,
        shared,
        _tasks: tasks,
    };
    Ok((client, hello))
}

async fn greet(
    stream: &mut UnixStream,
    target: &HostTarget,
    after: u64,
) -> Result<Hello, ConnectError> {
    let hello = ToHost::Hello {
        protocol: PROTOCOL,
        task: target.task.clone(),
        generation: target.generation,
        after,
    };
    write_frame(stream, &hello, &[]).await?;
    let Some((reply, _)) = read_frame::<FromHost>(stream).await? else {
        return Err(WireError::Truncated.into());
    };
    match reply {
        FromHost::Hello {
            protocol,
            task,
            generation,
            host_pid,
            first_seq,
            next_seq,
            last_write,
        } => {
            let reason = if protocol != PROTOCOL {
                RefuseReason::Protocol
            } else if task != target.task || generation != target.generation {
                RefuseReason::Target
            } else {
                return Ok(Hello {
                    host_pid,
                    first_seq,
                    next_seq,
                    last_write,
                });
            };
            Err(ConnectError::Refused { protocol, reason })
        }
        FromHost::Refused { protocol, reason } => Err(ConnectError::Refused { protocol, reason }),
        FromHost::Entry { .. } => Err(WireError::Header.into()),
    }
}

async fn read_entries(
    mut read: OwnedReadHalf,
    received: mpsc::Sender<Received>,
    shared: Arc<Shared>,
    writer: AbortHandle,
) {
    // Room first, so that a full channel leaves the rest in the socket.
    while let Ok(room) = received.reserve().await {
        let Ok(Some((header, body))) = read_frame::<Box<RawValue>>(&mut read).await else {
            break;
        };
        match serde_json::from_str::<FromHost>(header.get()) {
            Ok(FromHost::Entry { seq, at_ms, entry }) => room.send(Received {
                seq,
                at_ms,
                entry,
                body,
            }),
            Ok(_) => break,
            Err(_) => {
                if is_entry(header.get()) {
                    shared.unknown.store(true, Ordering::SeqCst);
                }
                break;
            }
        }
    }
    // Set before `received` drops, so that whoever sees `next()` end also sees these.
    shared.closed.store(true, Ordering::SeqCst);
    writer.abort();
}

/// Whether a header that did not parse is an entry, which a newer host may have added to.
fn is_entry(header: &str) -> bool {
    #[derive(Deserialize)]
    struct Probe {
        r#type: String,
        #[serde(rename = "entry")]
        _entry: Kind,
    }
    #[derive(Deserialize)]
    struct Kind {
        #[serde(rename = "kind")]
        _kind: String,
    }
    serde_json::from_str::<Probe>(header).is_ok_and(|probe| probe.r#type == "entry")
}

async fn write_queued(
    mut write: OwnedWriteHalf,
    mut queued: mpsc::UnboundedReceiver<(ToHost, Vec<u8>)>,
    shared: Arc<Shared>,
) {
    while let Some((message, body)) = queued.recv().await {
        if write_frame(&mut write, &message, &body).await.is_err() {
            break;
        }
        shared
            .queued
            .fetch_sub(body.len() + QUEUED_EXTRA, Ordering::SeqCst);
    }
    // The reader goes on: what the host sent before it stopped taking is still wanted.
    shared.closed.store(true, Ordering::SeqCst);
}
