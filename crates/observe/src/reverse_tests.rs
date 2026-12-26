use super::*;

fn source() -> LogSource {
    LogSource::Run {
        attempt_id: None,
        run_id: "fixture".into(),
    }
}
fn reader(path: &std::path::Path, before: Option<&SourceCursor>) -> Reverse {
    Reverse::open(path.into(), source(), LogStream::Stdout, before).expect("open owned file")
}
fn absent() -> Filter {
    Filter::new(LogFilter {
        text: Some("needle".into()),
        ..Default::default()
    })
    .expect("text filter")
}

#[test]
fn reverse_uses_the_scan_budget_for_unique_bytes_including_short_rows() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    for width in [80, 800] {
        let line = "a".repeat(width - 1) + "\n";
        let bytes = 800 * 1024;
        std::fs::write(&path, line.repeat(bytes / width)).expect("write");
        let mut input = reader(&path, None);
        assert!(
            input
                .head(&absent(), &CancellationToken::new())
                .expect("scan")
                .is_none()
        );
        assert_eq!(
            input.cursor.offset, 0,
            "must finish {width}-byte rows in one request"
        );
        assert_eq!(input.scanned, bytes as u64, "no rereads");
    }
}

async fn matching_page(
    paths: &[&PathBuf],
    before: Option<SearchCursor>,
    limit: u32,
) -> SearchResult {
    let sources: Vec<_> = paths
        .iter()
        .map(|path| ResolvedSource {
            source: LogSource::Run {
                attempt_id: None,
                run_id: path
                    .file_name()
                    .expect("filename")
                    .to_string_lossy()
                    .into_owned(),
            },
            path: Some((*path).clone()),
        })
        .collect();
    search(
        SearchLogs {
            sources: sources.iter().map(|input| input.source.clone()).collect(),
            query: "needle".into(),
            regex: false,
            before,
            limit,
        },
        sources,
        vec![],
        PathBuf::new(),
        CancellationToken::new(),
    )
    .await
    .expect("search page")
}

#[tokio::test]
async fn reverse_full_page_does_not_prefetch_unrequested_history() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    let prefix = "other data\n".repeat(3000);
    std::fs::write(&path, format!("{prefix}needle")).expect("write");
    let first = matching_page(&[&path], None, 1).await;
    assert_eq!(first.items.len(), 1);
    assert_eq!(
        first.next_cursor.as_ref().map(|c| c.sources[0].offset),
        Some(prefix.len() as u64)
    );
    let next = matching_page(&[&path], first.next_cursor, 1).await;
    assert!(next.items.is_empty() && next.next_cursor.is_none());
}

#[tokio::test]
async fn reverse_dense_rows_yield_a_cursor_before_the_next_source_can_overtake() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    let other = dir.path().join("other");
    let recent = "2026-01-01T00:00:02Z\to\tneedle newer\n";
    let old = "2026-01-01T00:00:01Z\to\tneedle older\n";
    std::fs::write(&path, format!("{recent}{}", "\n".repeat(65_536))).expect("write");
    std::fs::write(&other, old).expect("write");
    let first = matching_page(&[&path, &other], None, 10).await;
    assert!(first.items.is_empty());
    let cursor = first.next_cursor.expect("progress");
    assert_eq!(cursor.sources[0].offset, recent.len() as u64);
    assert_eq!(cursor.sources[1].offset, old.len() as u64);
    let next = matching_page(&[&path, &other], Some(cursor), 10).await;
    assert!(next.next_cursor.is_none());
    assert_eq!(
        next.items
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        ["needle newer", "needle older"]
    );
}

#[test]
fn reverse_spends_the_whole_budget_then_resumes_with_a_stable_boundary() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    let content =
        "needle\n".to_owned() + &("a".repeat(1023) + "\n").repeat(SCAN_BYTES as usize / 1024);
    std::fs::write(&path, content).expect("write");
    let mut first = reader(&path, None);
    let token = CancellationToken::new();
    let query = absent();
    assert!(first.head(&query, &token).expect("scan").is_none());
    assert_eq!(first.cursor.offset, 7);
    let mut second = reader(&path, Some(&first.cursor));
    let (position, line) = second.head(&query, &token).expect("resume").expect("match");
    assert_eq!((position, line.text.as_str()), (0, "needle"));
}

#[test]
fn reverse_handles_adjacent_delimiters_unicode_and_cancellation_on_cached_data() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    for size in [0, 1, 8189, 8190, 8191, 8192, 8193, 16383] {
        let long = "a".repeat(size) + "가";
        let content = format!("\nfirst\r\n\n{long}\n🚀");
        std::fs::write(&path, &content).expect("write");
        let mut input = reader(&path, None);
        for expected in ["🚀", &long, "", "first", ""] {
            let (pos, item) = input
                .previous(&CancellationToken::new())
                .expect("read")
                .expect("row");
            assert_eq!(item.text, expected);
            assert!(pos < input.cursor.offset);
            input.cursor.offset = pos;
            if pos > 0 {
                let cancel = CancellationToken::new();
                cancel.cancel();
                assert!(
                    input.previous(&cancel).is_err(),
                    "cancel even within the same block"
                );
            }
        }
        assert_eq!(input.cursor.offset, 0);
        assert_eq!(input.scanned, content.len() as u64);
    }
}

#[tokio::test]
async fn reverse_page_accounts_for_json_escaping_and_never_loses_a_deferred_row() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("run");
    let lines: Vec<_> = (0..220)
        .map(|i| format!("{i}-{}", "\u{1}💡\\\"".repeat(550)))
        .collect();
    std::fs::write(&path, lines.join("\n")).expect("write");
    let mut before = None;
    let mut found = vec![];
    for _ in 0..10 {
        let prev = before
            .as_ref()
            .map(|c: &SearchCursor| c.sources[0].offset)
            .unwrap_or(u64::MAX);
        let page = search(
            SearchLogs {
                sources: vec![source()],
                query: "".into(),
                regex: false,
                before,
                limit: 256,
            },
            vec![ResolvedSource {
                source: source(),
                path: Some(path.clone()),
            }],
            vec![],
            PathBuf::new(),
            CancellationToken::new(),
        )
        .await
        .expect("page");
        assert!(serde_json::to_vec(&page).expect("encoded").len() <= PAGE_BYTES);
        assert!(!page.items.is_empty());
        found.extend(page.items.into_iter().map(|item| item.text));
        before = page.next_cursor;
        if let Some(cursor) = &before {
            assert!(cursor.sources[0].offset < prev);
        } else {
            break;
        }
    }
    assert!(before.is_none());
    assert_eq!(found.len(), lines.len());
    assert!(
        found.iter().eq(lines.iter().rev()),
        "wrong order or repeated record"
    );
}

#[test]
fn reverse_search_reads_the_invocation_even_without_a_marker_in_the_page() {
    let temp = tempfile::tempdir().expect("log");
    let path = temp.path().join("run.log");
    std::fs::write(
        &path,
        "2026-01-01T00:00:00Z\t@older\to\tneedle\n2026-01-01T00:00:01Z\t@new\to\tneedle\n",
    )
    .expect("log");
    let mut input = reader(&path, None);
    let found = input
        .head(&absent(), &CancellationToken::new())
        .expect("scan")
        .expect("match");
    assert!(matches!(&found.1.src,LogSource::Run{attempt_id:Some(id),..} if id=="new"));
}
