//! Ending a host that a conversation does not go on with, and telling whether one is gone.

use super::{Actor, END};
use crate::chat::launch::end_process;
use devbox_harness::{
    client::{ConnectError, Hello, HostClient},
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

pub(super) type Connection = (HostClient, Hello);

impl Actor {
    /// Ends a host that this conversation does not go on with, and only it: its tool gets
    /// SIGTERM. The request can wait behind writes the tool does not read, so a host that stays
    /// is stopped with its scope, or without scopes told to end itself.
    pub(super) async fn end_host(
        &mut self,
        generation: u32,
        connected: Option<Connection>,
    ) -> Ended {
        let target = self.target(generation);
        let connected = match connected {
            Some(connected) => connected,
            None => match HostClient::connect(&target, 0).await {
                Ok(connected) => connected,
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
        let (mut client, hello) = connected;
        tracing::info!(agent = %self.id, generation, "ending a host");
        let _ = client.send(ToHost::Terminate, Vec::new());
        let read = async {
            while let Some(entry) = client.next().await {
                if matches!(entry.entry, Entry::End { .. }) {
                    let _ = client.send(ToHost::Ack { seq: entry.seq }, Vec::new());
                }
            }
        };
        let stop = self.svc.stop.clone();
        tokio::select! {
            _ = stop.cancelled() => return Ended::NotYet,
            _ = timeout(END, read) => {}
        }
        if gone(&target.socket, Duration::ZERO).await {
            return Ended::Yes;
        }
        if self.svc.use_scope {
            if self.svc.stop_scope(&self.id, generation).await.is_err() {
                tracing::warn!(agent = %self.id, generation, "a scope was not stopped");
            }
        } else if let Ok(pid) = i32::try_from(hello.host_pid) {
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
