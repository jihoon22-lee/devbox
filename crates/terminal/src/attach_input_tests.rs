use super::drained;
use filedescriptor::FileDescriptor;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
use std::{os::fd::OwnedFd, sync::Mutex, time::Duration};

fn pair(minimum: Option<u8>) -> (Mutex<FileDescriptor>, OwnedFd) {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = openpt(flags).expect("private PTY");
    unlockpt(&master).expect("unlock");
    let flags = flags | OpenptFlags::from_bits_retain(libc::O_NONBLOCK as u32);
    let peer = ioctl_tiocgptpeer(&master, flags).expect("fixture reader");
    if let Some(minimum) = minimum {
        let mut settings = tcgetattr(&peer).expect("terminal settings");
        settings.make_raw();
        settings.special_codes[SpecialCodeIndex::VMIN] = minimum;
        settings.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(&peer, OptionalActions::Now, &settings).expect("reader settings");
    }
    (Mutex::new(FileDescriptor::new(master)), peer)
}

fn pty() -> (Mutex<FileDescriptor>, OwnedFd) {
    let (master, peer) = pair(Some(1));
    let written =
        rustix::io::write(&*master.lock().expect("master"), b"input\n").expect("write to master");
    assert_eq!(written, 6);
    let mut reader = [PollFd::new(&peer, PollFlags::IN)];
    let deadline = Timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    poll(&mut reader, Some(&deadline)).expect("fixture poll");
    assert_eq!(reader[0].revents(), PollFlags::IN);
    (master, peer)
}

#[tokio::test]
async fn a_short_unread_input_cannot_be_confirmed_below_the_readiness_threshold() {
    for minimum in [None, Some(2)] {
        let (master, _peer) = pair(minimum);
        assert_eq!(
            rustix::io::write(&*master.lock().expect("master"), b"x").expect("short input"),
            1
        );
        assert!(!drained(&master).await, "unread input at {minimum:?}");
    }
}

#[tokio::test]
async fn input_drain_waits_for_the_matching_reader_without_consuming_input() {
    let (master, peer) = pty();
    let mut pending = std::pin::pin!(drained(&master));
    tokio::select! {
        result = &mut pending => panic!("the reader has not read the line yet: {result}"),
        _ = tokio::time::sleep(Duration::from_millis(20)) => {}
    }
    assert!(
        master.try_lock().is_ok(),
        "the writer lock escaped the probe"
    );
    let mut line = [0u8; 6];
    let n = rustix::io::read(&peer, &mut line[..]).expect("fixture read");
    assert_eq!(&line[..n], b"input\n");
    assert!(
        tokio::time::timeout(Duration::from_secs(1), pending)
            .await
            .expect("the reader emptied its queue")
    );
}

#[tokio::test]
async fn input_drain_rejects_a_non_pty_or_departed_reader() {
    let file = tempfile::tempfile().expect("fixture file");
    assert!(!drained(&Mutex::new(FileDescriptor::new(file))).await);
    let (master, peer) = pty();
    drop(peer);
    assert!(!drained(&master).await);
}

#[tokio::test(start_paused = true)]
async fn input_drain_is_bounded_if_the_reader_never_consumes_the_line() {
    let (master, _peer) = pty();
    let start = tokio::time::Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(6), drained(&master))
        .await
        .expect("bounded probe");
    assert!(!result);
    assert_eq!(start.elapsed().as_secs(), 5);
}
