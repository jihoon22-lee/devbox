#![allow(dead_code)]
use devbox_cli::client::{Client, ClientStream};
use devbox_core::{Env, Instance, Paths};
use devbox_protocol::message::ClientKind;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
pub mod acp;
mod agents;
pub mod chat;
pub mod claude;
pub mod codex;
pub mod hosts;
pub mod outside;
pub mod private;
pub mod rpc;
pub mod runtime;
pub mod scripted;
pub mod settings;
pub mod shown;
pub mod terminal;
pub mod trust;

pub struct ChildGuard(pub Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub struct TestDaemon {
    pub home: tempfile::TempDir,
    pub instance: String,
    pub socket: PathBuf,
    pub paths: Paths,
    pub child: Option<ChildGuard>,
    pub extra_env: Vec<(String, String)>,
    pub foreground: bool,
}
impl TestDaemon {
    pub fn fixture() -> Self {
        let home = tempfile::tempdir().expect("create fixture directory");
        std::fs::write(home.path().join(".gitconfig"), "[user]\nname = devbox-test\nemail = test@devbox.invalid\n[init]\ndefaultBranch = main\n").expect("write fixture Git identity");
        let instance = format!("test-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let runtime = home.path().join("run");
        std::fs::create_dir_all(&runtime).expect("create fixture directory");
        struct FixtureEnv(PathBuf, PathBuf);
        impl Env for FixtureEnv {
            fn var(&self, key: &str) -> Option<String> {
                match key {
                    "HOME" => Some(self.0.display().to_string()),
                    "XDG_RUNTIME_DIR" => Some(self.1.display().to_string()),
                    _ => None,
                }
            }
            fn uid(&self) -> u32 {
                1000
            }
        }
        let paths = Paths::resolve(
            Instance::parse(&instance).expect("parse fixture instance"),
            &FixtureEnv(home.path().into(), runtime),
        )
        .expect("parse fixture instance");
        Self {
            home,
            instance,
            socket: paths.socket.clone(),
            paths,
            child: None,
            extra_env: vec![
                ("DEVBOX_NO_SCOPE".into(), "1".into()),
                // A tool host ends itself when this test process is gone.
                ("DEVBOX_TEST_OWNER".into(), std::process::id().to_string()),
            ],
            foreground: true,
        }
    }
    pub fn command(&self) -> Command {
        let mut command = self.environment(env!("CARGO_BIN_EXE_devbox"));
        command.arg("daemon");
        if self.foreground {
            command.arg("--foreground");
        }
        command
    }
    pub fn environment(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("HOME", self.home.path())
            .env(
                "XDG_RUNTIME_DIR",
                self.socket.parent().expect("fixture path has parent"),
            )
            .env("DEVBOX_INSTANCE", &self.instance)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.home.path().join("stderr.log"))
                    .expect("create fixture file"),
            );
        for key in [
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CONFIG_HOME",
            "LISTEN_FDS",
            "LISTEN_PID",
            "LISTEN_FDNAMES",
            "NOTIFY_SOCKET",
            "RUST_LOG",
            "EDITOR",
            "VISUAL",
            "TMUX",
            "TMUX_TMPDIR",
            "DEVBOX_NO_SCOPE",
            "OPENCODE_CONFIG_CONTENT",
        ] {
            command.env_remove(key);
        }
        // Give child Git processes the fixture's identity, repository and configuration.
        for (key, _) in std::env::vars_os() {
            if key.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(key);
            }
        }
        command.env("GIT_CONFIG_NOSYSTEM", "1");
        command.envs(self.extra_env.iter().map(|(k, v)| (k, v)));
        command
    }
    pub fn start() -> Self {
        let mut daemon = Self::fixture();
        daemon.launch();
        daemon
    }
    pub fn launch(&mut self) {
        self.launch_command(self.command());
    }
    pub fn launch_command(&mut self, mut command: Command) {
        use std::os::unix::net::UnixDatagram;

        // The listener is bound before migrations. Give each launch its own
        // notification socket so only this daemon can signal that it is ready.
        let dir = tempfile::tempdir_in(self.home.path()).expect("fixture notification directory");
        let path = dir.path().join("notify");
        let notify = UnixDatagram::bind(&path).expect("bind fixture notification socket");
        self.child = Some(ChildGuard(
            command
                .env("NOTIFY_SOCKET", path)
                .spawn()
                .expect("spawn fixture process"),
        ));
        assert!(
            self.wait_ready(notify, Instant::now() + Duration::from_secs(10)),
            "daemon readiness deadline (socket path exists: {}, DB exists: {})",
            self.socket.exists(),
            self.paths.db_path.exists()
        );
    }
    pub fn wait_ready(
        &mut self,
        notify: std::os::unix::net::UnixDatagram,
        deadline: Instant,
    ) -> bool {
        use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};

        notify
            .set_read_timeout(Some(Duration::from_millis(10)))
            .expect("bound wait between child status checks");
        let mut message = [0; 32];
        loop {
            let status = self
                .child
                .as_mut()
                .expect("fixture child exists")
                .0
                .try_wait()
                .expect("inspect fixture process");
            assert!(
                status.is_none(),
                "daemon exited: {:?}: {}",
                status,
                std::fs::read_to_string(self.home.path().join("stderr.log")).unwrap_or_default()
            );
            // A signal already in the queue wins over a late wakeup.
            let final_check = Instant::now() >= deadline;
            if final_check {
                notify
                    .set_nonblocking(true)
                    .expect("check the queue without extending the readiness deadline");
            }
            match notify.recv(&mut message) {
                Ok(n) if &message[..n] == b"READY=1" => return true,
                Ok(_) => {}
                Err(e) if matches!(e.kind(), WouldBlock | TimedOut | Interrupted) => {}
                Err(e) => panic!("receive fixture notification: {e}"),
            }
            if final_check {
                return false;
            }
        }
    }
    pub async fn client(&self) -> Client {
        bounded(Client::connect(
            &self.socket,
            ClientKind::Test,
            &self.instance,
        ))
        .await
        .expect("connect fixture client")
    }
    pub fn stop(&mut self) {
        self.child.take();
    }
    pub fn restart(&mut self) {
        self.stop();
        self.launch();
    }
}
pub async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("operation deadline")
}

/// Drain exactly the granted bytes without replenishing credit. A quiet interval
/// is meaningful only after the producer has exhausted its allowance.
pub async fn read_credit(stream: &ClientStream, credit: u32) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut bytes = Vec::with_capacity(credit as usize);
    while bytes.len() < credit as usize && tokio::time::Instant::now() < deadline {
        bytes.extend(stream.read_available(Duration::from_millis(20)).await);
        tokio::task::yield_now().await;
    }
    assert_eq!(
        bytes.len(),
        credit as usize,
        "stream must fill exactly its credit"
    );
    assert!(
        stream
            .read_available(Duration::from_millis(40))
            .await
            .is_empty(),
        "stream sent more data without credit"
    );
    bytes
}

pub fn exits(mut child: ChildGuard) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.0.try_wait().expect("inspect fixture process") {
            return status;
        }
        assert!(Instant::now() < deadline, "child exit deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        self.stop();
        hosts::end_hosts(&self.instance);
        self.kill_tmux_server();
    }
}
