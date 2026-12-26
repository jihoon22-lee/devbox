//! One task owns everything a host knows: what was said, the writes and the one connection.

use crate::host::asks::{self, Asks};
use crate::host::buffer::{Buffer, MAX_BODIES};
use crate::host::check::Pending;
use crate::host::conn::{Conn, Greeting, refuse};
use crate::host::start::StartFile;
use crate::host::tool::{self, Job, Piece, Proc};
use crate::wire::{Entry, FromHost, PROTOCOL, RefuseReason, Stream, ToHost};
use rustix::process::{Signal, test_kill_process_group};
use std::collections::VecDeque;
use std::future::pending;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until};

/// How long pipes are read after their process has ended while something else holds them.
const DRAIN: Duration = Duration::from_secs(2);
const TERM_WAIT: Duration = Duration::from_secs(2);
/// Writes accepted and not yet done. At the limit the socket is not read.
const MAX_WRITES: usize = 256;

pub enum Stop {
    Terminate,
    /// Tests only: the process that started this host is gone.
    OwnerGone,
}

#[derive(Default)]
struct Writes {
    queue: VecDeque<Job>,
    /// The writes and bytes in `queue` and `busy`.
    count: usize,
    bytes: usize,
    /// The job the writer has: the number and size of a write, `None` for a close.
    busy: Option<Option<(u64, usize)>>,
    writer: Option<Writer>,
}

struct Writer {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Option<(u64, bool)>>,
    _task: JoinSet<()>,
}

impl Writes {
    fn full(&self) -> bool {
        self.count >= MAX_WRITES || self.bytes >= MAX_BODIES
    }

    fn accept(&mut self, id: u64, body: Vec<u8>) {
        self.count += 1;
        self.bytes += body.len();
        self.queue.push_back(Job::Write { id, body });
    }

    /// Hands the writer its next job.
    fn pump(&mut self) {
        let Some(writer) = &self.writer else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        if let Some(job) = self.queue.pop_front() {
            let busy = match &job {
                Job::Write { id, body } => Some((*id, body.len())),
                Job::Close => None,
            };
            // Room for one, and it has none.
            if writer.jobs.try_send(job).is_ok() {
                self.busy = Some(busy);
            }
        }
    }

    /// The answer to the job that was out: the entry it makes.
    fn done(&mut self, result: Option<(u64, bool)>) -> Option<Entry> {
        if let Some(Some((_, len))) = self.busy.take() {
            self.count -= 1;
            self.bytes -= len;
        }
        result.map(|(id, written)| match written {
            true => Entry::Wrote { id },
            false => Entry::WriteFailed { id },
        })
    }

    /// Stops writing. Every write without a result gets one.
    fn settle(&mut self) -> Vec<Entry> {
        let mut entries = Vec::new();
        if let Some(mut writer) = self.writer.take() {
            while let Ok(result) = writer.done.try_recv() {
                entries.extend(self.done(result));
            }
        }
        if let Some(Some((id, _))) = self.busy.take() {
            entries.push(Entry::WriteFailed { id });
        }
        for job in self.queue.drain(..) {
            if let Job::Write { id, .. } = job {
                entries.push(Entry::WriteFailed { id });
            }
        }
        (self.count, self.bytes) = (0, 0);
        entries
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Preparing,
    Running,
    Ended,
}

struct Host<'a> {
    start: &'a StartFile,
    task: &'a str,
    generation: u32,
    buffer: Buffer,
    conn: Option<Conn>,
    asks: Option<Asks>,
    writes: Writes,
    last_write: u64,
    phase: Phase,
    proc: Option<Proc>,
    checking: Option<Pending>,
    prepared: bool,
    /// Asked to close or terminate while preparing: the tool is not started.
    cancelled: bool,
    end: Option<u64>,
}

enum Event {
    Stop(Stop),
    Greeting(Greeting),
    Ask(asks::Event),
    Written(Option<(u64, bool)>),
    Message(Option<(ToHost, Vec<u8>)>),
    Room(Option<mpsc::OwnedPermit<(FromHost, Vec<u8>)>>),
    Exited(Option<ExitStatus>),
    Output(Option<(Stream, Vec<Piece>)>),
    Cut,
    Checked(Result<(), String>),
}

fn now_ms() -> i64 {
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    at.map_or(0, |since| since.as_millis() as i64)
}

/// Runs until the daemon has confirmed the end, or until told to stop.
pub async fn serve(
    start: &StartFile,
    task: &str,
    generation: u32,
    greetings: mpsc::Receiver<Greeting>,
    stop: mpsc::Receiver<Stop>,
) {
    serve_with_buffer(start, task, generation, greetings, stop, Buffer::default()).await;
}

pub(super) async fn serve_with_buffer(
    start: &StartFile,
    task: &str,
    generation: u32,
    mut greetings: mpsc::Receiver<Greeting>,
    mut stop: mpsc::Receiver<Stop>,
    buffer: Buffer,
) {
    let mut host = Host {
        start,
        task,
        generation,
        buffer,
        conn: None,
        asks: None,
        writes: Writes::default(),
        last_write: 0,
        phase: Phase::Preparing,
        proc: None,
        checking: start
            .check
            .as_ref()
            .map(|check| Pending::begin(check.clone(), start.folder.clone())),
        prepared: false,
        cancelled: false,
        end: None,
    };
    if host.checking.is_none() {
        host.begin();
    }
    loop {
        if host.end.is_some_and(|end| host.buffer.acked() >= end) {
            if let Some(conn) = host.conn.take() {
                conn.close().await;
            }
            return;
        }
        match &host.conn {
            None => host.buffer.evict(u64::MAX),
            // Its confirmations wait behind the writes: what it was given holds nothing up.
            Some(conn) if host.writes.full() => host.buffer.evict(conn.sent),
            Some(_) => {}
        }
        host.writes.pump();
        match host.next_event(&mut greetings, &mut stop).await {
            Event::Stop(Stop::Terminate) => return host.terminate().await,
            Event::Stop(Stop::OwnerGone) => {
                if let Some(proc) = &host.proc {
                    proc.signal(Signal::KILL);
                }
                return;
            }
            event => host.on(event),
        }
    }
}

impl Host<'_> {
    async fn next_event(
        &mut self,
        greetings: &mut mpsc::Receiver<Greeting>,
        stop: &mut mpsc::Receiver<Stop>,
    ) -> Event {
        // While somebody is there to confirm, a full buffer leaves the output in the pipes.
        let paused = self.conn.is_some() && self.buffer.full();
        if let Some(proc) = &mut self.proc {
            // Counted from the end of the process, whether or not the daemon keeps up: a leftover
            // that floods would otherwise start the time again with every confirmation.
            if proc.exit.is_some() && !proc.is_cut() {
                proc.cut_at.get_or_insert_with(|| Instant::now() + DRAIN);
            }
        }
        let unsent = self
            .conn
            .as_ref()
            .filter(|conn| self.buffer.after(conn.sent).is_some());
        let room = unsent.map(|conn| conn.outgoing.clone());
        let taking = !self.writes.full();
        let incoming = self.conn.as_mut().map(|conn| &mut conn.incoming);
        let done = self.writes.writer.as_mut().map(|writer| &mut writer.done);
        let (child, output, cut_at) = match &mut self.proc {
            Some(proc) => (
                proc.exit.is_none().then_some(&mut proc.child),
                (!paused && !proc.output_closed).then_some(&mut proc.output),
                proc.cut_at,
            ),
            None => (None, None, None),
        };
        tokio::select! {
            biased;
            Some(stop) = stop.recv() => Event::Stop(stop),
            Some(greeting) = greetings.recv() => Event::Greeting(greeting),
            result = async {
                if let Some(done) = done
                    && let Some(result) = done.recv().await
                {
                    return result;
                }
                pending().await
            } => Event::Written(result),
            message = async {
                match incoming {
                    Some(incoming) if taking => incoming.recv().await,
                    _ => pending().await,
                }
            } => Event::Message(message),
            result = async {
                match &mut self.checking {
                    Some(check) => check.finished().await,
                    None => pending().await,
                }
            } => Event::Checked(result),
            permit = async {
                match room {
                    Some(room) => room.reserve_owned().await.ok(),
                    None => pending().await,
                }
            } => Event::Room(permit),
            // Asked records cannot be evicted, even if the call has since been cancelled.
            event = asks::next(&mut self.asks), if !self.buffer.full() => Event::Ask(event),
            status = async {
                match child {
                    Some(child) => child.wait().await.ok(),
                    None => pending().await,
                }
            } => Event::Exited(status),
            pieces = async {
                match output {
                    Some(output) => output.recv().await,
                    None => pending().await,
                }
            } => Event::Output(pieces),
            () = async {
                match cut_at {
                    Some(at) => sleep_until(at).await,
                    None => pending().await,
                }
            } => Event::Cut,
        }
    }

    fn on(&mut self, event: Event) {
        match event {
            Event::Stop(_) => {}
            Event::Greeting(greeting) => self.greet(greeting),
            Event::Ask(event) => {
                if let Some(asks) = &mut self.asks {
                    asks.take(event, &mut self.buffer, now_ms());
                }
            }
            Event::Written(result) => {
                if let Some(entry) = self.writes.done(result) {
                    self.push(entry, Vec::new());
                }
            }
            Event::Message(Some((message, body))) => self.take(message, body),
            Event::Message(None) | Event::Room(None) => self.conn = None,
            Event::Room(Some(permit)) => {
                let Some(conn) = &mut self.conn else {
                    return;
                };
                if let Some(item) = self.buffer.after(conn.sent) {
                    let header = FromHost::Entry {
                        seq: item.seq,
                        at_ms: item.at_ms,
                        entry: item.entry.clone(),
                    };
                    permit.send((header, item.body.clone()));
                    conn.sent = item.seq;
                }
            }
            Event::Exited(status) => {
                if let Some(proc) = &mut self.proc {
                    proc.exit = Some(status);
                }
                self.finish_process();
            }
            Event::Output(Some((stream, pieces))) => self.say(stream, pieces),
            Event::Output(None) => {
                if let Some(proc) = &mut self.proc {
                    proc.output_closed = true;
                }
                self.finish_process();
            }
            Event::Checked(result) => {
                self.checking = None;
                match result {
                    Ok(()) if !self.cancelled => self.begin(),
                    Ok(()) => self.finish(None, None),
                    Err(text) => {
                        self.push(Entry::Err, text.into_bytes());
                        self.finish(None, None);
                    }
                }
            }
            Event::Cut => {
                if let Some(proc) = &mut self.proc {
                    proc.cut();
                }
            }
        }
    }

    fn push(&mut self, entry: Entry, body: Vec<u8>) -> u64 {
        self.buffer.push(now_ms(), entry, body)
    }

    fn say(&mut self, stream: Stream, pieces: Vec<Piece>) {
        for piece in pieces {
            match piece {
                Piece::Line(line) => {
                    let entry = match (self.phase, stream) {
                        (Phase::Preparing, _) => Entry::Prep,
                        (_, Stream::Out) => Entry::Out,
                        (_, Stream::Err) => Entry::Err,
                    };
                    self.push(entry, line);
                }
                Piece::TooLong(bytes) => {
                    self.push(Entry::TooLong { stream, bytes }, Vec::new());
                }
            }
        }
    }

    fn begin(&mut self) {
        if self.prepared || self.start.prepare.is_empty() {
            return self.begin_tool();
        }
        match tool::prepare(self.start) {
            Ok(proc) => self.proc = Some(proc),
            Err(error) => {
                self.push(Entry::Prep, tool::start_failure(self.start, &error));
                let failed = Entry::PrepEnd {
                    code: None,
                    signal: None,
                };
                self.push(failed, Vec::new());
                self.finish(None, None);
            }
        }
    }

    fn begin_tool(&mut self) {
        let (proc, stdin, asks) = match asks::start_tool(self.start) {
            Ok(started) => started,
            Err(error) => {
                self.push(Entry::Err, tool::start_failure(self.start, &error));
                return self.finish(None, None);
            }
        };
        self.asks = asks;
        self.phase = Phase::Running;
        self.push(
            Entry::Started {
                pid: proc.group.as_raw_nonzero().get() as u32,
            },
            Vec::new(),
        );
        self.proc = Some(proc);
        let (jobs, queued) = mpsc::channel(1);
        let (answers, done) = mpsc::channel(1);
        let mut task = JoinSet::new();
        task.spawn(tool::write_jobs(stdin, queued, answers));
        self.writes.writer = Some(Writer {
            jobs,
            done,
            _task: task,
        });
    }

    /// Moves on once a process has ended and its pipes are read.
    fn finish_process(&mut self) {
        let over = |proc: &mut Proc| proc.exit.is_some() && proc.output_closed;
        let Some(proc) = self.proc.take_if(|proc| over(proc)) else {
            return;
        };
        // Neither when the system could not say: that is no success.
        let status = proc.exit.flatten();
        let code = status.and_then(|status| status.code());
        let signal = status.and_then(|status| status.signal());
        if self.phase == Phase::Running {
            return self.finish(code, signal);
        }
        self.push(Entry::PrepEnd { code, signal }, Vec::new());
        if code == Some(0) && !self.cancelled {
            self.prepared = true;
            if let Some(check) = &self.start.check {
                self.checking = Some(Pending::begin(check.clone(), self.start.folder.clone()));
            } else {
                self.begin_tool();
            }
        } else {
            self.finish(None, None);
        }
    }

    fn finish(&mut self, code: Option<i32>, signal: Option<i32>) {
        self.phase = Phase::Ended;
        if let Some(asks) = self.asks.take() {
            asks.finish(&mut self.buffer, now_ms());
        }
        for entry in self.writes.settle() {
            self.push(entry, Vec::new());
        }
        self.end = Some(self.push(Entry::End { code, signal }, Vec::new()));
    }

    fn greet(&mut self, greeting: Greeting) {
        let reason = if greeting.protocol != PROTOCOL {
            Some(RefuseReason::Protocol)
        } else if greeting.task != self.task
            || greeting.generation != self.generation
            || greeting.after >= self.buffer.next_seq()
        {
            Some(RefuseReason::Target)
        } else {
            None
        };
        if let Some(reason) = reason {
            return refuse(greeting.stream, reason);
        }
        // The old connection goes first: what it has not handed over must not count below.
        self.conn = None;
        self.buffer.ack(greeting.after);
        let mut conn = Conn::open(greeting.stream);
        let first_seq = self.buffer.first_seq();
        let hello = FromHost::Hello {
            protocol: PROTOCOL,
            task: self.task.to_owned(),
            generation: self.generation,
            host_pid: std::process::id(),
            first_seq,
            next_seq: self.buffer.next_seq(),
            last_write: self.last_write,
        };
        // A new channel has room for both.
        let _ = conn.outgoing.try_send((hello, Vec::new()));
        conn.sent = greeting.after;
        if greeting.after + 1 < first_seq {
            let lost = FromHost::Entry {
                seq: first_seq - 1,
                at_ms: now_ms(),
                entry: Entry::Lost {
                    from: greeting.after + 1,
                    to: first_seq - 1,
                },
            };
            let _ = conn.outgoing.try_send((lost, Vec::new()));
            conn.sent = first_seq - 1;
        }
        self.conn = Some(conn);
    }

    fn take(&mut self, message: ToHost, body: Vec<u8>) {
        match message {
            // One greeting for one connection.
            ToHost::Hello { .. } => self.conn = None,
            ToHost::Write { id } => {
                if self.end.is_none() && id > self.last_write {
                    self.last_write = id;
                    self.writes.accept(id, body);
                }
            }
            ToHost::Answer { call, error } => {
                if let Some(asks) = &mut self.asks {
                    asks.answer(&call, error, body);
                }
            }
            ToHost::Ack { seq } => self.buffer.ack(seq),
            ToHost::CloseInput => match self.phase {
                Phase::Preparing => self.cancel(),
                Phase::Running => self.writes.queue.push_back(Job::Close),
                Phase::Ended => {}
            },
            ToHost::Terminate => match self.phase {
                Phase::Preparing => self.cancel(),
                Phase::Running => {
                    if let Some(proc) = &self.proc {
                        proc.signal(Signal::TERM);
                    }
                }
                Phase::Ended => {}
            },
        }
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        if self.checking.take().is_some() {
            return self.finish(None, None);
        }
        if let Some(proc) = &self.proc {
            proc.signal(Signal::TERM);
        }
    }

    /// The host itself was told to end: the group gets a moment and then no choice.
    async fn terminate(mut self) {
        let Some(proc) = &mut self.proc else {
            return;
        };
        proc.signal(Signal::TERM);
        let deadline = Instant::now() + TERM_WAIT;
        loop {
            // A process that has ended counts as part of its group until it is reaped.
            let _ = proc.child.try_wait();
            if test_kill_process_group(proc.group).is_err() {
                return;
            }
            if Instant::now() >= deadline {
                return proc.signal(Signal::KILL);
            }
            sleep(Duration::from_millis(20)).await;
        }
    }
}
