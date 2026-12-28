//! A served, managed daemon with a held environment read: what waits at the gate must not keep
//! it from restarting.
use super::*;
use devbox_protocol::frame::FrameCodec;
use devbox_protocol::message::{
    ClientKind, ClientMessage, Control, ServerMessage, control_frame, json_frame, parse_json,
};
use futures::{SinkExt, StreamExt};
use std::time::Instant;

/// The wire side of one app connection to a daemon under test.
struct Wire(tokio_util::codec::Framed<tokio::net::UnixStream, FrameCodec>);
impl Wire {
    async fn open(socket: &Path, instance: &str) -> Self {
        let stream = tokio::net::UnixStream::connect(socket)
            .await
            .expect("owned daemon");
        let mut wire = Self(tokio_util::codec::Framed::new(
            stream,
            FrameCodec::default(),
        ));
        wire.0
            .send(control_frame(1, &Control::ChannelOpen))
            .await
            .expect("open channel");
        wire.send(&ClientMessage::Hello {
            supports_lookup: true,
            version: crate::VERSION.into(),
            protocol: devbox_protocol::PROTOCOL_VERSION,
            client: ClientKind::Test,
            instance: instance.into(),
        })
        .await;
        assert!(matches!(
            wire.receive().await,
            ServerMessage::Welcome { .. }
        ));
        wire
    }
    async fn send(&mut self, message: &ClientMessage) {
        self.0
            .send(json_frame(1, message))
            .await
            .expect("send to owned daemon");
    }
    async fn call(&mut self, id: u32, method: &str) {
        self.send(&ClientMessage::Request {
            id,
            method: method.into(),
            params: serde_json::value::RawValue::from_string("{}".into()).expect("params"),
            client_request_id: None,
        })
        .await;
    }
    async fn receive(&mut self) -> ServerMessage {
        let frame = tokio::time::timeout(Duration::from_secs(20), self.0.next())
            .await
            .expect("daemon answers")
            .expect("open connection")
            .expect("frame");
        parse_json(&frame).expect("server message")
    }
    /// The answer to request `id`: its result, or its error code.
    async fn answer(&mut self, id: u32) -> Result<String, String> {
        loop {
            if let ServerMessage::Response {
                id: answered,
                result,
                error,
                ..
            } = self.receive().await
                && answered == id
            {
                return match error {
                    Some(error) => Err(error.code),
                    None => Ok(result.expect("result").get().to_owned()),
                };
            }
        }
    }
}
fn zips(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(zips(&path));
        } else if path.extension().is_some_and(|e| e == "zip") {
            found.push(path);
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_support_bundle_does_not_keep_the_daemon_from_restarting() {
    struct Home(PathBuf);
    impl devbox_core::Env for Home {
        fn var(&self, key: &str) -> Option<String> {
            (key == "HOME").then(|| self.0.display().to_string())
        }
        fn uid(&self) -> u32 {
            1000
        }
    }
    for caller_leaves in [false, true] {
        let home = tempfile::tempdir().expect("owned home");
        let instance = format!(
            "test-gate-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        let paths = devbox_core::Paths::resolve(
            devbox_core::Instance::parse(&instance).expect("owned instance"),
            &Home(home.path().into()),
        )
        .expect("owned paths");
        // Where a bundle would be written is inside the folder searched for one.
        assert!(paths.data_dir.starts_with(home.path()));
        let runtime = crate::system::Runtime::new(true);
        let mut services =
            crate::build_services_with_runtime(paths, runtime.clone()).expect("fixture services");
        // The bundle captures the vault before it asks for the checks.
        std::fs::create_dir_all(services.notes.vault()).expect("owned vault");
        assert!(services.notes.vault().starts_with(home.path()));
        let shell = Held::new();
        let scheduled = Arc::new(Mutex::new(None));
        let (reading, restart, at) = (shell.clone(), runtime.clone(), scheduled.clone());
        let gate = Arc::new(DoctorGate::new(
            |_| Vec::new(),
            move || {
                let (shell, restart, at) = (reading.clone(), restart.clone(), at.clone());
                async move {
                    shell.read("env").await;
                    *at.lock().expect("owned clock") = Some(Instant::now());
                    Ok(restart.schedule_restart())
                }
            },
            &runtime.shutdown,
        ));
        Arc::get_mut(&mut services).expect("sole owner").doctor = gate.clone();
        let socket = home.path().join("gate.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("owned socket");
        let serving = crate::server::serve(listener, services, runtime.shutdown.clone());
        let served = tokio::spawn(async move { (serving.await, Instant::now()) });

        let mut window = Wire::open(&socket, &instance).await;
        window.call(1, "system.refresh_env").await;
        shell.started("env", 1).await;
        let mut other = Wire::open(&socket, &instance).await;
        other.call(2, "tools.support_bundle").await;
        until("bundle at the gate", || gate.arrivals() == 2).await;
        let mut other = (!caller_leaves).then_some(other);
        shell.release();
        if let Some(other) = &mut other {
            assert_eq!(other.answer(2).await, Err("daemon_restarting".into()));
        }
        assert_eq!(window.answer(1).await, Ok(r#"{"restarting":true}"#.into()));
        window.call(3, "system.refresh_env").await;
        assert_eq!(window.answer(3).await, Ok(r#"{"restarting":true}"#.into()));
        let (result, returned) = soon(served).await;
        result.expect("serve ends cleanly");
        let at = scheduled.lock().expect("owned clock").expect("scheduled");
        let took = returned.duration_since(at);
        assert!(took < Duration::from_secs(2), "{took:?}");
        assert_eq!(shell.count("env"), 1);
        assert_eq!(zips(home.path()), Vec::<PathBuf>::new());
    }
}
