//! Check this attachment's PTY at input FIN, without reading any of tmux's input.
use filedescriptor::FileDescriptor;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{Errno, Result},
    pty::{OpenptFlags, ioctl_tiocgptpeer},
    termios::{LocalModes, SpecialCodeIndex, tcgetattr},
};
use std::{sync::Mutex, time::Duration};

fn peer_empty(master: &Mutex<FileDescriptor>) -> Result<bool> {
    let master = master.lock().map_err(|_| Errno::IO)?;
    let now = Timespec::default();
    // Reopening an abandoned slave can clear a hangup. Check the original master
    // first, ignoring unrelated output even when the stream has zero credit.
    let mut owner = [PollFd::new(&*master, PollFlags::empty())];
    if poll(&mut owner, Some(&now))? != 0 {
        return Err(Errno::IO);
    }
    let flags = OpenptFlags::NOCTTY
        | OpenptFlags::CLOEXEC
        | OpenptFlags::from_bits_retain(libc::O_NONBLOCK as u32);
    let peer = ioctl_tiocgptpeer(&*master, flags)?;
    // Readiness only diagnoses a single remaining byte in the raw tmux PTY.
    // A line-buffered reader can hide an entire partial line from poll.
    let settings = tcgetattr(&peer)?;
    if settings.local_modes.contains(LocalModes::ICANON)
        || settings.special_codes[SpecialCodeIndex::VMIN] > 1
    {
        return Err(Errno::IO);
    }
    let mut reader = [PollFd::new(&peer, PollFlags::IN)];
    let count = poll(&mut reader, Some(&now))?;
    let events = reader[0].revents();
    // The temporary descriptor could have kept the peer alive after tmux exited.
    drop(peer);
    if poll(&mut owner, Some(&now))? != 0 {
        return Err(Errno::IO);
    }
    // ERR, HUP, NVAL, or any unexpected combination cannot prove delivery.
    match count {
        0 if events.is_empty() => Ok(true),
        1 if events == PollFlags::IN => Ok(false),
        _ => Err(Errno::IO),
    }
}

pub(crate) async fn drained(master: &Mutex<FileDescriptor>) -> bool {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut previously_empty = false;
        loop {
            let Ok(empty) = peer_empty(master) else {
                return false;
            };
            // Recheck after a scheduling turn: the last write may still be reaching
            // the line discipline. No slave fd or mutex guard spans this sleep.
            if empty && previously_empty {
                return true;
            }
            previously_empty = empty;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
#[path = "attach_input_tests.rs"]
mod tests;
