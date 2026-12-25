use super::*;
use devbox_runtime::logfile::{Stream, Writer};
use std::os::unix::fs::MetadataExt;

#[tokio::test]
async fn live_run_rotation_preserves_writes_attempts_and_visible_markers_once() {
    let f = Fixture::start().await;
    let store = f.seed("rotation", "initial", "").await;
    let source = LogSource::Run {
        attempt_id: None,
        run_id: "rotation".into(),
    };
    let stream = f
        .client
        .open_stream(
            "logs.open",
            serde_json::json!({"sources":[source],"from":"tail"}),
        )
        .await
        .expect("open follow stream");
    let mut writer = Writer::with_limit(&store.log_path(), 768).expect("open writer");
    let mut expected = vec![];
    let mut seen = vec![];
    let mut markers = 0;
    let mut rotations = 0;
    for i in 0..16 {
        let before = std::fs::metadata(store.log_path())
            .expect("old inode")
            .ino();
        if i % 4 == 0 {
            let attempt = format!("test-{i}");
            writer.begin_attempt(&attempt).expect("new attempt");
            expected.push((LogStream::System, attempt_marker(&attempt)));
        }
        for _ in 0..2 {
            writer.write_line(Stream::Out, b"same").expect("stdout");
            expected.push((LogStream::Stdout, "same".to_owned()));
        }
        let end = format!("end-{i:02}");
        writer
            .write_line(Stream::Err, end.as_bytes())
            .expect("stderr");
        let bytes = stream
            .read_until(end.as_bytes(), Duration::from_secs(3))
            .await;
        expected.push((LogStream::Stderr, end));
        for row in bytes.split(|b| *b == b'\n').filter(|r| !r.is_empty()) {
            let line: LogLine = serde_json::from_slice(row).expect("log row");
            if line.stream == LogStream::System && line.text == "로그 크기 제한으로 회전했습니다"
            {
                markers += 1;
            } else {
                seen.push((line.stream, line.text));
            }
        }
        let after = std::fs::metadata(store.log_path())
            .expect("new inode")
            .ino();
        rotations += usize::from(before != after);
        assert_eq!(seen, expected, "after batch {i}");
        assert_eq!(markers, rotations);
    }
    assert!(markers > 1);
    let page = f
        .client
        .call::<LogsSearch>(&SearchLogs {
            sources: vec![source],
            query: "회전".into(),
            regex: false,
            before: None,
            limit: 1,
        })
        .await
        .expect("search current log");
    assert_eq!(page.items[0].text, "로그 크기 제한으로 회전했습니다");
    stream.close().await.expect("close");
    f.stop().await;
}
