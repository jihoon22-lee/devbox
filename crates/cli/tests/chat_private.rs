//! What is said in a conversation stays in it: not in a log, and not in the arguments of a
//! process, which every program on this PC can read.

mod support;

use std::collections::HashMap;
use std::fs::{File, read, read_dir};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use support::ChildGuard;
use support::chat::*;
use support::private::{FOLDER, LAUNCHES, SECRET, STORED, found, walk};

/// Reads the arguments of this instance's processes over and over.
struct Watch {
    over: Arc<AtomicBool>,
    thread: JoinHandle<Vec<Vec<u8>>>,
}

impl Watch {
    fn start(instance: &str) -> Self {
        let over = Arc::new(AtomicBool::new(false));
        let mine = format!("DEVBOX_INSTANCE={instance}").into_bytes();
        let watched = over.clone();
        let thread = std::thread::spawn(move || {
            // A process is known by its arguments as well: it may run another program later.
            let mut seen = HashMap::new();
            while !watched.load(Ordering::Relaxed) {
                for entry in read_dir("/proc").expect("processes").flatten() {
                    let part = |name: &str| read(entry.path().join(name)).unwrap_or_default();
                    let arguments = part("cmdline");
                    if arguments.is_empty() {
                        continue;
                    }
                    seen.entry((entry.file_name(), arguments))
                        .or_insert_with(|| part("environ").split(|b| *b == 0).any(|it| it == mine));
                }
            }
            let mine = seen.into_iter().filter(|(_, mine)| *mine);
            mine.map(|((_, arguments), _)| arguments).collect()
        });
        Self { over, thread }
    }

    fn end(self) -> Vec<Vec<u8>> {
        self.over.store(true, Ordering::Relaxed);
        self.thread.join().expect("the watch")
    }
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in read_dir(folder).expect("folder").flatten() {
        match entry.path() {
            path if path.is_dir() => files.extend(files_below(&path)),
            path => files.push(path),
        }
    }
    files
}

fn shown(arguments: &[u8]) -> String {
    String::from_utf8_lossy(arguments).replace('\0', " ")
}

/// The host itself: `<devbox> --instance <instance> agent-host …`. What starts it has these words too,
/// further back.
fn is_host(arguments: &[u8]) -> bool {
    arguments.split(|byte| *byte == 0).nth(3) == Some(b"agent-host")
}

#[tokio::test]
async fn nothing_of_a_conversation_is_logged_or_passed_in_arguments() {
    let mut chat = Chat::new();
    let home = chat.daemon.home.path().to_owned();
    chat.folder = chat.folder.with_file_name(FOLDER);
    std::fs::create_dir(&chat.folder).expect("work folder");
    let environment = &mut chat.daemon.extra_env;
    environment.retain(|(key, _)| key != "DEVBOX_NO_SCOPE");
    environment.push(("RUST_LOG".into(), "trace".into()));
    // Each launch through a `systemd-run` that writes down what `/proc` says of itself, and that
    // the start file is there until then.
    let agents = chat.daemon.paths.data_dir.join("agents");
    chat.fake("systemctl", "#!/bin/sh\necho '[]'\n");
    chat.fake(
        "systemd-run",
        &format!(
            "#!/bin/sh\n{{ cat \"/proc/$$/cmdline\"; echo; }} >>\"$HOME/runs\"\nls '{}'/*/host-*.json >>\"$HOME/start-files\"\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
            agents.display()
        ),
    );
    let watch = Watch::start(&chat.daemon.instance);
    let mut daemon = chat.daemon.command();
    daemon.stdout(File::create(home.join("stdout")).expect("owned fixture"));
    chat.daemon.child = Some(ChildGuard(daemon.spawn().expect("daemon")));
    let socket = chat.daemon.socket.clone();
    until("the daemon listens", || {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    })
    .await;
    let client = chat.daemon.client().await;
    let walked = walk(&chat, &client).await;

    // Before the daemon ends: closing the database empties its write-ahead log.
    let mut database = read(&chat.daemon.paths.db_path).expect("database");
    let mut ahead = chat.daemon.paths.db_path.clone().into_os_string();
    ahead.push("-wal");
    database.extend(read(ahead).unwrap_or_default());
    assert_eq!(found(&database), STORED, "all of it but the secret is kept");
    for file in files_below(&chat.daemon.paths.data_dir) {
        let kept = found(&read(&file).unwrap_or_default());
        assert!(!kept.contains(&SECRET), "{}", file.display());
    }
    drop(client);
    chat.terminate(PATIENCE).await;

    // `Chat::log` also has the standard error.
    let log = chat.log();
    let ready = log.matches("daemon ready").count();
    assert_eq!(ready, 2, "the file and the standard error");
    assert!(
        log.contains(&walked.id),
        "the log speaks of this conversation"
    );
    walked.untold("log", log.as_bytes());
    let output = read(home.join("stdout")).expect("standard output");
    walked.untold("standard output", &output);

    let runs = read(home.join("runs")).expect("systemd-run ran");
    assert_eq!(
        shown(&runs).matches(" agent-host ").count(),
        LAUNCHES as usize
    );
    walked.untold("systemd-run", &runs);
    let files = std::fs::read_to_string(home.join("start-files")).expect("listed");
    assert_eq!(files.lines().count(), LAUNCHES as usize, "{files}");
    let processes = watch.end();
    let hosts: Vec<_> = processes.iter().filter(|of| is_host(of)).collect();
    assert!(!hosts.is_empty(), "the hosts were seen");
    for host in hosts {
        walked.untold("host", host);
    }
    // The tool's own line and Git are told the folder: it is theirs. So is the tool its conversation.
    for process in &processes {
        let mut told = found(process);
        told.retain(|marker| *marker != FOLDER);
        assert!(told.is_empty(), "{}", shown(process));
    }
}
