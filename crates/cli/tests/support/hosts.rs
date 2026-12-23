//! Tool hosts in tests: how one is started, and how nothing of a test instance stays behind.

use super::TestDaemon;
use devbox_harness::client::{Hello, HostClient, HostTarget};
use devbox_harness::host::start::{self, StartFile};
use devbox_harness::wire::PROTOCOL;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Far above what anything here takes, so that a loaded machine does not fail a test.
pub const PATIENCE: Duration = Duration::from_secs(60);

fn processes() -> Vec<i32> {
    let entries = std::fs::read_dir("/proc").expect("list processes");
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|pid| *pid != std::process::id() as i32)
        .collect()
}

fn parts(pid: i32, file: &str) -> Vec<Vec<u8>> {
    let all = std::fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default();
    all.split(|byte| *byte == 0).map(<[u8]>::to_vec).collect()
}

/// The state and the session of a process.
fn stat(pid: i32) -> Option<(char, i32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let state = fields.next()?.chars().next()?;
    Some((state, fields.nth(2)?.parse().ok()?))
}

pub fn alive(pid: i32) -> bool {
    stat(pid).is_some_and(|(state, _)| state != 'Z')
}

/// Async, like [`Host::exits`]: what a client has queued is written while this waits.
pub async fn gone(pid: i32) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while alive(pid) {
        assert!(Instant::now() < deadline, "process {pid} is still there");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Kills the hosts of `instance` with their sessions, and what their tools detached from those.
pub fn end_hosts(instance: &str) {
    let hosts = processes().into_iter().filter(|pid| {
        let args = parts(*pid, "cmdline");
        args.iter().any(|arg| arg == b"agent-host")
            && args
                .windows(2)
                .any(|pair| pair[0] == b"--instance" && pair[1] == instance.as_bytes())
    });
    for host in hosts.collect::<Vec<_>>() {
        // Before `setsid` a host still shares the session of whoever started it.
        let leader = stat(host).is_some_and(|(_, session)| session == host);
        let session = processes()
            .into_iter()
            .filter(|pid| leader && stat(*pid).is_some_and(|(_, session)| session == host));
        for pid in session.chain([host]) {
            let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
        }
    }
    let mine = format!("DEVBOX_INSTANCE={instance}");
    for pid in processes() {
        let env = parts(pid, "environ");
        if env.iter().any(|var| var == mine.as_bytes())
            && env.iter().any(|var| var.starts_with(b"DEVBOX_AGENT_ID="))
        {
            let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
        }
    }
}

/// One task of a test instance, with a shell line as its tool.
pub struct Hosted {
    pub daemon: TestDaemon,
    pub task: String,
    pub start: StartFile,
}

impl Hosted {
    pub fn new(tool: &str) -> Self {
        let daemon = TestDaemon::fixture();
        let folder = daemon.home.path().join("work");
        std::fs::create_dir(&folder).expect("tool folder");
        let task = format!("a{}", uuid::Uuid::new_v4().simple());
        let start = StartFile {
            protocol: PROTOCOL,
            socket: daemon.paths.agent_socket(&task, 1),
            folder,
            prepare: Vec::new(),
            tool: tool.into(),
            path: None,
            environment: Vec::new(),
        };
        Self {
            daemon,
            task,
            start,
        }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.start.folder.join(name)
    }

    pub fn start_file(&self) -> PathBuf {
        self.daemon.paths.host_start_file(&self.task, 1)
    }

    pub fn command(&self) -> Command {
        let mut command = self.daemon.environment(env!("CARGO_BIN_EXE_devbox"));
        command
            .args(["--instance", &self.daemon.instance, "agent-host"])
            .args(["--task", &self.task, "--generation", "1"])
            .env("DEVBOX_AGENT_ID", &self.task)
            .stderr(Stdio::piped());
        command
    }

    pub fn write_start_file(&self) {
        let path = self.start_file();
        std::fs::create_dir_all(path.parent().expect("has a parent")).expect("task folder");
        start::write(&path, &self.start).expect("start file");
    }

    pub fn launch(&self) -> Host {
        self.launch_with(self.command())
    }

    /// Returns once the host has taken over: it closed its standard error and lives.
    pub fn launch_with(&self, mut command: Command) -> Host {
        self.write_start_file();
        let mut child = super::ChildGuard(command.spawn().expect("spawn host"));
        let mut said = String::new();
        let mut stderr = child.0.stderr.take().expect("piped");
        stderr.read_to_string(&mut said).expect("read stderr");
        assert_eq!(said, "", "the host did not start");
        Host {
            child,
            target: HostTarget {
                socket: self.start.socket.clone(),
                task: self.task.clone(),
                generation: 1,
            },
        }
    }
}

pub struct Host {
    pub child: super::ChildGuard,
    pub target: HostTarget,
}

impl Host {
    pub fn pid(&self) -> i32 {
        self.child.0.id() as i32
    }

    pub async fn connect(&self, after: u64) -> (HostClient, Hello) {
        let connected = HostClient::connect(&self.target, after);
        let connected = tokio::time::timeout(PATIENCE, connected).await;
        connected.expect("connect deadline").expect("connect")
    }

    pub fn socket(&self) -> &Path {
        &self.target.socket
    }

    pub async fn exits(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = self.child.0.try_wait().expect("inspect host") {
                return status;
            }
            assert!(Instant::now() < deadline, "the host does not exit");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
