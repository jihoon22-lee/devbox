//! Ending a host that a conversation does not go on with, and telling whether one is gone.

use super::{Actor, END, attach::runs, link::process_of};
use crate::chat::launch::end_process;
use devbox_harness::{
    client::{ConnectError, HostClient},
    wire::{Entry, RefuseReason, ToHost},
};
use std::path::Path;
use tokio::{
    net::UnixStream,
    time::{Duration, Instant, sleep, timeout},
};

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
        if let Some((pid, _)) = process.filter(|process| runs(*process)) {
            end_process(pid);
        }
        if gone(&target.socket, END).await {
            Ended::Yes
        } else {
            Ended::NotYet
        }
    }
}

/// Whether nobody listens on `socket`, at once or within `within`. Nothing is written to it.
pub(super) async fn gone(socket: &Path, within: Duration) -> bool {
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
