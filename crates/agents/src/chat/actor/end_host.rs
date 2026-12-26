//! Ending a host that a conversation does not go on with, and telling whether one is gone.

use super::{Actor, After, END, attach::runs, link::process_of};
use crate::{
    chat::{apply::Change, launch::end_process, model::*},
    model::AgentsError,
    service::{Result, now_ms},
};
use devbox_harness::{
    adapter::Input,
    client::{ConnectError, HostClient, own_uid},
    wire::{Entry, RefuseReason, ToHost},
};
use std::path::Path;
use tokio::{
    net::UnixStream,
    time::{Duration, Instant, sleep, sleep_until, timeout},
};

impl Actor {
    /// Ends the tool: a failed start, a reopening, an ending and one that nobody uses.
    pub(super) async fn end_tool(&mut self) -> Result<()> {
        self.end_checked(None, None).await
    }

    pub(super) async fn end_checked(
        &mut self,
        retry: Option<&super::wake::Resume>,
        grant: Option<u32>,
    ) -> Result<()> {
        if !self.inbox.held() && retry.is_none() && self.link.is_none() {
            return Ok(());
        }
        let before = self.process().await;
        self.svc.at(crate::chat::fault::Fault::EndCheck).await;
        if self.inbox.held() {
            self.check_held().await?;
        } else if let Some(retry) = retry {
            self.check_ending(retry.confirmed.as_deref()).await?;
        }
        if let Some(version) = grant {
            self.svc.require_grant(&self.id, version).await?;
        }
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        if link.ending || link.over {
            return Ok(());
        }
        link.open_failed = false;
        link.open_until = None;
        link.ending = true;
        let (generation, host) = (link.generation, link.host);
        if link.adapter.is_none() {
            // Nothing could tell a tool to close: the preparation still runs.
            let _ = link.client.send(ToHost::Terminate, Vec::new());
        }
        if self
            .svc
            .step(&self.id, link, Input::Close, now_ms())
            .is_err()
        {
            self.panicked().await;
            return Ok(());
        }
        self.commit(true).await;
        let stop = self.svc.stop.clone();
        let mut deadline = Instant::now() + END;
        let mut told = false;
        while let Some(link) = &mut self.link {
            let due = link.deadline();
            tokio::select! {
                biased;
                _ = stop.cancelled() => {
                    self.release().await;
                    return Ok(());
                }
                Some(taken) = self.inbox.next(), if link.rests => {
                    self.asked_meanwhile(taken).await;
                }
                _ = sleep_until(deadline) => {
                    if told || !self.was_open(before).await {
                        break;
                    }
                    // It does not end by itself; what its host still says is taken in.
                    tell(host);
                    told = true;
                    deadline = Instant::now() + END;
                }
                () = async {
                    match due {
                        Some(at) => sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.link_due().await,
                entry = link.client.next() => match entry {
                    Some(entry) => self.records(Some(entry)).await,
                    None => break,
                },
            }
        }
        let Some(mut link) = self.link.take() else {
            return Ok(());
        };
        if self.was_open(before).await {
            // Its scope can hold the user's servers: only the host and the tool are ended.
            // A host that was told closes the connection a moment before its socket goes.
            let within = if told { LEAVING } else { END };
            if !told {
                tell(host);
            }
            if !gone(&self.target(generation).socket, within).await {
                self.link = Some(link);
                self.release().await;
                self.unspeakable(generation).await;
                self.watch_gone_then(generation, After::Quiet);
                return Err(AgentsError::OldProcess {}.into());
            }
            if let Ok((chat, _)) = self.row().await {
                self.end_left_tool(chat.record.tool_process).await;
            }
        } else {
            // The host may still be starting.
            if let Err(error) = self.svc.withdraw_start(&self.id, generation).await {
                // What was taken in is stored; the generation is not over.
                self.link = Some(link);
                self.release().await;
                let failure = ChatFailure::Start {
                    text: String::new(),
                };
                self.not_taken_back(generation, failure).await;
                return Err(error);
            }
            if !self.svc.use_scope {
                tell(host);
            }
        }
        link.changes.push(Change::Over {
            at_ms: now_ms(),
            asked: true,
        });
        link.over = true;
        self.link = Some(link);
        self.commit(false).await;
        self.link = None;
        Ok(())
    }

    async fn process(&mut self) -> Option<ChatProcess> {
        self.row().await.ok().map(|(chat, _)| chat.record.process)
    }

    /// Whether the tool of this generation has been open: all but one that was still starting
    /// before the end was asked and has not opened since. What cannot be read counts as open.
    pub(super) async fn was_open(&mut self, before: Option<ChatProcess>) -> bool {
        before != Some(ChatProcess::Starting) || self.process().await != Some(ChatProcess::Starting)
    }

    /// A host of another protocol takes no request. Its own process, the one behind a connection
    /// to its socket, gets SIGTERM if its command line says it is the host of this generation.
    pub(super) async fn signal_host(&mut self, generation: u32) {
        let Ok(stream) = UnixStream::connect(self.target(generation).socket).await else {
            return;
        };
        let Ok(peer) = stream.peer_cred() else {
            return;
        };
        let pid = peer.pid().filter(|_| peer.uid() == own_uid());
        let Some(process) = pid
            .and_then(|pid| u32::try_from(pid).ok())
            .and_then(process_of)
        else {
            return;
        };
        let cmdline = std::fs::read(format!("/proc/{}/cmdline", process.0)).unwrap_or_default();
        if host_of(
            &cmdline,
            self.svc.paths.instance.as_str(),
            &self.id,
            generation,
        ) {
            tracing::info!(agent = %self.id, generation, "ending a host of another protocol");
            tell(Some(process));
        }
    }
}

/// How an attempt to end a host came out.
#[derive(PartialEq, Eq)]
pub(super) enum Ended {
    Yes,
    /// Nothing was there.
    Nobody,
    /// It speaks another protocol and is left alone.
    Unspeakable,
    NotYet,
}

/// A connection, and the host's pid with its start time as read right after its `hello`.
pub(super) type Connection = (HostClient, Option<(i32, u64)>);

/// How long a host whose end was confirmed is given to remove its socket.
const LEAVING: Duration = Duration::from_secs(2);

impl Actor {
    /// Ends a host that this conversation does not go on with, and only it: its tool gets
    /// SIGTERM. The request can wait behind writes the tool does not read, so a host that stays
    /// gets SIGTERM itself and ends its tool's group. Its scope is not stopped: it can hold the
    /// servers the tool started apart.
    pub(super) async fn end_host(
        &mut self,
        generation: u32,
        connected: Option<Connection>,
    ) -> Ended {
        let target = self.target(generation);
        let (mut client, process) = match connected {
            Some(connected) => connected,
            None => match HostClient::connect(&target, 0).await {
                Ok((client, hello)) => (client, process_of(hello.host_pid)),
                Err(ConnectError::Absent) => return Ended::Nobody,
                Err(ConnectError::Refused {
                    reason: RefuseReason::Protocol,
                    ..
                }) => return Ended::Unspeakable,
                // Another task whose id begins the same way.
                Err(ConnectError::Refused { .. }) => return Ended::Nobody,
                Err(_) => return Ended::NotYet,
            },
        };
        tracing::info!(agent = %self.id, generation, "ending a host");
        let _ = client.send(ToHost::Terminate, Vec::new());
        let read = async {
            let mut confirmed = false;
            while let Some(entry) = client.next().await {
                if matches!(entry.entry, Entry::End { .. }) {
                    confirmed = client
                        .send(ToHost::Ack { seq: entry.seq }, Vec::new())
                        .is_ok();
                }
            }
            confirmed
        };
        let stop = self.svc.stop.clone();
        let confirmed = tokio::select! {
            _ = stop.cancelled() => return Ended::NotYet,
            read = timeout(END, read) => read.unwrap_or_default()
        };
        // It leaves on that, and removes its socket a moment after it closed the connection.
        if confirmed {
            gone(&target.socket, LEAVING).await;
            return Ended::Yes;
        }
        if gone(&target.socket, Duration::ZERO).await {
            return Ended::Yes;
        }
        tell(process);
        if gone(&target.socket, END).await {
            Ended::Yes
        } else {
            Ended::NotYet
        }
    }
}

/// SIGTERM to a host's own process, while the pid still names it: it ends its tool's group, and
/// what the tool started apart stays.
pub(super) fn tell(process: Option<(i32, u64)>) {
    if let Some((pid, _)) = process.filter(|process| runs(*process)) {
        end_process(pid);
    }
}

/// Whether the command line, its words ended by NUL, is that of the host of this generation.
fn host_of(cmdline: &[u8], instance: &str, task: &str, generation: u32) -> bool {
    let words: Vec<&[u8]> = cmdline.split(|byte| *byte == 0).collect();
    let has = |wanted: &[&str]| {
        let wanted: Vec<&[u8]> = wanted.iter().map(|word| word.as_bytes()).collect();
        words.windows(wanted.len()).any(|found| found == wanted)
    };
    let generation = generation.to_string();
    has(&["--instance", instance])
        && has(&["agent-host", "--task", task, "--generation", &generation])
}

/// Whether nobody listens on `socket`, at once or within `within`. Nothing is written to it.
pub(in crate::chat) async fn gone(socket: &Path, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    loop {
        let found = UnixStream::connect(socket).await;
        let absent = found.is_err_and(|error| {
            matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            )
        });
        if absent {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn only_the_host_of_this_generation_is_signalled() {
        let line = |words: &[&str]| format!("{}\0", words.join("\0")).into_bytes();
        let host = |instance, task, generation| {
            let words = [
                "devbox",
                "--instance",
                instance,
                "agent-host",
                "--task",
                task,
            ];
            line(&[&words[..], &["--generation", generation]].concat())
        };
        let ours = |found: Vec<u8>| host_of(&found, "test-a", "task", 1);
        assert!(ours(host("test-a", "task", "1")));
        assert!(!ours(host("test-b", "task", "1")));
        assert!(!ours(host("test-a", "task-2", "1")));
        assert!(!ours(host("test-a", "tas", "1")));
        assert!(!ours(host("test-a", "task", "11")));
        let other = [
            "devbox",
            "--instance",
            "test-a",
            "agent",
            "--task",
            "task",
            "--generation",
            "1",
        ];
        assert!(!ours(line(&other)));
        assert!(!ours(Vec::new()));
    }
}
