use super::*;
use devbox_core::run_log::{LogLayout, ROTATION_NOTICE, Rotation, attempt_marker};
use std::{fs, os::unix::fs::MetadataExt};

fn row(stream: &str, text: &str) -> String {
    format!("2026-12-19T12:34:56.789Z\t{stream}\t{text}\n")
}
async fn open(path: &Path, run: bool, from: LogFrom) -> FileSource {
    let source = if run {
        LogSource::Run {
            attempt_id: None,
            run_id: "run".into(),
        }
    } else {
        LogSource::File {
            path: path.display().to_string(),
        }
    };
    FileSource::open(
        &ResolvedSource {
            source,
            path: Some(path.into()),
        },
        &[path.parent().expect("parent").into()],
        &from,
    )
    .await
    .expect("open fixture")
}
async fn collect(src: &mut FileSource) -> Vec<String> {
    let mut lines = vec![];
    while let Some(line) = src.next().await.expect("read") {
        lines.push(line.text);
    }
    lines
}
/// Deterministic records, including equal timestamps and repeated messages.
fn replace(path: &Path, start: u64, attempt: Option<(u64, &str)>, tail: &str) -> String {
    let old = fs::File::open(path).expect("old file");
    let meta = old.metadata().expect("old metadata");
    let layout = LogLayout::read(&old, &meta, |_| true).expect("layout");
    let next = path.with_extension("new");
    let fresh = fs::File::create(&next).expect("new file");
    let marker = Rotation {
        origin: layout.rotation.origin,
        inode: fresh.metadata().expect("new metadata").ino(),
        start,
        end: layout.position(meta.len()),
        attempt: attempt.map(|(n, _)| n),
    }
    .text();
    let mut contents = row("s", &marker);
    if let Some((_, a)) = attempt {
        contents.push_str(&row("s", &attempt_marker(a)));
    }
    contents.push_str(tail);
    fs::write(&next, &contents).expect("replace");
    fs::rename(&next, path).expect("rename");
    contents
}

#[tokio::test]
async fn buffered_run_drains_old_inode_before_marker_and_new_identical_writes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let first = row("o", "first");
    let old = first.clone() + &row("o", "unread") + &row("o", &"x".repeat(9000));
    let repeated = row("e", "same");
    fs::write(&path, old.clone() + &repeated.repeat(3)).expect("seed");
    let mut reader = open(&path, true, LogFrom::Offset { offset: 0 }).await;
    assert_eq!(
        reader.next().await.expect("read").expect("row").text,
        "first"
    );
    assert_eq!(reader.offset, 8192);
    replace(&path, old.len() as u64, None, &repeated.repeat(5));
    reader.refresh().await.expect("rotate");
    let lines = collect(&mut reader).await;
    assert_eq!(lines[0], "unread");
    assert_eq!(lines[1].len(), 9000);
    assert_eq!(
        &lines[2..],
        ["same", "same", "same", ROTATION_NOTICE, "same", "same"]
    );
    assert_eq!(reader.offset, fs::metadata(&path).expect("metadata").len());
}

#[tokio::test]
async fn tail_skips_restored_attempt_across_coalesced_rotations_but_keeps_new_attempts() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let attempt = row("s", &attempt_marker("same"));
    let old = attempt.clone() + &row("o", "old");
    let new = row("o", "new");
    fs::write(&path, &old).expect("seed");
    let mut reader = open(&path, true, LogFrom::Tail(Tail::Tail)).await;
    replace(
        &path,
        attempt.len() as u64,
        Some((0, "same")),
        &(row("o", "old") + &new),
    );
    replace(
        &path,
        old.len() as u64,
        Some((0, "same")),
        &(new + &attempt),
    );
    reader.refresh().await.expect("rotate");
    assert_eq!(
        collect(&mut reader).await,
        [ROTATION_NOTICE, "new", &attempt_marker("same")]
    );
}

#[tokio::test]
async fn external_files_and_replacements_with_changed_copies_preserve_every_row() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let duplicate = row("o", "same");
    fs::write(&path, duplicate.repeat(3)).expect("seed");
    let mut run = open(&path, true, LogFrom::Tail(Tail::Tail)).await;
    let mut external = open(&path, false, LogFrom::Tail(Tail::Tail)).await;
    let replacement = replace(
        &path,
        duplicate.len() as u64,
        None,
        &(duplicate.clone() + &row("o", "fake") + &duplicate),
    );
    run.refresh().await.expect("rotate");
    external.refresh().await.expect("rotate");
    assert_eq!(
        collect(&mut run).await,
        [ROTATION_NOTICE, "same", "fake", "same"]
    );
    assert_eq!(
        collect(&mut external).await,
        replacement.lines().collect::<Vec<_>>()
    );
    // A byte-for-byte copy has a distinct identity.
    let next = path.with_extension("copy");
    fs::copy(&path, &next).expect("copy");
    fs::rename(next, &path).expect("replace");
    run.refresh().await.expect("refresh copy");
    assert_eq!(
        collect(&mut run).await,
        [ROTATION_NOTICE, "same", "fake", "same"]
    );
}

#[tokio::test]
async fn incomplete_utf8_can_continue_only_when_the_fragment_was_retained() {
    for retained in [true, false] {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("run.log");
        let first = row("o", "before");
        let split = row("e", "prefix한");
        let completed = first.clone() + &split;
        let partial = &completed.as_bytes()[..completed.len() - 2];
        fs::write(&path, partial).expect("partial record");
        let mut reader = open(&path, true, LogFrom::Offset { offset: 0 }).await;
        assert_eq!(collect(&mut reader).await, ["before", "prefix"]);
        let after = row("o", "after");
        if retained {
            replace(&path, first.len() as u64, None, &(split + &after));
        } else {
            replace(&path, partial.len() as u64, None, &after);
        }
        reader.refresh().await.expect("rotate");
        let mut expected = vec![ROTATION_NOTICE];
        if retained {
            expected.push("한");
        }
        expected.push("after");
        assert_eq!(collect(&mut reader).await, expected);
    }
}

#[tokio::test]
async fn another_refresh_while_draining_keeps_each_opened_file_in_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let one = row("o", "one");
    let two = row("o", "two");
    fs::write(&path, &one).expect("seed");
    let mut reader = open(&path, true, LogFrom::Offset { offset: 0 }).await;
    replace(&path, one.len() as u64, None, &two);
    reader.refresh().await.expect("rotate");
    replace(
        &path,
        (one.len() + two.len()) as u64,
        None,
        &row("o", "three"),
    );
    reader.refresh().await.expect("rotate again");
    assert_eq!(
        collect(&mut reader).await,
        ["one", ROTATION_NOTICE, "two", ROTATION_NOTICE, "three"]
    );
}

#[tokio::test]
async fn a_restored_attempt_from_a_skipped_file_is_new_to_the_reader() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let attempt = row("s", &attempt_marker("same"));
    fs::write(&path, &attempt).expect("first invocation");
    let mut reader = open(&path, true, LogFrom::Tail(Tail::Tail)).await;
    let n = attempt.len() as u64;
    replace(&path, n, Some((0, "same")), &attempt);
    replace(&path, n * 2, Some((n, "same")), &row("o", "after"));
    reader.refresh().await.expect("rotate");
    assert_eq!(
        collect(&mut reader).await,
        [ROTATION_NOTICE, &attempt_marker("same"), "after"]
    );
}

#[tokio::test]
async fn legacy_rotation_notice_and_external_file_never_suppress_matching_content() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let line = row("o", "same");
    fs::write(&path, line.repeat(2)).expect("seed");
    let mut run = open(&path, true, LogFrom::Tail(Tail::Tail)).await;
    let mut external = open(&path, false, LogFrom::Tail(Tail::Tail)).await;
    let contents = replace(&path, line.len() as u64, None, &line.repeat(2));
    external
        .refresh()
        .await
        .expect("valid rotation as external file");
    assert_eq!(
        collect(&mut external).await,
        contents.lines().collect::<Vec<_>>()
    );
    let next = path.with_extension("old");
    fs::write(&next, row("s", ROTATION_NOTICE) + &line.repeat(2)).expect("legacy");
    fs::rename(next, &path).expect("replace");
    run.refresh().await.expect("legacy rotation");
    assert_eq!(collect(&mut run).await, [ROTATION_NOTICE, "same", "same"]);
}

#[tokio::test]
async fn offsets_inside_a_rotation_notice_emit_one_visible_system_record() {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("run.log");
    let record = row("o", "record");
    let saved = record.len() as u64;
    fs::write(&path, &record).expect("seed");
    let raw = replace(&path, saved, None, &record);
    let start = raw.find("r1:").expect("coordinates") as u64;
    let end = raw.find('\n').expect("notice LF") as u64 + 1;
    for offset in [0, saved, 1, 28, 36, 56, start, start + 3, end - 1] {
        let mut reader = open(&path, true, LogFrom::Offset { offset }).await;
        let notice = reader.next().await.expect("read").expect("rotation");
        assert_eq!(notice.text, ROTATION_NOTICE, "offset {offset}");
        assert_eq!(notice.stream, LogStream::System);
        assert_eq!(collect(&mut reader).await, ["record"]);
        assert_eq!(reader.offset, raw.len() as u64);
    }
    for (offset, expected) in [(end, "record"), (end + saved - 4, "ord")] {
        let mut reader = open(&path, true, LogFrom::Offset { offset }).await;
        assert_eq!(collect(&mut reader).await, [expected]);
        assert_eq!(reader.offset, raw.len() as u64);
    }
    let mut external = open(&path, false, LogFrom::Offset { offset: start }).await;
    assert_eq!(
        collect(&mut external).await,
        raw[start as usize..].lines().collect::<Vec<_>>()
    );
    let legacy = row("s", ROTATION_NOTICE);
    fs::write(&path, &legacy).expect("legacy");
    let mut reader = open(&path, true, LogFrom::Offset { offset: 1 }).await;
    assert_eq!(collect(&mut reader).await, [legacy[1..].trim_end()]);
}

#[tokio::test]
async fn live_and_backlog_records_carry_their_own_invocation() {
    let temp = tempfile::tempdir().expect("log");
    let path = temp.path().join("run.log");
    let old = row("@old\to", "file.rs:1");
    fs::write(&path, &old).expect("old");
    let mut reader = open(&path, true, LogFrom::Offset { offset: 0 }).await;
    let line = reader.next().await.expect("read").expect("old");
    assert!(matches!(line.src,LogSource::Run{attempt_id:Some(id),..} if id=="old"));
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("append")
        .write_all(row("@new\te", "file.rs:1").as_bytes())
        .expect("new");
    let line = reader.next().await.expect("read").expect("new");
    assert!(matches!(line.src,LogSource::Run{attempt_id:Some(id),..} if id=="new"));
}
