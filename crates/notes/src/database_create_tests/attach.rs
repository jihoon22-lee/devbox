//! A note that is there becomes a row by one line, after its values were shown.
use super::*;
use crate::row_ops_tests::window::{edited, next, reply};
use crate::row_ops_tests::{after_read, saved};

fn request(
    n: &Nx,
    database: &ShownDatabase,
    path: &str,
    id: &str,
    seen: &[SeenValue],
) -> AttachRow {
    AttachRow {
        rev: n.file_rev(path),
        database: database.clone(),
        path: path.into(),
        id: id.into(),
        seen: seen.to_vec(),
    }
}
pub(super) async fn attach(
    n: &Nx,
    database: &ShownDatabase,
    path: &str,
    id: &str,
    seen: &[SeenValue],
) -> R<RowMade> {
    let made = n.svc.row_attach(request(n, database, path, id, seen));
    let made = tokio::time::timeout(WAIT, made).await;
    made.expect("an answer in time")
}
/// The values that are to be shown before the note becomes a row.
fn asked(answer: R<RowMade>) -> Vec<SeenValue> {
    match domain(answer) {
        NotesError::RowHasValues { values } => values,
        other => panic!("no values: {other:?}"),
    }
}
fn seen(key: &str, value: Option<CellValue>, raw: &str) -> SeenValue {
    let (key, raw) = (key.into(), raw.into());
    SeenValue { key, value, raw }
}
fn text(value: &str) -> Option<CellValue> {
    Some(CellValue::Text(value.into()))
}
fn already(database: &str) -> NotesError {
    let database = database.into();
    NotesError::AlreadyRow { database }
}

#[tokio::test]
async fn attaching_shows_what_is_there_first() -> T {
    let front_open = include_str!("../../tests/fixtures/awkward/front-open.md");
    let crlf = include_str!("../../tests/fixtures/awkward/crlf.md");
    let bom = include_str!("../../tests/fixtures/awkward/bom-no-newline.md");
    let assets = page("assets", "[]", "[]");
    let n = fixture(&[
        ("db.md", &ops()),
        ("assets.md", &assets),
        ("used.md", &row("ops/used", "")),
        ("front-open.md", front_open),
        ("crlf.md", crlf),
        ("bom.md", bom),
        ("templates/t.md", "견본\n"),
    ])
    .await;
    let ops = shown(&n, "db.md").await;

    // Nothing to show: one line more, and no other byte.
    let line = "devbox-row: ops/r\n";
    for (before, after) in [
        ("본문\n".to_owned(), format!("---\n{line}---\n본문\n")),
        (String::new(), format!("---\n{line}---\n")),
        (
            "---\ntitle: '점검'  # 뒤\nodd: {x: 1}\n---\n본문\n\n---\n끝".into(),
            format!("---\ntitle: '점검'  # 뒤\nodd: {{x: 1}}\n{line}---\n본문\n\n---\n끝"),
        ),
        // Empty values are none.
        (
            "---\ns: \"\"\nnum:\nw: [null]\n---\n".into(),
            format!("---\ns: \"\"\nnum:\nw: [null]\n{line}---\n"),
        ),
    ] {
        n.write("r.md", &before);
        let answer = attach(&n, &ops, "r.md", "r", &[]).await;
        assert_eq!(answer.expect(&before), made("r.md", "r"));
        assert_eq!(n.read("r.md"), after);
        let listed = view(&n, "db.md", None).await;
        assert!(listed.groups[0].rows.iter().any(|row| row.path == "r.md"));
        // A repeat with a fresh revision requires a single unambiguous row.
        n.write("r.md", after.replace(line, &format!("{line}w: 글\n")));
        let written = n.identity("r.md");
        let answer = attach(&n, &ops, "r.md", "r", &[]).await;
        if after.contains("w: [null]") {
            assert_eq!(domain(answer), already("ops"), "duplicate w");
        } else {
            assert_eq!(answer.expect("there"), made("r.md", "r"));
        }
        assert_eq!(n.identity("r.md"), written);
    }
    let answer = attach(&n, &ops, "crlf.md", "crlf", &[]).await;
    assert!(answer.is_ok(), "{answer:?}");
    let front = "---\r\ndevbox-row: ops/crlf\r\n---\r\n";
    assert_eq!(n.read("crlf.md"), format!("{front}{crlf}"));
    let answer = attach(&n, &ops, "bom.md", "bom", &[]).await;
    assert!(answer.is_ok(), "{answer:?}");
    let new = n.read("bom.md");
    assert_eq!(new.replace("devbox-row: ops/bom\r\n", ""), bom);
    assert_ne!(new, bom);

    // What is there is shown first, in the order of the definition.
    let values = "w: '글' # 뒤\nodd: 3\nnum: 12\ns: {x: 1}\n";
    let note = |values: &str, body: &str| format!("---\n{values}---\n{body}\n");
    n.write("v.md", note(values, "본문"));
    let first = asked(attach(&n, &ops, "v.md", "v", &[]).await);
    assert_eq!(
        first,
        [
            seen("s", None, "{x: 1}"),
            seen("num", text("12"), "12"),
            seen("w", text("글"), "'글' # 뒤"),
        ]
    );
    assert_eq!(n.read("v.md"), note(values, "본문"));
    for (now, differs) in [
        // Changed since: shown again.
        (values.replace("12", "13"), true),
        (values.replace("{x: 1}", "{x: 2}"), true),
        (values.replace("num: 12\n", ""), true),
        // With a fresh file revision, the same values need no further review.
        (values.replace("'글' # 뒤", "\"글\""), false),
        (values.replace("odd: 3", "odd: 4"), false),
        (values.into(), false),
    ] {
        n.write("v.md", note(&now, "그사이 저장된 본문"));
        let answer = attach(&n, &ops, "v.md", "v", &first).await;
        if !differs {
            assert_eq!(answer.expect(&now), made("v.md", "v"));
            let after = note(&format!("{now}devbox-row: ops/v\n"), "그사이 저장된 본문");
            assert_eq!(n.read("v.md"), after);
            continue;
        }
        let second = asked(answer);
        assert_ne!(second, first, "{now}");
        assert_eq!(n.read("v.md"), note(&now, "그사이 저장된 본문"));
        let answer = attach(&n, &ops, "v.md", "v", &second).await;
        assert_eq!(answer.expect(&now), made("v.md", "v"));
    }

    // It is a row already, or at least says so.
    for (named, database) in [
        ("ops/other", "ops"),
        ("ops", "ops"),
        ("assets/v", "assets"),
        ("[ops/v]", "[ops/v]"),
        ("a b/v", "a b/v"),
        ("", ""),
    ] {
        let text = row(named, "num: 12\n");
        n.write("v.md", &text);
        let refused = domain(attach(&n, &ops, "v.md", "v", &[]).await);
        assert_eq!(refused, already(database), "{named}");
        assert_eq!(n.read("v.md"), text);
    }

    // What cannot be added is told before anything is shown.
    let refused = domain(attach(&n, &ops, "front-open.md", "o", &[]).await);
    let problem = FrontProblem::Open;
    assert_eq!(refused, NotesError::FrontProblem { problem });
    assert_eq!(n.read("front-open.md"), front_open);
    let twice = note("num: 1\nnum: 2\n", "본문");
    n.write("v.md", &twice);
    let refused = domain(attach(&n, &ops, "v.md", "v", &[]).await);
    assert!(
        matches!(&refused, NotesError::FrontProblem { problem: FrontProblem::Twice { key, .. } } if key == "num"),
        "{refused:?}"
    );
    let refused = domain(attach(&n, &ops, "v.md", "used", &[]).await);
    assert_eq!(refused, taken("used.md", "used-2"));
    assert_eq!(n.read("v.md"), twice);

    // Neither a template nor the page itself. The page of another database can be one.
    for path in ["templates/t.md", "db.md"] {
        let refused = domain(attach(&n, &ops, path, "x", &[]).await);
        assert_eq!(refused, NotesError::InvalidInput, "{path}");
    }
    let answer = attach(&n, &ops, "assets.md", "assets", &[]).await;
    assert!(answer.is_ok(), "{answer:?}");
    let new = format!("---\ndevbox-row: ops/assets\n---\n{assets}");
    assert_eq!(n.read("assets.md"), new);

    // Gone, or under another name, since it was chosen.
    std::fs::rename(n.vault().join("crlf.md"), n.vault().join("moved.md"))?;
    std::fs::remove_file(n.vault().join("bom.md"))?;
    for path in ["crlf.md", "bom.md", "none/x.md"] {
        let refused = domain(attach(&n, &ops, path, "x", &[]).await);
        assert_eq!(
            refused,
            NotesError::StateChanged {
                what: ChangedPart::Row,
                current: None
            },
            "{path}"
        );
        assert!(!n.vault().join(path).exists());
    }
    assert!(!n.vault().join("none").exists());
    for (path, id, error) in [
        (".trash/x.md", "x", NotesError::OutOfVault),
        ("v.md", "a b", NotesError::InvalidName),
    ] {
        assert_eq!(domain(attach(&n, &ops, path, id, &[]).await), error);
    }
    let mut other = ops.clone();
    other.id = "assets".into();
    assert_eq!(domain(attach(&n, &other, "v.md", "v", &[]).await), stale());
    Ok(())
}

#[tokio::test]
async fn a_note_that_was_attached_by_half_is_a_row_when_asked_again() -> T {
    let notes = [
        ("db.md", &*ops()),
        ("r.md", "본문\n"),
        ("b.md", "다른 글\n"),
    ];
    let mut n = fixture(&notes).await;
    let ops = shown(&n, "db.md").await;
    trouble(&n, FAIL_ROWS).await?;
    internal(attach(&n, &ops, "r.md", "r", &[]).await);
    let (file, written) = (n.read("r.md"), n.identity("r.md"));
    assert_eq!(file, "---\ndevbox-row: ops/r\n---\n본문\n");
    trouble(&n, "DROP TRIGGER owned_row_failure").await?;
    // The ID is used, though the index did not take it.
    let refused = domain(attach(&n, &ops, "b.md", "r", &[]).await);
    assert_eq!(refused, taken("r.md", "r-2"));
    assert_eq!(n.read("b.md"), "다른 글\n");
    let answer = attach(&n, &ops, "r.md", "r", &[]).await;
    assert_eq!(answer.expect("a row"), made("r.md", "r"));
    assert_eq!((n.read("r.md"), n.identity("r.md")), (file, written));
    assert_eq!(view(&n, "db.md", None).await.total, 1);

    n.restart();
    let refused = domain(attach(&n, &ops, "r.md", "r", &[]).await);
    assert_eq!(refused, NotesError::Scanning);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_notes_attached_at_once_do_not_get_one_id() -> T {
    let n = fixture(&[("db.md", &ops()), ("a.md", "글\n"), ("b.md", "글\n")]).await;
    let ops = shown(&n, "db.md").await;
    // Long enough between the look into the index and the write for the other one to look.
    after_read(&n, || std::thread::sleep(Duration::from_millis(200)));
    let n = std::sync::Arc::new(n);
    let [a, b] = ["a.md", "b.md"].map(|path| {
        let (n, ops) = (n.clone(), ops.clone());
        tokio::spawn(async move { attach(&n, &ops, path, "r", &[]).await })
    });
    let (won, lost) = match (a.await?, b.await?) {
        (Ok(won), Err(lost)) | (Err(lost), Ok(won)) => (won, lost),
        both => panic!("{both:?}"),
    };
    assert_eq!(domain::<()>(Err(lost)), taken(&won.path, "r-2"));
    let other = if won.path == "a.md" { "b.md" } else { "a.md" };
    assert_eq!(n.read(&won.path), "---\ndevbox-row: ops/r\n---\n글\n");
    assert_eq!(n.read(other), "글\n");
    Ok(())
}

#[tokio::test]
async fn an_open_note_is_attached_by_its_window() -> T {
    let draft = "---\nw: 새 글\n---\n본문\n쓰던 글 🚀";
    let disk = draft;
    let n = fixture(&[("db.md", &ops()), ("r.md", disk)]).await;
    let ops = shown(&n, "db.md").await;
    let open = n.open_note("r.md", "w1", Some((1, draft))).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    // The values are those of the text that is being written.
    let values = asked(attach(&n, &ops, "r.md", "r", &[]).await);
    assert_eq!(values, [seen("w", text("새 글"), "새 글")]);

    let (svc, p) = (n.svc.clone(), request(&n, &ops, "r.md", "r", &values));
    let task = tokio::spawn(async move { svc.row_attach(p).await });
    let request = next(&mut rx).await;
    let new = draft.replace("---\n본문", "devbox-row: ops/r\n---\n본문");
    assert_eq!(edited(draft, &request), new);
    assert_eq!(n.read("r.md"), disk);
    let typed = format!("{new} 그리고 더");
    saved(&n, &open, 2, &open, &typed).await;
    reply(&n, &request, true).await;
    let answer = tokio::time::timeout(WAIT, task).await??;
    assert_eq!(answer.expect("a row"), made("r.md", "r"));
    assert_eq!(n.read("r.md"), typed);
    assert_eq!(view(&n, "db.md", None).await.total, 1);
    Ok(())
}

#[tokio::test]
async fn a_window_that_saves_no_row_has_attached_nothing() -> T {
    let draft = "본문\n쓰던 글";
    let n = fixture(&[("db.md", &ops()), ("r.md", draft)]).await;
    let ops = shown(&n, "db.md").await;
    let open = n.open_note("r.md", "w1", Some((1, draft))).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let (svc, p) = (n.svc.clone(), request(&n, &ops, "r.md", "r", &[]));
    let task = tokio::spawn(async move { svc.row_attach(p).await });
    let request = next(&mut rx).await;
    saved(&n, &open, 2, &open, "본문\n쓰던 글!").await;
    reply(&n, &request, true).await;
    let answer = tokio::time::timeout(WAIT, task).await??;
    assert_eq!(domain(answer), NotesError::OpenUnsaved);
    assert_eq!(n.read("r.md"), "본문\n쓰던 글!");
    Ok(())
}

#[tokio::test]
async fn revision_protects_attachment_consent_across_the_id_wait() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", "---\nw: yes\n---\n")]).await;
    let db = shown(&n, "db.md").await;
    let values = asked(attach(&n, &db, "r.md", "r", &[]).await);
    let p = request(&n, &db, "r.md", "r", &values);
    let held = n.svc.s.ids.lock().await;
    let task = n.svc.row_attach(p);
    tokio::pin!(task);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut task)
            .await
            .is_err()
    );
    n.write("r.md", "replacement\n");
    drop(held);
    assert_eq!(
        domain(task.await),
        NotesError::StateChanged {
            what: ChangedPart::Row,
            current: None
        }
    );
    assert_eq!(n.read("r.md"), "replacement\n");
    Ok(())
}

#[tokio::test]
async fn equal_truncated_previews_do_not_transfer_consent() -> T {
    let note = |last: &str| format!("---\ns: {{hidden: {}{last}}}\n---\n", "x".repeat(210));
    let n = fixture(&[("db.md", &ops()), ("r.md", &note("A"))]).await;
    let db = shown(&n, "db.md").await;
    let values = asked(attach(&n, &db, "r.md", "r", &[]).await);
    let consent = request(&n, &db, "r.md", "r", &values);
    n.write("r.md", note("B"));
    assert_eq!(
        domain(n.svc.row_attach(consent).await),
        NotesError::StateChanged {
            what: ChangedPart::Row,
            current: None
        }
    );
    assert_eq!(n.read("r.md"), note("B"));
    Ok(())
}

#[tokio::test]
async fn an_attachment_that_overflows_the_encoded_front_is_refused() -> T {
    let pad = "x".repeat(crate::properties::MAX_FRONT - 3 - "devbox-row: ops/r\n".len());
    let body = format!("---\r\n#{pad}\r\n---\r\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
    let db = shown(&n, "db.md").await;
    let result = attach(&n, &db, "r.md", "r", &[]).await;
    assert_eq!(
        domain(result),
        NotesError::FrontProblem {
            problem: FrontProblem::TooLarge
        }
    );
    assert_eq!(n.read("r.md"), body);
    Ok(())
}

#[tokio::test]
async fn look_plain_merge_is_ambiguous_even_with_spaces() -> T {
    for name in ["<<", "<< ", "'<<' ", "\"<<\""] {
        let body = format!("---\n{name}: {{devbox-row: ops/original, s: todo}}\n---\n");
        let n = fixture(&[("db.md", &ops()), ("a.md", &body)]).await;
        let result = attach(&n, &shown(&n, "db.md").await, "a.md", "new", &[]).await;
        if name.starts_with('<') {
            assert!(result.is_err(), "{name}");
            assert_eq!(n.read("a.md"), body);
        } else {
            result.expect("literal name");
        }
    }
    Ok(())
}

#[tokio::test]
async fn look_different_draft_never_supplies_a_preview() -> T {
    let note = |last: &str| format!("---\ns: {{hidden: {}{last}}}\n---\n", "x".repeat(210));
    let n = fixture(&[("db.md", &ops()), ("r.md", &note("disk"))]).await;
    let db = shown(&n, "db.md").await;
    let open = n.open_note("r.md", "w1", Some((1, &note("draft")))).await;
    assert_eq!(
        domain(attach(&n, &db, "r.md", "r", &[]).await),
        NotesError::OpenUnsaved
    );
    let preview = PreviewRow {
        path: "r.md".into(),
        database: Some(db),
    };
    assert_eq!(
        domain(n.svc.row_preview(preview.clone()).await),
        NotesError::OpenUnsaved
    );
    n.docs
        .journal_drop(devbox_documents::DropJournal {
            key: vault_key("r.md"),
            upto_seq: 1,
            lease_id: open.lease_id,
            origin: None,
            pending_origin: None,
        })
        .await
        .expect("discard");
    let disk = n.svc.row_preview(preview).await.expect("fresh choice");
    assert_eq!(disk.rev, n.file_rev("r.md"));
    assert_eq!(disk.values.len(), 1);
    assert_eq!(n.read("r.md"), note("disk"));
    Ok(())
}

#[tokio::test]
async fn look_preview_binds_title_values_and_bounded_revision() -> T {
    let body = "---\ntitle: seen\ns: a\n---\n";
    let n = fixture(&[("db.md", &ops()), ("r.md", body)]).await;
    let db = shown(&n, "db.md").await;
    let mut p = PreviewRow {
        path: "r.md".into(),
        database: Some(db),
    };
    let shown = n.svc.row_preview(p.clone()).await.expect("preview");
    assert_eq!(shown.title, "seen");
    assert_eq!(shown.path, p.path);
    assert_eq!(shown.rev, n.file_rev("r.md"));
    assert_eq!(shown.values, [seen("s", text("a"), "a")]);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(n.vault().join("r.md"))?;
    let limit = devbox_documents::NOTE_LIMIT;
    file.set_len(limit * 8)?;
    for _ in 0..2 {
        assert_eq!(
            domain(n.svc.row_preview(p.clone()).await),
            NotesError::TooLarge { limit }
        );
        p.database = None;
    }
    Ok(())
}
