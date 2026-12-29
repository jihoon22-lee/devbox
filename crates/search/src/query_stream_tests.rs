use super::*;
use devbox_protocol::frame::Frame;
use devbox_protocol::stream::{Credit, STREAM_WINDOW, StreamSink, parse_stream};
use std::pin::Pin;

struct Sink(mpsc::UnboundedSender<Vec<u8>>);

impl StreamSink for Sink {
    fn push(&self, frame: Frame) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async move {
            let (_, flags, data) = parse_stream(&frame.body).expect("valid stream frame");
            assert_eq!(flags, 0);
            self.0.send(data.to_vec()).is_ok()
        })
    }
}

fn stream() -> (StreamTx, mpsc::UnboundedReceiver<Vec<u8>>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let credit = Arc::new(Credit::new(STREAM_WINDOW));
    (
        StreamTx::new(1, 0, credit, Arc::new(Sink(tx)), CancellationToken::new()),
        rx,
    )
}

fn chunk(rev: usize) -> SearchChunk {
    SearchChunk {
        scope: Scope::Files,
        rev: rev.to_string(),
        items: vec![],
        truncated: false,
        done: false,
        warnings: vec![],
    }
}

fn jsonl(chunks: &[SearchChunk]) -> Vec<u8> {
    let mut data = vec![];
    for chunk in chunks {
        serde_json::to_writer(&mut data, chunk).expect("fixture JSON");
        data.push(b'\n');
    }
    data
}

async fn frames(chunks: &[SearchChunk], files_only: bool) -> Vec<Vec<u8>> {
    let (tx, mut rx) = mpsc::channel(chunks.len());
    for chunk in chunks {
        tx.try_send(chunk.clone()).expect("fixture queue");
    }
    drop(tx);
    let (out, mut frames) = stream();
    write_chunks(&out, &mut rx, files_only).await;
    std::iter::from_fn(|| frames.try_recv().ok()).collect()
}

#[tokio::test]
async fn six_ready_file_chunks_use_two_frames_without_changing_json_lines() {
    let mut chunks: Vec<_> = (0..6).map(chunk).collect();
    chunks[5].truncated = true;
    chunks[5].done = true;
    chunks[5].warnings.push(SearchWarning::ListingUnavailable);
    let data = frames(&chunks, true).await;
    assert_eq!(data.len(), 2);
    assert_eq!(data[0], jsonl(&chunks[..4]));
    assert_eq!(data[1], jsonl(&chunks[4..]));
}

#[tokio::test]
async fn mixed_scopes_keep_one_write_per_chunk() {
    let mut chunks: Vec<_> = (0..4).map(chunk).collect();
    chunks[0].scope = Scope::Notes;
    chunks[3].scope = Scope::Code;
    assert_eq!(
        frames(&chunks, false).await,
        chunks.chunks(1).map(jsonl).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn only_single_oversized_lines_cross_frame_boundaries() {
    let mut chunks: Vec<_> = (0..4).map(chunk).collect();
    let padding = MAX_STREAM_CHUNK - jsonl(&chunks[..2]).len();
    chunks[1].rev.push_str(&"1".repeat(padding));
    assert_eq!(frames(&chunks[..2], true).await, [jsonl(&chunks[..2])]);
    chunks[1].rev.push('1');
    chunks[2].rev = "2".repeat(MAX_STREAM_CHUNK);
    let data = frames(&chunks, true).await;
    assert_eq!(data.len(), 5);
    assert_eq!(data[0], jsonl(&chunks[..1]));
    assert_eq!(data[1], jsonl(&chunks[1..2]));
    assert_eq!(data[2].len(), MAX_STREAM_CHUNK);
    assert_eq!(data[2..4].concat(), jsonl(&chunks[2..3]));
    assert_eq!(data[4], jsonl(&chunks[3..]));
}

#[tokio::test]
async fn first_file_chunk_is_written_before_waiting_for_more() {
    let (tx, mut rx) = mpsc::channel(4);
    tx.try_send(chunk(1)).expect("fixture queue");
    let (out, mut frames) = stream();
    tokio::select! {
        biased;
        _ = write_chunks(&out, &mut rx, true) => panic!("producer is still open"),
        _ = std::future::ready(()) => {}
    }
    assert_eq!(
        frames.try_recv().expect("immediate write"),
        jsonl(&[chunk(1)])
    );
}

#[tokio::test]
async fn failed_write_stops_reading_the_queue() {
    let (tx, mut rx) = mpsc::channel(6);
    for rev in 0..6 {
        tx.try_send(chunk(rev)).expect("fixture queue");
    }
    drop(tx);
    let (out, frames) = stream();
    drop(frames);
    write_chunks(&out, &mut rx, true).await;
    assert!(out.closed().is_cancelled());
    assert!(rx.len() >= 2);
}
