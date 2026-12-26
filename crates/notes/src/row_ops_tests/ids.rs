//! A row gets an ID: with its first change, or in place of one it shares.
use super::*;

async fn index_ids(n: &Nx) -> Vec<(String, Option<String>)> {
    let rows = n.svc.s.index.rows_of("templates", "ops".into()).await;
    let rows = rows.expect("rows").into_iter();
    rows.map(|row| (row.path, row.record.row)).collect()
}

#[tokio::test]
async fn a_row_without_an_id_gets_one_with_its_first_change() -> T {
    let long = "가".repeat(64);
    let long_note = format!("{long}.md");
    let n = fixture(&[
        ("db.md", &ops()),
        ("재시작 후 점검.md", &row("ops", "s: todo # 뒤\n")),
        ("taken.md", &row("\"ops/\" # 행", "")),
        ("one.md", &row("ops/taken", "")),
        ("two.md", &row("ops/taken-2", "")),
        ("other.md", &row("other/taken-3", "")),
        ("🚀.md", &row("ops", "")),
        (&long_note, &row("ops", "")),
        ("long.md", &row(&format!("ops/{long}"), "")),
        ("a/same.md", &row("ops", "s: todo\n")),
        ("b/same.md", &row("ops", "s: todo\n")),
        ("there.md", &row("ops", "s: done\n")),
    ])
    .await;
    let database = shown(&n).await;
    let first = |path: &str, was: Option<&str>| {
        let was = was.map(|was| CellValue::Text(was.into()));
        UpdateRow {
            rev: Some(n.file_rev(path)),
            ..request(&database, path, None, set("s", was, text("done")))
        }
    };
    // The value and the ID are written together.
    let answer = send(&n, first("재시작 후 점검.md", Some("todo")))
        .await
        .expect("ID");
    assert_eq!(
        (answer.row.as_str(), &answer.value),
        ("재시작-후-점검", &text("done"))
    );
    assert_eq!(
        n.read("재시작 후 점검.md"),
        row("ops/재시작-후-점검", "s: done # 뒤\n")
    );
    // A used one gets a number, and still is an ID with it.
    let answer = send(&n, first("taken.md", None)).await.expect("ID");
    assert_eq!(answer.row, "taken-3");
    assert_eq!(n.read("taken.md"), row("ops/taken-3 # 행", "s: done\n"));
    let answer = send(&n, first(&long_note, None)).await.expect("ID");
    assert_eq!(answer.row, format!("{}-2", "가".repeat(62)));
    // A name without a letter or a digit suggests nothing.
    let answer = send(&n, first("🚀.md", None)).await.expect("ID");
    assert_eq!(answer.row, "row");

    // The value is there already: the row still gets its ID, and nothing else changes.
    let answer = send(&n, first("there.md", Some("todo"))).await.expect("ID");
    assert_eq!(
        (answer.row.as_str(), &answer.value),
        ("there", &text("done"))
    );
    assert_eq!(n.read("there.md"), row("ops/there", "s: done\n"));
    // Shown without an ID that it has by now.
    let refused = domain(send(&n, first("there.md", Some("done"))).await);
    assert_eq!(refused, changed(ChangedPart::Row, None));

    // Two notes of one name at once.
    let (a, b) = (
        start(&n, first("a/same.md", Some("todo"))),
        start(&n, first("b/same.md", Some("todo"))),
    );
    let mut ids = [
        ended(a).await.expect("a").row,
        ended(b).await.expect("b").row,
    ];
    ids.sort();
    assert_eq!(ids, ["same", "same-2"]);
    let mut all: Vec<Option<String>> = index_ids(&n).await.into_iter().map(|r| r.1).collect();
    assert!(all.iter().all(Option::is_some));
    all.sort();
    let count = all.len();
    all.dedup();
    assert_eq!(all.len(), count, "no ID is there twice");
    Ok(())
}

#[tokio::test]
async fn a_new_id_is_not_guessed_from_half_an_index() -> T {
    let mut n = fixture(&[
        ("db.md", &ops()),
        ("r.md", &row("ops", "s: todo\n")),
        ("x/r.md", &row("ops", "s: todo\n")),
    ])
    .await;
    let database = shown(&n).await;
    let rev = n.file_rev("r.md");
    let first = |path| UpdateRow {
        rev: Some(rev.clone()),
        ..request(&database, path, None, set("s", text("todo"), text("done")))
    };

    // An ID that is written but not indexed is used: the index catches up first.
    trouble(
        &n,
        "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
         BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
    )
    .await?;
    let answer = send(&n, first("r.md")).await;
    assert!(
        matches!(answer, Err(devbox_protocol::Fail::Internal(_))),
        "{answer:?}"
    );
    assert_eq!(n.read("r.md"), row("ops/r", "s: done\n"));
    let answer = send(&n, first("x/r.md")).await;
    assert!(
        matches!(answer, Err(devbox_protocol::Fail::Internal(_))),
        "{answer:?}"
    );
    assert_eq!(
        n.read("x/r.md"),
        row("ops", "s: todo\n"),
        "used IDs unknown"
    );
    trouble(&n, "DROP TRIGGER owned_row_failure").await?;
    assert_eq!(send(&n, first("x/r.md")).await.expect("ID").row, "r-2");

    // While the first scan runs, which holds the lock, the answer is a refusal at once.
    n.write("y/r.md", row("ops", "s: todo\n"));
    n.restart();
    let scan = n.svc.clone();
    let scan = scan.s.update.lock().await;
    let new_id = |row| request(&database, "r.md", Some(row), RowChange::NewId);
    for p in [first("y/r.md"), new_id("r")] {
        assert_eq!(domain(send(&n, p).await), NotesError::Scanning);
    }
    // What is wrong before that is told first.
    let refused = domain(send(&n, new_id("gone")).await);
    assert_eq!(refused, changed(ChangedPart::Row, None));
    assert_eq!(n.read("y/r.md"), row("ops", "s: todo\n"));
    drop(scan);
    Ok(())
}

#[tokio::test]
async fn a_copied_row_becomes_a_new_row() -> T {
    let copied = row("'ops/check' # 행", "s: todo\nm: [b, a]\n");
    let n = fixture(&[
        ("db.md", &ops()),
        ("check.md", &copied),
        ("check 2.md", &copied),
        ("bad.md", &row("ops/a b", "")),
        ("twice.md", &row("ops/t", "k: 1\nk: 2\n")),
    ])
    .await;
    let database = shown(&n).await;
    let new_id = |path, row: Option<&str>| UpdateRow {
        rev: row.is_none().then(|| n.file_rev(path)),
        ..request(&database, path, row, RowChange::NewId)
    };
    let original = n.identity("check.md");
    let mut p = new_id("check 2.md", Some("check"));
    p.view = Some("doing".into());
    let answer = send(&n, p.clone()).await.expect("a new row");
    let expected = RowUpdated {
        path: "check 2.md".into(),
        row: "check-2".into(),
        value: None,
        left: None,
    };
    assert_eq!(answer, expected);
    let new = copied.replace("'ops/check'", "ops/check-2");
    assert_eq!(n.read("check 2.md"), new);
    assert_eq!(
        (n.read("check.md"), n.identity("check.md")),
        (copied, original)
    );
    let done = set("s", text("todo"), text("done"));
    let changed_now = send(&n, request(&database, "check.md", Some("check"), done)).await;
    assert!(
        changed_now.is_ok(),
        "the ID is its own again: {changed_now:?}"
    );
    // The same again: the note has another ID than was shown.
    let refused = domain(send(&n, p).await);
    assert_eq!(refused, changed(ChangedPart::Row, None));
    assert_eq!(n.read("check 2.md"), new);

    // The index has not seen the ID that the screen has read from the file.
    n.write("late.md", row("ops/late", ""));
    let answer = send(&n, new_id("late.md", Some("late"))).await;
    assert_eq!(answer.expect("a new row").row, "late-2");

    // Asked for by name, also in place of what is no ID.
    let answer = send(&n, new_id("bad.md", None)).await.expect("a new row");
    assert_eq!(
        (answer.row.as_str(), n.read("bad.md")),
        ("bad", row("ops/bad", ""))
    );
    let refused = domain(send(&n, new_id("twice.md", Some("t"))).await);
    assert!(matches!(
        refused,
        NotesError::FrontProblem {
            problem: FrontProblem::Twice { .. }
        }
    ));
    Ok(())
}

#[tokio::test]
async fn revision_protects_an_unnamed_row_across_retries() -> T {
    let old = row("ops", "s: todo\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &old)]).await;
    let mut p = request(
        &shown(&n).await,
        "r.md",
        None,
        set("s", text("todo"), text("done")),
    );
    assert_eq!(domain(send(&n, p.clone()).await), NotesError::InvalidInput);
    p.rev = all(&n).await.groups[0].rows[0].rev.clone();
    assert_eq!(p.rev, Some(n.file_rev("r.md")));
    let at = RowAt::Path {
        path: "r.md".into(),
    };
    assert_eq!(
        n.svc
            .row(RowParams { at })
            .await
            .expect("note")
            .row
            .expect("row")
            .rev,
        p.rev
    );
    let path = n.vault().join("r.md");
    let other = format!("{old}other\n");
    let replacement = other.clone();
    after_read(&n, move || {
        std::fs::write(&path, &replacement).expect("replace")
    });
    assert_eq!(domain(send(&n, p).await), changed(ChangedPart::Row, None));
    assert_eq!(n.read("r.md"), other);
    Ok(())
}

#[tokio::test]
async fn a_replaced_unnamed_row_is_not_sent_to_a_holder() -> T {
    let old = row("ops", "s: todo\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &old)]).await;
    let mut p = request(
        &shown(&n).await,
        "r.md",
        None,
        set("s", text("todo"), text("done")),
    );
    p.rev = Some(n.file_rev("r.md"));
    let _open = n
        .open_note("r.md", "w1", Some((1, &format!("{old}draft"))))
        .await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let other = format!("{old}other");
    n.write("r.md", &other);
    assert_eq!(domain(send(&n, p).await), changed(ChangedPart::Row, None));
    assert!(
        tokio::time::timeout(Duration::from_millis(10), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(n.read("r.md"), other);
    Ok(())
}
