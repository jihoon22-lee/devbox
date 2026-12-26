use crate::*;
use devbox_protocol::{
    Ctx,
    frame::Frame,
    stream::{
        Credit, FLAG_FIN, StreamEnds, StreamError, StreamOpener, StreamSink, StreamTx, parse_stream,
    },
};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
#[derive(Default)]
struct Sink(Mutex<Vec<Frame>>);
impl StreamSink for Sink {
    fn push(&self, frame: Frame) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        self.0.lock().expect("fixture result").push(frame);
        Box::pin(async { true })
    }
}
pub(crate) struct Open {
    sink: Arc<Sink>,
    pub credit: Arc<Credit>,
    pub closed: CancellationToken,
}
impl Open {
    pub fn new(credit: u32) -> Arc<Self> {
        Arc::new(Self {
            sink: Arc::default(),
            credit: Arc::new(Credit::new(credit)),
            closed: CancellationToken::new(),
        })
    }
    pub fn ctx(self: &Arc<Self>) -> Ctx {
        Ctx {
            channel: 0,
            cancel: CancellationToken::new(),
            streams: Some(self.clone()),
        }
    }
    pub fn data(&self) -> Vec<u8> {
        self.sink
            .0
            .lock()
            .expect("fixture result")
            .iter()
            .flat_map(|f| parse_stream(&f.body).expect("fixture value").2.to_vec())
            .collect()
    }
    pub fn finished(&self) -> bool {
        self.sink
            .0
            .lock()
            .expect("fixture result")
            .iter()
            .any(|f| parse_stream(&f.body).expect("fixture value").1 == FLAG_FIN)
    }
}
impl StreamOpener for Open {
    fn open(&self) -> Result<StreamEnds, StreamError> {
        let (_, input) = tokio::sync::mpsc::channel(1);
        Ok(StreamEnds {
            id: 1,
            tx: StreamTx::new(
                1,
                0,
                self.credit.clone(),
                self.sink.clone(),
                self.closed.clone(),
            ),
            input,
        })
    }
}
pub(crate) async fn until(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("condition deadline");
}
#[tokio::test]
async fn open_returns_with_zero_credit_and_does_not_prefetch_more_heads() {
    let temp = tempfile::tempdir().expect("fixture result");
    let path = temp.path().join("log");
    std::fs::write(&path, ("x".repeat(100 * 1024) + "\n").repeat(100)).expect("fixture result");
    let service = ObserveService::default();
    let open = Open::new(0);
    let source = LogSource::File {
        path: path.display().to_string(),
    };
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        service.open(
            open.ctx(),
            OpenLogs {
                sources: vec![source.clone()],
                from: LogFrom::Offset { offset: 0 },
                filter: None,
            },
            vec![ResolvedSource {
                source,
                path: Some(path),
            }],
            vec![temp.path().into()],
        ),
    )
    .await
    .expect("fixture result")
    .expect("fixture result");
    assert_eq!(result.stream_id, 1);
    until(|| service.file_bytes_read() > 0).await;
    tokio::time::sleep(Duration::from_millis(25)).await;
    let read = service.file_bytes_read();
    assert!(read <= 108 * 1024, "{read}");
    assert!(open.data().is_empty());
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert_eq!(service.file_bytes_read(), read);
    open.closed.cancel();
    service.shutdown().await;
}

#[tokio::test]
async fn follows_allowed_symlink_target_append_and_replaces_watch_parent() {
    use std::io::Write;
    let temp = tempfile::tempdir().expect("fixture result");
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    std::fs::create_dir(&a).expect("fixture result");
    std::fs::create_dir(&b).expect("fixture result");
    let first = a.join("log");
    let second = b.join("log");
    let link = temp.path().join("link");
    std::fs::write(&first, b"first\n").expect("fixture result");
    std::fs::write(&second, b"second\n").expect("fixture result");
    std::os::unix::fs::symlink(&first, &link).expect("fixture result");
    let service = ObserveService::default();
    let open = Open::new(256 * 1024);
    let source = LogSource::File {
        path: link.display().to_string(),
    };
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![source.clone()],
                from: LogFrom::Offset { offset: 0 },
                filter: None,
            },
            vec![ResolvedSource {
                source,
                path: Some(link.clone()),
            }],
            vec![temp.path().into()],
        )
        .await
        .expect("fixture result");
    until(|| String::from_utf8_lossy(&open.data()).contains("first")).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&first)
        .expect("fixture result")
        .write_all(b"first-append\n")
        .expect("fixture result");
    until(|| String::from_utf8_lossy(&open.data()).contains("first-append")).await;
    std::fs::remove_file(&link).expect("fixture result");
    std::os::unix::fs::symlink(&second, &link).expect("fixture result");
    until(|| String::from_utf8_lossy(&open.data()).contains("second")).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&second)
        .expect("fixture result")
        .write_all(b"second-append\n")
        .expect("fixture result");
    until(|| String::from_utf8_lossy(&open.data()).contains("second-append")).await;
    open.closed.cancel();
    service.shutdown().await;
}

#[tokio::test]
async fn coalesces_filtered_bursts_after_the_first_match_in_merge_order() {
    use devbox_protocol::frame::MAX_STREAM_CHUNK;
    let temp = tempfile::tempdir().expect("fixture");
    let mut runs = vec![];
    for id in ["a", "b"] {
        let path = temp.path().join(id);
        let mut data = String::from("2026-01-01T00:00:00Z\te\tignored\n");
        for i in 0..500 {
            data.push_str(&format!("2026-01-01T00:00:01.{i:03}Z\to\t한{id}{i}\n"));
        }
        std::fs::write(&path, data).expect("write run");
        runs.push(ResolvedSource {
            source: LogSource::Run {
                attempt_id: None,
                run_id: id.into(),
            },
            path: Some(path),
        });
    }
    let open = Open::new(256 * 1024);
    let service = ObserveService::default();
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: runs.iter().map(|run| run.source.clone()).collect(),
                from: LogFrom::Offset { offset: 0 },
                filter: Some(LogFilter {
                    streams: Some(vec![LogStream::Stdout]),
                    ..Default::default()
                }),
            },
            runs,
            vec![],
        )
        .await
        .expect("open stream");
    // The final partial frame must arrive without another file event.
    until(|| String::from_utf8_lossy(&open.data()).contains("한b499")).await;
    service.shutdown().await;
    let data = open.data();
    assert_eq!(data.last(), Some(&b'\n'));
    let lines: Vec<LogLine> = std::str::from_utf8(&data)
        .expect("utf8")
        .lines()
        .map(|row| serde_json::from_str(row).expect("ndjson"))
        .collect();
    assert_eq!(lines.len(), 1000);
    for (i, line) in lines.iter().enumerate() {
        let id = if i % 2 == 0 { "a" } else { "b" };
        assert_eq!(line.text, format!("한{id}{}", i / 2));
        assert_eq!(
            line.src,
            LogSource::Run {
                attempt_id: None,
                run_id: id.into()
            }
        );
    }
    let frames = open.sink.0.lock().expect("frames");
    let bodies: Vec<_> = frames
        .iter()
        .map(|f| parse_stream(&f.body).expect("stream frame"))
        .filter_map(|(_, flags, body)| (flags != FLAG_FIN).then_some(body))
        .collect();
    assert_eq!(
        bodies[0],
        data.split_inclusive(|&b| b == b'\n').next().expect("first")
    );
    assert!(bodies.iter().all(|body| body.len() <= MAX_STREAM_CHUNK));
    assert!(bodies.len() < 100, "{} data frames", bodies.len());
}

#[tokio::test]
async fn mixed_burst_resumes_inside_utf8_across_credit_and_frame_limits() {
    use devbox_protocol::frame::MAX_STREAM_CHUNK;
    let temp = tempfile::tempdir().expect("fixture");
    let path = temp.path().join("run");
    let source = LogSource::Run {
        attempt_id: None,
        run_id: "a".into(),
    };
    let ts = "2026-01-01T00:00:00Z";
    let mut input = String::new();
    let mut expected = vec![];
    for text in [
        "first".into(),
        "\t\"second\"".into(),
        "한".repeat(60_000),
        "끝".into(),
    ] {
        input.push_str(&format!("{ts}\to\t{text}\n"));
        serde_json::to_writer(
            &mut expected,
            &LogLine {
                src: source.clone(),
                ts: ts.into(),
                stream: LogStream::Stdout,
                text,
            },
        )
        .expect("encode record");
        expected.push(b'\n');
    }
    std::fs::write(&path, input).expect("write fixture");
    let service = ObserveService::default();
    let open = Open::new(0);
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![source.clone()],
                from: LogFrom::Offset { offset: 0 },
                filter: None,
            },
            vec![ResolvedSource {
                source,
                path: Some(path),
            }],
            vec![],
        )
        .await
        .expect("open stream");
    until(|| service.file_bytes_read() > 0).await;
    assert!(open.data().is_empty());
    let first_han = expected.iter().position(|&b| b >= 0x80).expect("multibyte");
    let split = first_han + 3 * 25_000 + 1;
    assert!(std::str::from_utf8(&expected[..split]).is_err());
    open.credit.add(split as u32);
    until(|| open.data().len() >= split).await;
    assert_eq!(open.data(), &expected[..split]);
    open.credit.add((expected.len() - split) as u32);
    until(|| open.data().len() >= expected.len()).await;
    assert_eq!(open.data(), expected);
    open.closed.cancel();
    service.shutdown().await;
    let frames = open.sink.0.lock().expect("frames");
    assert!(
        frames
            .iter()
            .any(|f| parse_stream(&f.body).expect("frame").2.len() == MAX_STREAM_CHUNK)
    );
}
