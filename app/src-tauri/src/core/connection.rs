#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_distro_requires_ready_current_bridge_and_clears_on_close() {
        let mut c = State::<()> {
            active_distro: Some("Debian".into()),
            ..Default::default()
        };
        assert!(c.ready_distro().is_err());
        c.open = true;
        assert!(c.ready_distro().is_err());
        c.gate.state = "ready";
        assert_eq!(c.ready_distro().unwrap(), "Debian");
        c.generation = 2;
        assert!(!c.close_generation(1));
        assert_eq!(c.ready_distro().unwrap(), "Debian");
        c.cancel.cancel();
        assert!(c.ready_distro().is_err());
        assert!(c.close_generation(2));
        assert!(c.active_distro.is_none());
        assert!(c.ready_distro().is_err());
    }
    #[test]
    fn stale_lease_cannot_detach_or_send_and_new_bridge_survives_old_cleanup() {
        let mut c = State::<()>::default();
        c.attach("main".into(), "old-lease".into(), ()).unwrap();
        c.attach("main".into(), "new-lease".into(), ()).unwrap();
        assert!(!c.detach("main", Some("old-lease")));
        assert!(
            c.send("main", "old-lease", vec![5, 0, 0, 0, 1, 0, 0, 0, 0])
                .is_err()
        );
        assert_eq!(c.channels.get("main").unwrap().channel, ());
        assert_eq!(c.gate.state, "checking");
        c.generation = 2;
        c.open = true;
        assert!(!c.close_generation(1));
        assert!(c.open);
        assert!(c.close_generation(2));
        assert!(!c.open);
    }
    #[test]
    fn delayed_invoke_cannot_enter_or_cancel_the_replacement_bridge_before_detach() {
        let mut state = State::<()>::default();
        state.attach("main".into(), "one".into(), ()).unwrap();
        let (writer, _rx) = mpsc::channel(3);
        state.bridge_ready("Debian", writer).unwrap();
        let first = state.notice(&state.channels["main"]);
        let other = state.attach("other".into(), "two".into(), ()).unwrap();
        assert_ne!(first.revision, other.revision);
        assert_eq!(first.bridge_id, other.bridge_id);
        assert_ne!(first.channel_id, other.channel_id);
        assert_eq!(state.channels["main"].channel_id, first.channel_id);
        let frame = [5, 0, 0, 0, 1, 0, 0, 0, 0];
        state
            .send_on_bridge("main", "one", &first.bridge_id, &frame)
            .unwrap();

        // The supervisor retries in the same generation with both leases intact.
        assert!(state.close_generation(0));
        assert!(
            state
                .send_on_bridge("main", "one", &first.bridge_id, &frame)
                .is_err()
        );
        let (writer, mut writes) = mpsc::channel(1);
        state.bridge_ready("Debian", writer).unwrap();
        state.bump(); // Publishing the ready gate also advances the notice revision.
        let current = state.notice(&state.channels["main"]);
        assert_ne!(current.bridge_id, first.bridge_id);
        assert_ne!(current.bridge_id, current.revision);
        assert_ne!(current.channel_id, first.channel_id);
        assert_ne!(state.channels["other"].channel_id, other.channel_id);

        // Reopen controls occupy the only slot. Even one attempted enqueue
        // here would cancel the shared writer for every window.
        assert!(
            state
                .send_on_bridge("main", "one", &first.bridge_id, &frame)
                .is_err()
        );
        assert!(state.open);
        assert!(!state.cancel.is_cancelled());
        assert_eq!(writes.try_recv().unwrap(), state.mux.reopen_all().concat());
        for wrong in ["", "0", &first.bridge_id, &current.revision] {
            assert!(state.send_on_bridge("main", "one", wrong, &frame).is_err());
        }
        assert!(
            state
                .send_on_bridge("main", "two", &current.bridge_id, &frame)
                .is_err()
        );
        assert!(writes.try_recv().is_err());
        assert_eq!(
            state.notice(&state.channels["main"]).revision,
            current.revision
        );
        for (label, lease) in [("other", "two"), ("main", "one")] {
            state
                .send_on_bridge(label, lease, &current.bridge_id, &frame)
                .unwrap();
            let written = writes.try_recv().unwrap();
            let route = state.notice(&state.channels[label]);
            assert_eq!(devbox_mux::frame_channel(&written), Some(route.channel_id));
            assert_eq!(state.mux.inbound(&written).map(String::as_str), Some(label));
        }
    }
    #[test]
    fn attachment_status_reads_only_the_current_window_lease_without_reopening_it() {
        let mut state = State::<()>::default();
        state.attach("main".into(), "one".into(), ()).unwrap();
        state.attach("other".into(), "two".into(), ()).unwrap();
        let closed = state.attachment_status("main", "one").unwrap();
        assert_eq!(closed.state, "closed");
        let (writer, mut writes) = mpsc::channel(2);
        state.bridge_ready("Debian", writer).unwrap();
        let _ = writes.try_recv().unwrap();
        let revision = state.revision;
        assert!(state.attachment_status("other", "one").is_err());
        assert!(state.attachment_status("missing", "one").is_err());
        let status = state.attachment_status("main", "one").unwrap();
        assert_eq!(status.state, "open");
        assert_eq!(status.attachment_id, "one");
        assert_eq!(status.bridge_id, state.bridge_id);
        assert_eq!(status.channel_id, state.channels["main"].channel_id);
        assert_ne!(status.channel_id, closed.channel_id);
        assert_eq!(status.revision, revision.to_string());
        assert_eq!(state.revision, revision);
        assert!(writes.try_recv().is_err());
        state.attach("main".into(), "new".into(), ()).unwrap();
        assert!(state.attachment_status("main", "one").is_err());
        assert!(state.attachment_status("main", "new").is_ok());
        assert!(state.open);
    }
    #[test]
    fn full_writer_queue_closes_transport_and_rejects_send() {
        let mut c = State::<()>::default();
        c.attach("main".into(), "lease".into(), ()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        tx.try_send(vec![]).unwrap();
        c.writer = Some(tx);
        c.open = true;
        assert!(
            c.send("main", "lease", vec![5, 0, 0, 0, 1, 0, 0, 0, 0])
                .is_err()
        );
        assert!(!c.open);
        assert!(c.writer.is_none());
    }
    #[test]
    fn reconnect_reopens_more_windows_than_writer_slots_before_renderer_frames() {
        let mut state = State::<()>::default();
        for number in 0..17 {
            state
                .attach(format!("window-{number}"), format!("lease-{number}"), ())
                .unwrap();
        }
        let expected = state.mux.reopen_all();
        let (writer, mut writes) = mpsc::channel(16);
        state.writer = Some(writer);
        state.open = true;
        state
            .enqueue_reopens()
            .expect("all existing windows reopen");
        assert!(state.open);
        assert!(!state.cancel.is_cancelled());
        let mut splitter = FrameSplitter::default();
        let mut frames = Vec::new();
        while let Ok(bytes) = writes.try_recv() {
            frames.extend(splitter.push(&bytes).unwrap());
        }
        assert_eq!(frames, expected);
        assert_eq!(frames.len(), 17);
        state
            .send("window-0", "lease-0", vec![5, 0, 0, 0, 1, 0, 0, 0, 0])
            .unwrap();
        let renderer = writes.try_recv().unwrap();
        assert_eq!(splitter.push(&renderer).unwrap().len(), 1);
    }
    #[test]
    fn errors_and_gates_carry_a_detail_or_a_file_only_when_they_have_one() {
        let plain = IpcError::new("WSL 다시 설정을 완료하지 못했습니다");
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"message":"WSL 다시 설정을 완료하지 못했습니다"}"#
        );
        let detailed = plain.with_detail("서비스 다시 시작 실패: command failed: systemctl");
        assert_eq!(
            serde_json::to_string(&detailed).unwrap(),
            r#"{"message":"WSL 다시 설정을 완료하지 못했습니다","detail":"서비스 다시 시작 실패: command failed: systemctl"}"#
        );
        let mut gate = State::<()>::default().gate;
        assert!(!serde_json::to_string(&gate).unwrap().contains("file"));
        gate.file = Some(r"C:\fixture\settings.json".into());
        assert!(
            serde_json::to_string(&gate)
                .unwrap()
                .contains(r#""file":"C:\\fixture\\settings.json""#)
        );
    }
    #[test]
    fn send_validates_borrowed_requests_and_reuses_owned_frames() {
        let mut c = State::<()>::default();
        c.attach("main".into(), "lease".into(), ()).unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        c.writer = Some(tx);
        c.open = true;
        let frame = vec![7, 0, 0, 0, 0, 99, 0, 0, 0, 255, 42];
        assert_eq!(
            c.send("main", "old", vec![0; 4]).unwrap_err().message,
            "만료된 화면 연결"
        );
        for tail in [&frame[..], &frame[..1], &frame[..9]] {
            let bytes = [frame.as_slice(), tail].concat();
            assert_eq!(
                c.send("main", "lease", &bytes[..]).unwrap_err().message,
                "완전한 프레임 하나가 필요합니다"
            );
        }
        let malformed = [frame.as_slice(), &frame, &[5, 0, 0, 0, 255]].concat();
        assert_eq!(
            c.send("main", "lease", malformed).unwrap_err().message,
            "malformed frame stream: kind 255"
        );
        assert!(rx.try_recv().is_err());
        assert!(c.open);
        c.send("main", "lease", &frame[..]).unwrap();
        let copied = rx.try_recv().unwrap();
        assert_eq!(devbox_mux::frame_channel(&frame), Some(99));
        let original = frame.as_ptr();
        c.send("main", "lease", frame).unwrap();
        let queued = rx.try_recv().unwrap();
        assert_eq!(queued.as_ptr(), original);
        assert_eq!(queued, copied);
        assert_eq!(queued, [7, 0, 0, 0, 0, 1, 0, 0, 0, 255, 42]);
    }
    #[test]
    fn send_rejects_multiple_or_incomplete_frames() {
        let mut c = State::<()>::default();
        c.attach("main".into(), "lease".into(), ()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(4);
        c.writer = Some(tx);
        c.open = true;
        assert!(
            c.send("main", "lease", vec![5, 0, 0, 0, 1, 0, 0, 0])
                .is_err()
        );
        assert!(
            c.send("main", "lease", vec![5, 0, 0, 0, 255, 0, 0, 0, 0])
                .is_err()
        );
    }
}

use devbox_mux::{FrameSplitter, Mux};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
pub const INSTANCE: &str = super::channel::CHANNEL.config().instance;
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateStatus {
    pub state: &'static str,
    pub detail: Option<String>,
    pub distros: Option<Vec<super::wsl::Distro>>,
    /// `settingsInvalid`: the app's settings file, which the screen names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub instance: &'static str,
    pub revision: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub attachment_id: String,
    pub bridge_id: String,
    pub channel_id: u32,
    pub state: &'static str,
    pub revision: String,
}
#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct IpcError {
    pub message: String,
    /// What failed, shown under the fixed `message` (a failed setup step, say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
impl IpcError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            detail: None,
        }
    }
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}
pub struct Lease<C> {
    pub id: String,
    channel_id: u32,
    pub channel: C,
}
pub struct State<C> {
    pub gate: GateStatus,
    pub revision: u64,
    pub generation: u64,
    // One supervisor generation can start multiple bridges. Pin the revision
    // from Ready, independent of later gate updates and window registrations.
    bridge_id: String,
    pub open: bool,
    /// Assigned only after this generation's validated distro reaches bridge Ready.
    pub active_distro: Option<String>,
    pub mux: Mux<String>,
    pub channels: HashMap<String, Lease<C>>,
    pub writer: Option<mpsc::Sender<Vec<u8>>>,
    pub cancel: CancellationToken,
}
impl<C> Default for State<C> {
    fn default() -> Self {
        Self {
            gate: GateStatus {
                state: "checking",
                detail: None,
                distros: None,
                file: None,
                instance: INSTANCE,
                revision: "0".into(),
            },
            revision: 0,
            generation: 0,
            bridge_id: "0".into(),
            open: false,
            active_distro: None,
            mux: Mux::new(),
            channels: HashMap::new(),
            writer: None,
            cancel: CancellationToken::new(),
        }
    }
}
impl<C> State<C> {
    pub fn ready_distro(&self) -> Result<&str, IpcError> {
        if !self.open || self.gate.state != "ready" || self.cancel.is_cancelled() {
            return Err(IpcError::new("연결이 준비되지 않았습니다"));
        }
        self.active_distro
            .as_deref()
            .ok_or_else(|| IpcError::new("연결된 배포판이 없습니다"))
    }
    pub fn bump(&mut self) {
        self.revision = self.revision.checked_add(1).expect("revision exhausted");
    }
    pub fn notice(&self, lease: &Lease<C>) -> Notice {
        Notice {
            attachment_id: lease.id.clone(),
            bridge_id: self.bridge_id.clone(),
            channel_id: lease.channel_id,
            state: if self.open { "open" } else { "closed" },
            revision: self.revision.to_string(),
        }
    }
    pub fn attachment_status(&self, label: &str, id: &str) -> Result<Notice, IpcError> {
        self.channels
            .get(label)
            .filter(|lease| lease.id == id)
            .map(|lease| self.notice(lease))
            .ok_or_else(|| IpcError::new("만료된 화면 연결"))
    }
    pub fn attach(&mut self, label: String, id: String, channel: C) -> Result<Notice, IpcError> {
        if id.is_empty()
            || id.len() > 96
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(IpcError::new("잘못된 연결 ID"));
        }
        let (channel_id, frames) = self.mux.open(label.clone());
        let lease = Lease {
            id,
            channel_id,
            channel,
        };
        self.bump();
        let notice = self.notice(&lease);
        self.channels.insert(label, lease);
        if self.open {
            for f in frames {
                self.enqueue(f)?;
            }
        }
        Ok(notice)
    }
    pub fn detach(&mut self, label: &str, id: Option<&str>) -> bool {
        if !self
            .channels
            .get(label)
            .is_some_and(|l| id.is_none_or(|id| id == l.id))
        {
            return false;
        }
        self.channels.remove(label);
        if let Some(f) = self.mux.close(&label.to_owned())
            && self.open
        {
            let _ = self.enqueue(f);
        }
        self.bump();
        true
    }
    pub fn bridge_ready(
        &mut self,
        distro: &str,
        writer: mpsc::Sender<Vec<u8>>,
    ) -> Result<(), IpcError> {
        self.active_distro = Some(distro.into());
        self.writer = Some(writer);
        self.open = true;
        self.bump();
        self.bridge_id = self.revision.to_string();
        // Tauri can still deliver queued frames on a retained IPC channel.
        // Use fresh wire channels so the renderer can drop those old frames.
        for (label, lease) in &mut self.channels {
            lease.channel_id = self.mux.assign_channel(label.clone());
        }
        self.enqueue_reopens()
    }
    pub fn send_on_bridge(
        &mut self,
        label: &str,
        id: &str,
        bridge_id: &str,
        frame: &[u8],
    ) -> Result<(), IpcError> {
        // Check both identities and enqueue under the same connection lock.
        // A late invoke must never write or cancel the replacement bridge.
        if !self.open || self.bridge_id != bridge_id {
            return Err(IpcError::new("만료된 브리지 연결"));
        }
        self.send(label, id, frame)
    }
    fn send<'a>(
        &mut self,
        label: &str,
        id: &str,
        frame: impl Into<Cow<'a, [u8]>>,
    ) -> Result<(), IpcError> {
        let (label, _) = self
            .channels
            .get_key_value(label)
            .filter(|(_, lease)| lease.id == id)
            .ok_or_else(|| IpcError::new("만료된 화면 연결"))?;
        let frame = frame.into();
        if !FrameSplitter::is_single_frame(&frame).map_err(|e| IpcError::new(e.to_string()))? {
            return Err(IpcError::new("완전한 프레임 하나가 필요합니다"));
        }
        let mut frame = frame.into_owned();
        self.mux
            .outbound(label, &mut frame)
            .map_err(|e| IpcError::new(e.to_string()))?;
        self.enqueue(frame)
    }
    pub fn enqueue_reopens(&mut self) -> Result<(), IpcError> {
        // The bridge writes bytes, so existing small control frames can share
        // one queue slot without changing their wire order or framing.
        let bytes = self.mux.reopen_all().concat();
        if bytes.is_empty() {
            return Ok(());
        }
        self.enqueue(bytes)
    }
    pub fn enqueue(&mut self, frame: Vec<u8>) -> Result<(), IpcError> {
        if self.open
            && self
                .writer
                .as_ref()
                .is_some_and(|tx| tx.try_send(frame).is_ok())
        {
            return Ok(());
        }
        self.open = false;
        self.active_distro = None;
        self.writer = None;
        self.cancel.cancel();
        self.bump();
        Err(IpcError::new(
            "브리지 연결이 닫혔거나 전송 큐가 가득 찼습니다",
        ))
    }
    pub fn close_generation(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.writer = None;
        self.open = false;
        self.active_distro = None;
        self.bump();
        true
    }
}
