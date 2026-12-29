//! Windows 앱의 창과 데몬 채널을 잇는 라우팅. JSON 본문은 해석하지 않는다.
use devbox_protocol::frame::{FrameCodec, FrameKind, HEADER_LEN};
pub use devbox_protocol::frame::{frame_channel, set_frame_channel};
use devbox_protocol::message::{Control, control_frame};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;
use tokio_util::codec::Encoder;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MuxError {
    #[error("window has no open channel")]
    UnknownWindow,
    #[error("frame is shorter than its header")]
    ShortFrame,
    #[error("malformed frame stream: {0}")]
    Malformed(String),
}

pub struct Mux<K> {
    by_key: HashMap<K, u32>,
    by_channel: HashMap<u32, K>,
    next: u32,
}

impl<K: Eq + Hash + Clone> Default for Mux<K> {
    fn default() -> Self {
        Self::new()
    }
}

fn control_bytes(channel: u32, c: &Control) -> Vec<u8> {
    let mut out = bytes::BytesMut::new();
    FrameCodec::default()
        .encode(control_frame(channel, c), &mut out)
        .expect("control frames are small");
    out.to_vec()
}

impl<K: Eq + Hash + Clone> Mux<K> {
    pub fn new() -> Self {
        Self {
            by_key: HashMap::new(),
            by_channel: HashMap::new(),
            next: 1,
        }
    }

    /// 창에 새 채널을 준다. 이미 열린 창이면(새로 고침) 옛 채널을 먼저 닫는다.
    pub fn open(&mut self, key: K) -> (u32, Vec<Vec<u8>>) {
        let mut frames = Vec::new();
        if let Some(&old) = self.by_key.get(&key) {
            frames.push(control_bytes(old, &Control::ChannelClose));
        }
        let ch = self.assign_channel(key);
        frames.push(control_bytes(ch, &Control::ChannelOpen));
        (ch, frames)
    }

    /// 새 브리지에는 이전 채널이 없다. 닫기 프레임 없이 번호만 다시 배정한다.
    pub fn assign_channel(&mut self, key: K) -> u32 {
        // Keep the old number reserved until a new one is selected, even on wrap.
        while self.by_channel.contains_key(&self.next) {
            self.next = self.next.wrapping_add(1).max(1);
        }
        let ch = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        if let Some(old) = self.by_key.insert(key.clone(), ch) {
            self.by_channel.remove(&old);
        }
        self.by_channel.insert(ch, key);
        ch
    }

    pub fn close(&mut self, key: &K) -> Option<Vec<u8>> {
        let ch = self.by_key.remove(key)?;
        self.by_channel.remove(&ch);
        Some(control_bytes(ch, &Control::ChannelClose))
    }

    pub fn outbound(&self, key: &K, frame: &mut [u8]) -> Result<(), MuxError> {
        let ch = *self.by_key.get(key).ok_or(MuxError::UnknownWindow)?;
        if set_frame_channel(frame, ch) {
            Ok(())
        } else {
            Err(MuxError::ShortFrame)
        }
    }

    pub fn inbound(&self, frame: &[u8]) -> Option<&K> {
        self.by_channel.get(&frame_channel(frame)?)
    }

    /// 데몬 재연결 뒤 열린 채널을 모두 다시 연다.
    pub fn reopen_all(&self) -> Vec<Vec<u8>> {
        let mut chans: Vec<u32> = self.by_channel.keys().copied().collect();
        chans.sort_unstable();
        chans
            .into_iter()
            .map(|c| control_bytes(c, &Control::ChannelOpen))
            .collect()
    }
}

/// 바이트 흐름을 완성된 프레임 단위로 자른다(본문은 해석하지 않음).
#[derive(Default)]
pub struct FrameSplitter {
    buf: Vec<u8>,
    poisoned: bool,
}

// 길이와 종류가 도착한 즉시 검증한다. 채널과 본문은 아직 없을 수 있다.
fn frame_size(data: &[u8]) -> Result<Option<usize>, MuxError> {
    let Some(prefix) = data.first_chunk::<4>() else {
        return Ok(None);
    };
    let len = u32::from_le_bytes(*prefix) as usize;
    if len < HEADER_LEN - 4 {
        return Err(MuxError::Malformed(format!("length {len}")));
    }
    let Some(&kind) = data.get(4) else {
        return Ok(None);
    };
    let Some(kind) = FrameKind::from_u8(kind) else {
        return Err(MuxError::Malformed(format!("kind {kind}")));
    };
    if len - (HEADER_LEN - 4) > kind.max_body() {
        return Err(MuxError::Malformed(format!("length {len}")));
    }
    Ok(Some(4 + len))
}

fn next_frame<'a>(data: &mut &'a [u8]) -> Result<Option<&'a [u8]>, MuxError> {
    let Some(size) = frame_size(data)? else {
        return Ok(None);
    };
    Ok(data.split_off(..size))
}

impl FrameSplitter {
    /// 본문 복사 없이 한 프레임인지 확인한다. 뒤따르는 잘못된 헤더도 오류로 보고한다.
    pub fn is_single_frame(mut data: &[u8]) -> Result<bool, MuxError> {
        let mut count = 0usize;
        while next_frame(&mut data)?.is_some() {
            count += 1;
        }
        Ok(count == 1 && data.is_empty())
    }

    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, MuxError> {
        if self.poisoned {
            return Err(MuxError::Malformed(
                "splitter stopped after an earlier malformed frame".into(),
            ));
        }
        self.split(data).inspect_err(|_| {
            self.poisoned = true;
            self.buf.clear();
        })
    }

    fn split(&mut self, mut data: &[u8]) -> Result<Vec<Vec<u8>>, MuxError> {
        const BRIDGE_READ: usize = 64 * 1024;
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            // 이전 조각의 길이와 종류까지만 채워 이번 입력의 경계를 찾는다.
            let n = 5usize.saturating_sub(self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..n]);
            data = &data[n..];
            let Some(size) = frame_size(&self.buf)? else {
                return Ok(out);
            };
            let Some((tail, rest)) = data.split_at_checked(size - self.buf.len()) else {
                let capacity = self.buf.capacity();
                if self.buf.len() + data.len() > capacity && capacity > size / 2 {
                    // 두 배로 늘리면 검증한 프레임 크기를 넘는 마지막 확장만 제한한다.
                    self.buf.reserve_exact(size - self.buf.len());
                }
                self.buf.extend_from_slice(data);
                return Ok(out);
            };
            // 버퍼가 브리지 한 번의 읽기 크기(64KiB) 이상이면 완성된 프레임과 함께 넘긴다.
            if self.buf.capacity() >= BRIDGE_READ {
                let mut frame = std::mem::take(&mut self.buf);
                frame.reserve_exact(tail.len());
                frame.extend_from_slice(tail);
                // 큐에 16개가 쌓여도 여유 공간의 합이 1MiB 이내가 되도록 한다.
                if frame.capacity() - frame.len() > BRIDGE_READ {
                    frame.shrink_to_fit();
                }
                out.push(frame);
            } else {
                out.push([&self.buf[..], tail].concat());
                self.buf.clear();
            }
            data = rest;
        }
        while let Some(frame) = next_frame(&mut data)? {
            out.push(frame.to_vec());
        }
        self.buf.extend_from_slice(data);
        Ok(out)
    }
}

#[derive(Default)]
pub struct Backoff {
    idx: usize,
}

impl Backoff {
    pub const DELAYS_MS: [u64; 5] = [200, 500, 1000, 2000, 5000];
    pub fn next_delay(&mut self) -> Duration {
        let d = Self::DELAYS_MS[self.idx.min(Self::DELAYS_MS.len() - 1)];
        self.idx = self.idx.saturating_add(1);
        Duration::from_millis(d)
    }
    pub fn reset(&mut self) {
        self.idx = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::BytesMut;
    use devbox_protocol::frame::{Frame, FrameCodec, FrameKind};
    use devbox_protocol::message::{Control, parse_json};
    use tokio_util::codec::{Decoder, Encoder};

    fn raw(kind: FrameKind, channel: u32, body: &[u8]) -> Vec<u8> {
        let mut out = BytesMut::new();
        FrameCodec::default()
            .encode(
                Frame {
                    kind,
                    channel,
                    body: bytes::Bytes::copy_from_slice(body),
                },
                &mut out,
            )
            .expect("encode fixture frame");
        out.to_vec()
    }
    fn decode(raw: &[u8]) -> Frame {
        FrameCodec::default()
            .decode(&mut BytesMut::from(raw))
            .expect("decode fixture frame")
            .expect("decode fixture frame")
    }

    #[test]
    fn windows_get_distinct_channels_and_open_frames() {
        let mut m = Mux::new();
        let (a, fa) = m.open("main");
        let (b, _) = m.open("popout");
        assert_ne!(a, b);
        assert_eq!(fa.len(), 1);
        let f = decode(&fa[0]);
        assert_eq!((f.kind, f.channel), (FrameKind::Control, a));
        assert_eq!(
            parse_json::<Control>(&f).expect("parse fixture message"),
            Control::ChannelOpen
        );
    }

    #[test]
    fn reopening_a_window_closes_its_old_channel_first() {
        let mut m = Mux::new();
        let (a, _) = m.open("main");
        let (a2, frames) = m.open("main");
        assert_ne!(a, a2);
        assert_eq!(frames.len(), 2);
        assert_eq!(
            parse_json::<Control>(&decode(&frames[0])).expect("parse fixture message"),
            Control::ChannelClose
        );
        assert_eq!(decode(&frames[0]).channel, a);
    }

    #[test]
    fn rewrites_outbound_and_routes_inbound_by_header_only() {
        let mut m = Mux::new();
        let (a, _) = m.open("main");
        let mut out = raw(FrameKind::Json, 0, b"{\"not\":\"parsed\"");
        m.outbound(&"main", &mut out)
            .expect("route fixture outbound frame");
        assert_eq!(frame_channel(&out), Some(a));
        assert_eq!(m.inbound(&out), Some(&"main"));
        assert!(
            m.outbound(&"ghost", &mut raw(FrameKind::Json, 0, b"{}"))
                .is_err()
        );
    }

    #[test]
    fn close_returns_a_close_frame_and_forgets_routing() {
        let mut m = Mux::new();
        let (a, _) = m.open("main");
        let f = m.close(&"main").expect("close fixture channel");
        assert_eq!(decode(&f).channel, a);
        assert_eq!(m.inbound(&raw(FrameKind::Json, a, b"{}")), None);
        assert!(m.close(&"main").is_none());
    }

    #[test]
    fn reopen_all_lists_every_open_channel() {
        let mut m = Mux::new();
        m.open("a");
        m.open("b");
        assert_eq!(m.reopen_all().len(), 2);
    }

    #[test]
    fn splitter_skips_scratch_space_for_complete_frames() {
        let mut s = FrameSplitter {
            buf: Vec::with_capacity(64),
            ..Default::default()
        };
        let capacity = s.buf.capacity();
        let first = raw(FrameKind::Json, 1, b"{}");
        let second = raw(FrameKind::Stream, 2, &[0, 1, 2]);
        let bytes = [first.as_slice(), second.as_slice()].concat();
        assert_eq!(s.push(&bytes).expect("complete frames"), [first, second]);
        assert!(s.buf.is_empty());
        assert_eq!(s.buf.capacity(), capacity);
    }

    #[test]
    fn splitter_reassembles_frames_across_reads() {
        let mut s = FrameSplitter::default();
        let mut stream = raw(FrameKind::Json, 1, b"{}");
        stream.extend(raw(FrameKind::Stream, 2, &[0, 0, 0, 1, 0, 9, 9]));
        let (left, right) = stream.split_at(7);
        assert!(s.push(left).expect("split fixture frame bytes").is_empty());
        let frames = s.push(right).expect("split fixture frame bytes");
        assert_eq!(frames.len(), 2);
        assert_eq!(frame_channel(&frames[1]), Some(2));
        assert!(s.push(&[0, 0, 0, 0]).is_err());
    }

    #[test]
    fn backoff_follows_the_design_schedule() {
        let mut b = Backoff::default();
        let ms: Vec<u128> = (0..7).map(|_| b.next_delay().as_millis()).collect();
        assert_eq!(ms, vec![200, 500, 1000, 2000, 5000, 5000, 5000]);
        b.reset();
        assert_eq!(b.next_delay().as_millis(), 200);
    }

    #[test]
    fn wrapping_channel_ids_skip_active_channels_and_zero() {
        let mut m = Mux::new();
        let (first, _) = m.open("first");
        m.next = u32::MAX;
        assert_eq!(m.open("last").0, u32::MAX);
        let (wrapped, _) = m.open("wrapped");
        assert_eq!((first, wrapped), (1, 2));
        assert_eq!(
            m.inbound(&raw(FrameKind::Json, first, b"{}")),
            Some(&"first")
        );
    }

    #[test]
    fn reassigning_a_wrapped_channel_skips_its_previous_number_and_other_windows() {
        let mut m = Mux::new();
        let (first, _) = m.open("main");
        let (other, _) = m.open("other");
        m.next = first;
        let fresh = m.assign_channel("main");
        assert_ne!(first, fresh);
        assert_ne!(other, fresh);
        assert_eq!(m.inbound(&raw(FrameKind::Json, first, b"{}")), None);
        assert_eq!(
            m.inbound(&raw(FrameKind::Json, fresh, b"{}")),
            Some(&"main")
        );
        assert_eq!(
            m.inbound(&raw(FrameKind::Json, other, b"{}")),
            Some(&"other")
        );
    }

    #[test]
    fn routing_preserves_payload_and_short_frames() {
        let mut m = Mux::new();
        m.open("main");
        for kind in [FrameKind::Json, FrameKind::Stream, FrameKind::Control] {
            let mut frame = raw(kind, 0, &[0, 255, 3, 7]);
            let original = frame.clone();
            m.outbound(&"main", &mut frame)
                .expect("route fixture outbound frame");
            assert_eq!(&frame[..5], &original[..5]);
            assert_eq!(&frame[9..], &original[9..]);
        }
        for len in 0..HEADER_LEN {
            let mut short = vec![255; len];
            assert_eq!(m.outbound(&"main", &mut short), Err(MuxError::ShortFrame));
            assert_eq!(short, vec![255; len]);
            assert_eq!(m.inbound(&short), None);
        }
    }

    #[test]
    fn splitter_finishes_a_fragment_before_complete_frames_and_a_partial_tail() {
        let mut s = FrameSplitter::default();
        let first = raw(FrameKind::Json, 1, b"{}");
        let second = raw(FrameKind::Control, 2, b"");
        let third = raw(FrameKind::Stream, 3, &[0, 1, 2, 3, 4]);
        for byte in &first[..6] {
            assert!(s.push(&[*byte]).expect("partial prefix").is_empty());
        }
        let middle = [&first[6..], &second[..], &third[..4]].concat();
        assert_eq!(s.push(&middle).expect("mixed frames"), [first, second]);
        assert_eq!(&s.buf[..], &third[..4]);
        assert_eq!(s.push(&third[4..]).expect("last frame"), [third]);
    }

    #[test]
    fn splitter_releases_large_scratch_space_and_keeps_the_next_frames_in_order() {
        const READ: usize = 64 * 1024;
        let mut s = FrameSplitter::default();
        let large = raw(FrameKind::Json, 1, &vec![42; 2 * READ]);
        let small = raw(FrameKind::Json, 2, b"{}");
        for chunk in large[..2 * READ].chunks(READ) {
            assert!(s.push(chunk).expect("partial frame").is_empty());
        }
        assert!(s.buf.capacity() > READ);
        let tail = [&large[2 * READ..], &small[..]].concat();
        let frames = s.push(&tail).expect("large frame and a small frame");
        assert_eq!(frames, [large, small.clone()]);
        assert!(s.buf.capacity() <= READ);
        assert_eq!(s.push(&small).expect("next read"), [small]);
    }

    #[test]
    fn splitter_releases_one_full_read_after_finishing_a_stream_frame() {
        const READ: usize = 64 * 1024;
        let mut s = FrameSplitter::default();
        let kind = FrameKind::Stream;
        let stream = raw(kind, 1, &vec![42; kind.max_body()]);
        assert_eq!(stream.len(), READ + 14);
        let next = raw(FrameKind::Json, 2, b"{}");
        assert!(s.push(&stream[..READ]).expect("first read").is_empty());
        assert_eq!(s.buf.len(), READ);
        let rest = [&stream[READ..], &next[..]].concat();
        assert_eq!(
            s.push(&rest).expect("stream and next frame"),
            [stream, next]
        );
        assert_eq!(s.buf.capacity(), 0);
    }

    #[test]
    fn splitter_grows_on_demand_without_overshooting_a_large_frame() {
        const READ: usize = 64 * 1024;
        let size = 9 * 1024 * 1024 + HEADER_LEN;
        let mut header = [0; HEADER_LEN];
        header[..4].copy_from_slice(&((size - 4) as u32).to_le_bytes());
        header[4] = FrameKind::Json as u8;
        let mut s = FrameSplitter::default();
        assert!(s.push(&header).expect("header").is_empty());
        assert!(s.buf.capacity() <= READ);
        let body = vec![42; READ];
        let first = &body[..READ - HEADER_LEN];
        assert!(s.push(first).expect("first read").is_empty());
        assert!(s.buf.capacity() <= READ);
        for _ in 1..size / READ {
            assert!(s.push(&body).expect("partial frame").is_empty());
            let capacity = s.buf.capacity();
            let limit = size.min(2 * s.buf.len());
            assert!(capacity <= limit, "scratch buffer grew to {capacity} bytes");
        }
        let frames = s.push(&body[..HEADER_LEN]).expect("last bytes");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].len(), size);
        assert!(s.buf.capacity() <= READ);
    }

    #[test]
    fn splitter_bounds_spare_capacity_of_a_queued_large_frame() {
        const READ: usize = 64 * 1024;
        let mut s = FrameSplitter::default();
        let frame = raw(FrameKind::Json, 1, &vec![42; 9 * 1024 * 1024]);
        let mut frames = Vec::new();
        for chunk in frame.chunks(READ) {
            frames.extend(s.push(chunk).expect("large frame"));
        }
        assert_eq!(frames, [frame]);
        let spare = frames[0].capacity() - frames[0].len();
        assert!(spare <= READ, "queued frame retains {spare} extra bytes");
    }

    #[test]
    fn splitter_rejects_bad_headers_and_stays_poisoned() {
        let mut bad: Vec<Vec<u8>> = (0u32..5).map(|n| n.to_le_bytes().to_vec()).collect();
        bad.push(vec![5, 0, 0, 0, 255]);
        for kind in [FrameKind::Json, FrameKind::Stream, FrameKind::Control] {
            let mut oversized = ((5 + kind.max_body() + 1) as u32).to_le_bytes().to_vec();
            oversized.push(kind as u8);
            bad.push(oversized);
        }
        for header in bad {
            let error = FrameSplitter::is_single_frame(&header).expect_err("bad header");
            assert!(matches!(error, MuxError::Malformed(_)));
            for boundary in 0..header.len() {
                let mut s = FrameSplitter::default();
                let (left, right) = header.split_at(boundary);
                assert!(s.push(left).expect("partial header").is_empty());
                assert_eq!(s.push(right).expect_err("bad header"), error);
                assert!(s.buf.is_empty());
                assert!(s.push(&raw(FrameKind::Json, 1, b"{}")).is_err());
                assert!(s.push(&[]).is_err());
            }
        }
    }

    #[test]
    fn splitter_preserves_bytes_at_every_boundary_and_kind_limit() {
        for kind in [FrameKind::Json, FrameKind::Stream, FrameKind::Control] {
            let frame = raw(kind, 7, &[255, 0, 1]);
            for boundary in 0..=frame.len() {
                assert_eq!(
                    FrameSplitter::is_single_frame(&frame[..boundary]),
                    Ok(boundary == frame.len())
                );
                let mut s = FrameSplitter::default();
                let mut frames = s
                    .push(&frame[..boundary])
                    .expect("split fixture frame bytes");
                frames.extend(
                    s.push(&frame[boundary..])
                        .expect("split fixture frame bytes"),
                );
                assert_eq!(frames, vec![frame.clone()]);
            }
            let frame = raw(kind, 8, &vec![0; kind.max_body()]);
            assert_eq!(FrameSplitter::is_single_frame(&frame), Ok(true));
            assert_eq!(
                FrameSplitter::default()
                    .push(&frame)
                    .expect("split fixture frame bytes"),
                vec![frame]
            );
        }
    }

    #[test]
    fn backoff_counter_saturates() {
        let mut b = Backoff { idx: usize::MAX };
        assert_eq!(b.next_delay().as_millis(), 5000);
        assert_eq!(b.next_delay().as_millis(), 5000);
        b.reset();
        assert_eq!(b.next_delay().as_millis(), 200);
    }
}
