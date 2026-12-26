use crate::database_view_tests::*;
use crate::fixture::*;
use crate::row_ops_tests::trouble;
use crate::*;

#[tokio::test]
async fn review_new_vault_drops_old_rows_before_scan() -> T {
    let mut n = fixture(&[("db.md", &ops()), ("secret.md", &row("ops/a", "s: a\n"))]).await;
    n.home = n.home.join("second");
    n.write("db.md", ops());
    n.restart();
    let answer = view(&n, "db.md", None).await;
    assert_eq!(answer.total, 0);
    assert!(answer.incomplete.expect("scan pending").scanning);
    Ok(())
}

#[tokio::test]
async fn review_failed_read_evicts_cached_values() -> T {
    let n = fixture(&[("db.md", &ops()), ("secret.md", &row("ops/a", "s: a\n"))]).await;
    mode(&n, "secret.md", 0o000);
    n.svc.rescan().await.expect("scan");
    mode(&n, "secret.md", 0o644);
    let answer = view(&n, "db.md", None).await;
    assert!(answer.incomplete.expect("incomplete").failed);
    assert_eq!(answer.total, 0);
    Ok(())
}

#[tokio::test]
async fn review_stale_cursor_precedes_row_loading() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", &row("ops/r", "s: a\n"))]).await;
    let first = view(&n, "db.md", None).await;
    trouble(&n, "UPDATE notes_rows SET data='not json'").await?;
    let cursor = format!("{}:stale:all:0:0", first.rev);
    assert_eq!(
        domain(ask(&n, by_path("db.md"), None, Some(&cursor)).await),
        NotesError::StaleCursor
    );
    Ok(())
}

#[tokio::test]
async fn review_unused_values_are_not_decoded() -> T {
    let n = fixture(&[
        ("db.md", &ops()),
        ("r.md", &row("ops/r", "w: hidden\ns: a\n")),
    ])
    .await;
    trouble(
        &n,
        "UPDATE notes_rows SET data=json_set(data,'$.values[0][1].form','not a form')",
    )
    .await?;
    let first = view(&n, "db.md", None).await;
    assert_eq!(first.count, 1);
    assert_eq!(first.groups[0].rows[0].cells.len(), 1);
    Ok(())
}

#[tokio::test]
async fn review_incremental_growth_is_capped_and_told() -> T {
    let n = fixture(&[("db.md", &ops())]).await;
    let index = &n.svc.s.index;
    let db = index.bound_db().await?;
    db.write(|tx| {
        tx.execute("WITH RECURSIVE files(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM files WHERE i+1 < ?1)
            INSERT INTO notes_files(path,title,hash,unread) SELECT i || '.md','t','hash',0 FROM files",[crate::vault::MAX_NOTES])
    }).await?;
    n.write("new.md", row("ops/a", "s: a\n"));
    refresh(&n, &["new.md"]).await.expect("refresh");
    assert_eq!(index.hashes().await?.len(), crate::vault::MAX_NOTES);
    assert!(view(&n, "db.md", None).await.incomplete.is_some());
    Ok(())
}

#[tokio::test]
async fn review_oversize_definition_reports_a_bounded_problem() -> T {
    let options: Vec<_> = (0..150)
        .map(|i| serde_json::json!({"value": format!("item{i}"), "name": format!("{}{i}", "a".repeat(180))}))
        .collect();
    let fields: Vec<_> = (0..32)
        .map(|i| serde_json::json!({
            "key": format!("field{i}"), "type": "select", "name": format!("Field {i}"), "options": options
        }))
        .collect();
    let body = page(
        "ops",
        &serde_json::to_string(&fields)?,
        r#"[{"id":"all","type":"table","name":"All","columns":[],"filters":[],"sort":[]}]"#,
    );
    let n = fixture(&[("db.md", &body), ("r.md", &row("ops/r", ""))]).await;
    let answer = view(&n, "db.md", None).await;
    assert!(serde_json::to_vec(&answer)?.len() <= crate::tree::PAGE_BYTES);
    assert_eq!(answer.problem.expect("limit").kind, ProblemKind::Limit);
    assert_eq!(answer.id.as_deref(), Some("ops"));
    Ok(())
}

#[test]
fn review_nullable_members_must_be_present() {
    for missing in ["was", "value"] {
        let mut change = serde_json::json!({"kind":"set","key":"s","was":"todo","value":null});
        assert!(serde_json::from_value::<RowChange>(change.clone()).is_ok());
        change.as_object_mut().expect("object").remove(missing);
        assert!(
            serde_json::from_value::<RowChange>(change).is_err(),
            "{missing}"
        );
    }
}

#[tokio::test]
async fn replacing_a_vault_at_the_same_location_also_rebinds_the_index() -> T {
    let mut n = fixture(&[("db.md", &ops()), ("old.md", &row("ops/a", "s: a\n"))]).await;
    std::fs::rename(n.vault(), n.home.join("previous"))?;
    n.write("db.md", ops());
    n.restart();
    assert_eq!(view(&n, "db.md", None).await.total, 0);
    Ok(())
}

#[tokio::test]
async fn next_page_skips_other_rows_but_knows_their_ids() -> T {
    let n = Nx::empty();
    n.write("db.md", ops());
    for i in 0..=crate::service::MAX_ROWS {
        n.write(&format!("{i:03}.md"), row("ops/shared", "s: a\n"));
    }
    n.svc.rescan().await.expect("scan");
    let first = view(&n, "db.md", None).await;
    let cursor = first.groups[0]
        .next_cursor
        .as_deref()
        .expect("another page");
    let path = first.groups[0].rows[0].path.clone();
    let db = n.svc.s.index.bound_db().await?;
    db.write(move |tx| {
        tx.execute(
            "UPDATE notes_rows SET data='not json' WHERE path=?1",
            [path],
        )
    })
    .await?;
    let last = ask(&n, by_path("db.md"), None, Some(cursor))
        .await
        .expect("next");
    assert_eq!(first.total, last.total);
    assert!(matches!(
        last.groups[0].rows[0].problem,
        Some(RowProblem::SameId { .. })
    ));
    Ok(())
}

#[tokio::test]
async fn look_live_swap_invalidates_rows_and_rescans() -> T {
    let n = fixture(&[("db.md", &ops()), ("old.md", &row("ops/a", "s: a\n"))]).await;
    let old = view(&n, "db.md", None).await;
    assert_eq!(old.total, 1);
    std::fs::rename(n.vault(), n.home.join("previous"))?;
    n.write("db.md", ops());
    n.write("new.md", row("ops/b", "s: b\n"));
    let first = view(&n, "db.md", None).await;
    assert_ne!(first.rev, old.rev);
    assert!(first.incomplete.expect("pending").scanning);
    assert!(
        first
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .all(|r| r.path != "old.md")
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let next = view(&n, "db.md", None).await;
            if next.incomplete.is_none() {
                assert_eq!(next.total, 1);
                assert_eq!(next.groups[0].rows[0].path, "new.md");
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn look_viewless_and_fallback_pages_bound_the_title() -> T {
    let options: Vec<_> = (0..180)
        .map(|i| serde_json::json!({"value": format!("i{i}"), "name": "a".repeat(190)}))
        .collect();
    let fields: Vec<_> = (0..20)
        .map(|i| serde_json::json!({"key": format!("k{i}"), "type": "select", "name": "N", "options": options}))
        .collect();
    let body = page("ops", &serde_json::to_string(&fields)?, "[]");
    for length in [16 * 1024, crate::tree::PAGE_BYTES + 1] {
        let text = format!("---\ntitle: {}\n---\n{body}", "z".repeat(length));
        let n = fixture(&[("db.md", &text)]).await;
        let answer = view(&n, "db.md", None).await;
        assert!(serde_json::to_vec(&answer)?.len() <= crate::tree::PAGE_BYTES);
        assert_eq!(answer.problem.expect("limit").kind, ProblemKind::Limit);
        assert!(answer.title.ends_with('…'));
    }
    Ok(())
}
