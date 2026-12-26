//! Regressions at the boundaries between a view, the index and the file.
use super::*;

#[tokio::test]
async fn review_completed_mappings_end_at_the_next_key() -> T {
    for meta in [
        "author:\n  name: Mina",
        "authors:\n  - name: Mina\n    role: dev\n  - name: Ari",
        "author:\n  name: 'Mina'\n  team:\n    name: ops",
    ] {
        let body = format!("---\n{meta}\ndevbox-row: ops/r1\ns: todo\n---\n");
        let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
        assert_eq!(all(&n).await.total, 1, "{meta}");
        change(&n, set("s", text("todo"), text("done")))
            .await
            .expect("edit");
        assert_eq!(n.read("r.md"), body.replace("s: todo", "s: done"));
    }
    Ok(())
}

#[tokio::test]
async fn review_uncertain_marker_reports_its_path() -> T {
    let body = "---\nauthor:\n  name: 'open\ndevbox-row: ops/r1\ns: todo\n---\n";
    let n = fixture(&[("db.md", &ops()), ("r.md", body)]).await;
    let view = all(&n).await;
    assert_eq!(view.incomplete.expect("uncertain").unread_paths, ["r.md"]);
    assert!(
        change(&n, set("s", text("todo"), text("done")))
            .await
            .is_err()
    );
    assert_eq!(n.read("r.md"), body);
    Ok(())
}

#[tokio::test]
async fn review_alternate_key_is_read_only() -> T {
    for alternate in [
        "? devbox-row\n: ops/b",
        "!!str s: doing",
        "&key s: other",
        "<<: {s: doing}",
        "<< : {s: doing}",
    ] {
        let body = row("ops/r1", &format!("s: todo\nextra: x\n{alternate}\n"));
        let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
        assert!(
            change(&n, set("s", text("todo"), text("done")))
                .await
                .is_err(),
            "{alternate}"
        );
        let problem = all(&n).await.groups[0].rows[0]
            .problem
            .clone()
            .expect("ambiguous row");
        assert_eq!(problem, RowProblem::Uncertain { line: 5 });
        assert_eq!(n.read("r.md"), body);
    }
    let body = row("ops/r1", "? devbox-row\n: ops/b\ns: todo\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
    assert_eq!(
        all(&n).await.groups[0].rows[0].problem,
        Some(RowProblem::Uncertain { line: 3 })
    );
    Ok(())
}

#[tokio::test]
async fn review_an_alias_cannot_redirect_an_edit() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW), ("templates/base.md", ROW)]).await;
    let p = request(
        &shown(&n).await,
        "r.md",
        Some("r1"),
        set("s", text("todo"), text("done")),
    );
    let path = n.vault().join("r.md");
    after_read(&n, move || {
        std::fs::remove_file(&path).expect("remove");
        std::os::unix::fs::symlink("templates/base.md", &path).expect("link");
    });
    assert!(send(&n, p).await.is_err());
    assert_eq!(n.read("templates/base.md"), ROW);
    Ok(())
}

#[tokio::test]
async fn review_allocations_recover_a_failed_scan() -> T {
    for id in [None, Some("old")] {
        let name = if id.is_some() { "ops/old" } else { "ops" };
        let mut n = fixture(&[("db.md", &ops()), ("folder/r.md", &row(name, "s: todo\n"))]).await;
        let mut p = request(
            &shown(&n).await,
            "folder/r.md",
            id,
            if id.is_some() {
                RowChange::NewId
            } else {
                set("s", text("todo"), text("done"))
            },
        );
        p.rev = Some(n.file_rev("folder/r.md"));
        n.write("other.md", row("ops/r", ""));
        trouble(
            &n,
            "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
             BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
        )
        .await?;
        n.restart();
        assert!(n.svc.rescan().await.is_err());
        trouble(&n, "DROP TRIGGER owned_row_failure").await?;
        assert_eq!(send(&n, p).await.expect("id").row, "r-2");
    }
    Ok(())
}

#[tokio::test]
async fn review_final_front_bytes_include_crlf() -> T {
    let prefix = "devbox-row: ops/r1\r\ns: todo\r\n#";
    let pad = "x".repeat(crate::properties::MAX_FRONT - prefix.len() - 2);
    let body = format!("---\r\n{prefix}{pad}\r\n---\r\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
    let result = change(&n, set("s", text("todo"), text("doing"))).await;
    assert_eq!(domain(result), front(FrontProblem::TooLarge));
    assert_eq!(n.read("r.md"), body);
    assert_eq!(all(&n).await.total, 1);
    Ok(())
}

#[tokio::test]
async fn a_holder_is_not_sent_a_front_that_exceeds_the_encoded_limit() -> T {
    let prefix = "devbox-row: ops/r1\r\ns: todo\r\n#";
    let pad = "x".repeat(crate::properties::MAX_FRONT - prefix.len() - 2);
    let body = format!("---\r\n{prefix}{pad}\r\n---\r\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
    let draft = format!("{}draft", body.replace("\r\n", "\n"));
    let _open = n.open_note("r.md", "w1", Some((1, &draft))).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let result = change(&n, set("s", text("todo"), text("doing"))).await;
    assert_eq!(domain(result), front(FrontProblem::TooLarge));
    assert!(
        tokio::time::timeout(Duration::from_millis(10), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(n.read("r.md"), body);
    Ok(())
}

#[tokio::test]
async fn unnamed_move_keeps_its_revision_while_waiting_for_an_id() -> T {
    let old = row("ops", "s: todo\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &old)]).await;
    let mut p = request(
        &shown(&n).await,
        "r.md",
        None,
        set("s", text("todo"), text("done")),
    );
    p.rev = all(&n).await.groups[0].rows[0].rev.clone();
    let held = n.svc.s.ids.lock().await;
    let task = n.svc.row_update(p);
    tokio::pin!(task);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut task)
            .await
            .is_err()
    );
    let other = format!("{old}other\n");
    n.write("r.md", &other);
    drop(held);
    assert_eq!(domain(task.await), changed(ChangedPart::Row, None));
    assert_eq!(n.read("r.md"), other);
    Ok(())
}

#[tokio::test]
async fn a_redirect_cannot_send_a_rewrite_to_the_target_window() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW), ("base.md", ROW)]).await;
    let _open = n.open_note("base.md", "w1", Some((1, ROW))).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    std::fs::remove_file(n.vault().join("r.md"))?;
    std::os::unix::fs::symlink("base.md", n.vault().join("r.md"))?;
    let result = change(&n, set("s", text("todo"), text("done"))).await;
    assert_eq!(domain(result), NotesError::OutOfVault);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(n.read("base.md"), ROW);
    Ok(())
}

#[tokio::test]
async fn look_nested_flow_key_does_not_expose_a_sentence() -> T {
    let body = row(
        "ops/r1",
        "metadata:\n  people: !!pairs\n    - [Ada, Lin]: \"review\ns: todo\nextra: before release\"\n",
    );
    let n = fixture(&[("db.md", &ops()), ("r.md", &body)]).await;
    assert!(all(&n).await.groups[0].rows[0].cells["s"].issue.is_some());
    assert!(
        change(&n, set("s", text("todo"), text("done")))
            .await
            .is_err()
    );
    assert_eq!(n.read("r.md"), body);
    Ok(())
}
