//! The host's optional connection to a delegation server. Only the host
//! loop assigns call numbers and puts records in the daemon's replay buffer.
use super::{
    buffer::Buffer,
    caller::{self, Ours},
    listen_at,
    start::{AskStart, StartFile},
    tool::{self, Proc},
};
use crate::{
    ask_wire::{ASK_PROTOCOL, FromServer, MAX_ASKS, ToServer},
    client::{own_uid, same_user},
    wire::{AskerRefusal, AskerState, Entry, read_frame, write_frame},
};
use std::{
    fs,
    future::pending,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::{UnixListener, UnixStream},
    process::ChildStdin,
    sync::{Semaphore, mpsc, oneshot},
    task::JoinSet,
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(2);
const FULL: &[u8] = b"Too many calls are waiting. Wait for one of them.";

struct Files {
    socket: PathBuf,
    file: Option<PathBuf>,
}

impl Files {
    fn open(start: &AskStart) -> io::Result<(Self, UnixListener)> {
        let listener = listen_at(&start.socket, own_uid())?;
        let mut files = Self {
            socket: start.socket.clone(),
            file: None,
        };
        if let Some(file) = &start.file {
            let mut out = fs::File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file.path)?;
            files.file = Some(file.path.clone());
            out.write_all(file.text.as_bytes())?;
        }
        Ok((files, UnixListener::from_std(listener)?))
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
        if let Some(file) = &self.file {
            let _ = fs::remove_file(file);
        }
    }
}

pub(super) fn start_tool(start: &StartFile) -> io::Result<(Proc, ChildStdin, Option<Asks>)> {
    start_with_stat(start, |stdin| rustix::fs::fstat(stdin))
}

pub(super) fn start_with_stat(
    start: &StartFile,
    stat: impl FnOnce(&ChildStdin) -> rustix::io::Result<rustix::fs::Stat>,
) -> io::Result<(Proc, ChildStdin, Option<Asks>)> {
    let Some(ask) = &start.ask else {
        let (proc, stdin) = tool::tool(start)?;
        return Ok((proc, stdin, None));
    };
    let (files, listener) = Files::open(ask)?;
    let (proc, stdin) = tool::tool(start)?;
    let (send, events) = mpsc::channel(MAX_ASKS + REFUSALS.len());
    let mut tasks = JoinSet::new();
    let files = if let Ok(pipe) = stat(&stdin) {
        let ours = Ours {
            stdin: (pipe.st_dev, pipe.st_ino),
            program: ask.program.clone(),
            parent: ask.parent,
            started: caller::started,
        };
        tasks.spawn(listen(listener, Arc::new(ours), send, ask.again));
        Some(files)
    } else {
        // The tool is running. Leave its lifecycle to the host and retire the endpoint.
        let _ = send.try_send(Event::State(AskerState::Refused {
            why: AskerRefusal::Input,
        }));
        None
    };
    let asks = Asks {
        events,
        _tasks: tasks,
        _files: files,
        connected: false,
        next: 1,
        calls: Vec::new(),
    };
    Ok((proc, stdin, Some(asks)))
}

type Answer = (ToServer, Vec<u8>);
type Reply = mpsc::OwnedPermit<Answer>;

pub(super) enum Event {
    State(AskerState),
    Call {
        id: u64,
        name: String,
        body: Vec<u8>,
        reply: Reply,
        checked: oneshot::Sender<()>,
    },
    Told(u64),
    Cancel(u64),
}

struct Call {
    id: u64,
    call: String,
    // None once sent. Keep the number until Told or Cancel.
    reply: Option<Reply>,
}

pub(super) struct Asks {
    events: mpsc::Receiver<Event>,
    _tasks: JoinSet<()>,
    _files: Option<Files>,
    connected: bool,
    next: u64,
    calls: Vec<Call>,
}

pub(super) async fn next(asks: &mut Option<Asks>) -> Event {
    if let Some(asks) = asks
        && let Some(event) = asks.events.recv().await
    {
        return event;
    }
    pending().await
}

impl Asks {
    pub(super) fn answer(&mut self, number: &str, error: bool, body: Vec<u8>) {
        if let Some(call) = self.calls.iter_mut().find(|c| c.call == number)
            && let Some(reply) = call.reply.take()
        {
            reply.send((ToServer::Answer { id: call.id, error }, body));
        }
    }

    pub(super) fn take(&mut self, event: Event, buffer: &mut Buffer, at: i64) {
        let entry = match event {
            Event::State(state) => {
                match state {
                    AskerState::Refused { .. } => {}
                    AskerState::Came => self.connected = true,
                    AskerState::Left => {
                        self.connected = false;
                        for Call { call, .. } in self.calls.drain(..) {
                            buffer.push(at, Entry::AskOver { call }, vec![]);
                        }
                    }
                }
                Entry::Asker { state }
            }
            Event::Call {
                id,
                name,
                body,
                reply,
                checked,
            } => {
                // Dropping checked ends this exchange. Left settles the original calls.
                if self.calls.iter().any(|call| call.id == id) {
                    return;
                }
                let _ = checked.send(());
                if self.calls.len() >= MAX_ASKS {
                    reply.send((ToServer::Answer { id, error: true }, FULL.to_vec()));
                    return;
                }
                let call = self.next.to_string();
                self.next += 1;
                self.calls.push(Call {
                    id,
                    call: call.clone(),
                    reply: Some(reply),
                });
                buffer.push(at, Entry::Asked { call, name }, body);
                return;
            }
            Event::Told(id) | Event::Cancel(id) => {
                let Some(index) = self.calls.iter().position(|c| c.id == id) else {
                    return;
                };
                if matches!(event, Event::Told(_)) {
                    if self.calls[index].reply.is_some() {
                        return;
                    }
                    Entry::Told {
                        call: self.calls.remove(index).call,
                    }
                } else {
                    Entry::AskOver {
                        call: self.calls.remove(index).call,
                    }
                }
            }
        };
        buffer.push(at, entry, vec![]);
    }

    pub(super) fn finish(mut self, buffer: &mut Buffer, at: i64) {
        self.events.close();
        while let Ok(event) = self.events.try_recv() {
            self.take(event, buffer, at);
        }
        if self.connected {
            self.take(Event::State(AskerState::Left), buffer, at);
        }
    }
}

const REFUSALS: [AskerRefusal; 4] = [
    AskerRefusal::Program,
    AskerRefusal::Parent,
    AskerRefusal::Input,
    AskerRefusal::Version,
];

type Refusals = Arc<Mutex<Vec<(AskerRefusal, mpsc::OwnedPermit<Event>)>>>;

async fn listen(listener: UnixListener, ours: Arc<Ours>, send: mpsc::Sender<Event>, again: bool) {
    // One reserved slot per reason for the entire generation. Even a full
    // replay queue cannot keep a refused socket open.
    let mut slots = Vec::new();
    for why in REFUSALS {
        let Ok(slot) = send.clone().try_reserve_owned() else {
            return;
        };
        slots.push((why, slot));
    }
    let refused = Arc::new(Mutex::new(slots));
    let one = Arc::new(Semaphore::new(1));
    let mut peers = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = peers.join_next() => {}
            accepted = listener.accept() => {
                let Ok((socket, _)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                peers.spawn(serve(socket, ours.clone(), send.clone(), one.clone(), refused.clone(), again));
            }
        }
    }
}

async fn serve(
    mut socket: UnixStream,
    ours: Arc<Ours>,
    send: mpsc::Sender<Event>,
    one: Arc<Semaphore>,
    refused: Refusals,
    again: bool,
) {
    let Ok(peer) = socket.peer_cred() else { return };
    if !same_user(&peer, own_uid()) {
        return;
    }
    let hello = timeout(WAIT, read_frame::<FromServer>(&mut socket)).await;
    let Ok(Ok(Some((FromServer::Hello { protocol, input }, _)))) = hello else {
        return;
    };
    let proof = if protocol != ASK_PROTOCOL {
        Err(AskerRefusal::Version)
    } else {
        caller::prove(&peer, &input, &ours)
    };
    if let Err(why) = proof {
        if let Ok(mut slots) = refused.lock()
            && let Some(at) = slots.iter().position(|(reason, _)| *reason == why)
        {
            slots
                .swap_remove(at)
                .1
                .send(Event::State(AskerState::Refused { why }));
        }
        let _ = write_frame(&mut socket, &ToServer::Closed, &[]).await;
        return;
    }
    // Hold the place through Left: no frame of this server can follow
    // the next Came, even if the new server starts at the same id.
    let Ok(Ok(_place)) = timeout(WAIT, one.acquire()).await else {
        let _ = write_frame(&mut socket, &ToServer::Closed, &[]).await;
        return;
    };
    if write_frame(&mut socket, &ToServer::Welcome, &[])
        .await
        .is_err()
    {
        return;
    }
    // Codex starts another server for an inner agent. Neither a waiter
    // nor a later connection may inherit the first server's place.
    if !again {
        one.close();
    }
    if send.send(Event::State(AskerState::Came)).await.is_err() {
        return;
    }
    exchange(socket, &send).await;
    let _ = send.send(Event::State(AskerState::Left)).await;
}

async fn exchange(socket: UnixStream, send: &mpsc::Sender<Event>) {
    let (mut read, mut write) = socket.into_split();
    // One slot per outstanding call plus one for refusing the next one.
    // The host loop never has to wait for the server to read an answer.
    let (replies, mut answers) = mpsc::channel::<Answer>(MAX_ASKS + 1);
    let reader = async {
        while let Ok(Some((header, body))) = read_frame::<FromServer>(&mut read).await {
            let event = match header {
                FromServer::Hello { .. } => break,
                FromServer::Call { id, name } => {
                    let Ok(reply) = replies.clone().reserve_owned().await else {
                        break;
                    };
                    let (checked, decision) = oneshot::channel();
                    let call = Event::Call {
                        id,
                        name,
                        body,
                        reply,
                        checked,
                    };
                    if send.send(call).await.is_err() || decision.await.is_err() {
                        break;
                    }
                    continue;
                }
                FromServer::Told { id } => Event::Told(id),
                FromServer::Cancel { id } => Event::Cancel(id),
            };
            if send.send(event).await.is_err() {
                break;
            }
        }
    };
    let writer = async {
        while let Some((reply, body)) = answers.recv().await {
            if write_frame(&mut write, &reply, &body).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        _ = reader => {}
        _ = writer => {}
    }
}

#[tokio::test]
async fn the_file_goes_with_the_host() {
    use crate::{delegate::ServerParent, host::start::AskFile};
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("private runtime");
    let socket = dir.path().join("host/test.ask");
    let path = socket.with_extension("js");
    let ask = AskStart {
        program: "fixture".into(),
        parent: ServerParent::Tool,
        again: true,
        socket: socket.clone(),
        file: Some(AskFile {
            path: path.clone(),
            text: "private extension".into(),
        }),
    };
    let host = Files::open(&ask).expect("open");
    assert_eq!(
        fs::read_to_string(&path).expect("extension"),
        "private extension"
    );
    assert_eq!(
        fs::metadata(&path).expect("mode").permissions().mode() & 0o777,
        0o600
    );
    drop(host);
    assert!(!path.exists() && !socket.exists());
    fs::write(&path, "other").expect("foreign file");
    assert!(Files::open(&ask).is_err());
    assert_eq!(fs::read_to_string(&path).expect("foreign file"), "other");
    assert!(!socket.exists());
}
