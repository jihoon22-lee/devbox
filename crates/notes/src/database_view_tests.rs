use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devbox_core::{HubMessage, IndexDb};
use devbox_documents::NOTE_LIMIT;

use crate::database_model::CellIssue;
use crate::fixture::*;
use crate::properties::CellValue;
use crate::tree::PAGE_BYTES;
use crate::*;

pub(crate) const FIELDS: &str = r#"[{"key":"s","type":"select","name":"상태","options":[{"value":"a","name":"A"},{"value":"b","name":"B"},{"value":"z","name":"Z"}]},{"key":"num","type":"number","name":"수"},{"key":"w","type":"text","name":"숨은 값"}]"#;
pub(crate) const VIEWS: &str = r#"[{"id":"all","name":"전체","type":"table","columns":["s"],"filters":[],"sort":[{"key":"num","dir":"asc"}]},{"id":"k","name":"판","type":"board","groupBy":"s","columns":[],"filters":[],"sort":[{"key":"num","dir":"asc"}]}]"#;

pub(crate) fn page(id: &str, fields: &str, views: &str) -> String {
    format!(
        "# 점검\n\n```devbox-db\n{{\"version\":1,\"id\":\"{id}\",\"fields\":{fields},\"views\":{views}}}\n```\n"
    )
}
pub(crate) fn ops() -> String {
    page("ops", FIELDS, VIEWS)
}
pub(crate) fn row(named: &str, rest: &str) -> String {
    format!("---\ndevbox-row: {named}\n{rest}---\n본문\n")
}

pub(crate) fn by_path(path: &str) -> DatabaseAt {
    DatabaseAt::Path { path: path.into() }
}
pub(crate) fn by_id(id: &str) -> DatabaseAt {
    DatabaseAt::Id { id: id.into() }
}
pub(crate) async fn ask(
    n: &Nx,
    at: DatabaseAt,
    view: Option<&str>,
    cursor: Option<&str>,
) -> R<DatabaseView> {
    let view = view.map(Into::into);
    let cursor = cursor.map(Into::into);
    let asked = n.svc.database_view(ViewParams { at, view, cursor });
    tokio::time::timeout(Duration::from_secs(10), asked)
        .await
        .expect("a view does not wait for the scan")
}
pub(crate) async fn view(n: &Nx, path: &str, view: Option<&str>) -> DatabaseView {
    ask(n, by_path(path), view, None).await.expect("view")
}
pub(crate) async fn row_of(n: &Nx, at: RowAt) -> R<RowOfNote> {
    let asked = n.svc.row(RowParams { at });
    tokio::time::timeout(Duration::from_secs(10), asked)
        .await
        .expect("a row does not wait for the scan")
}
pub(crate) async fn note(n: &Nx, path: &str) -> R<RowOfNote> {
    row_of(n, RowAt::Path { path: path.into() }).await
}
pub(crate) fn id_at(database: &str, id: &str) -> RowAt {
    RowAt::Id {
        database: database.into(),
        id: id.into(),
    }
}
pub(crate) async fn refresh(n: &Nx, paths: &[&str]) -> R<()> {
    let paths = paths.iter().map(|p| (*p).to_owned()).collect();
    n.svc.refresh(paths).await
}
fn paths(view: &DatabaseView) -> Vec<&str> {
    let rows = view.groups.iter().flat_map(|g| &g.rows);
    rows.map(|r| r.path.as_str()).collect()
}
fn failed(view: &DatabaseView) -> bool {
    view.incomplete.as_ref().is_some_and(|i| i.failed)
}
pub(crate) fn mode(n: &Nx, rel: &str, mode: u32) {
    let path = n.vault().join(rel);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("fixture mode");
}

/// Follows every cursor of `first` and returns each group's paths in order.
async fn walk(n: &Nx, at: &str, first: &DatabaseView) -> Vec<(Option<String>, Vec<String>)> {
    let mut all = Vec::new();
    for group in &first.groups {
        let mut rows: Vec<String> = group.rows.iter().map(|r| r.path.clone()).collect();
        let mut next = group.next_cursor.clone();
        while let Some(cursor) = next {
            let answer = ask(n, by_path(at), first.view.as_deref(), Some(&cursor))
                .await
                .expect("page");
            assert!(serde_json::to_string(&answer).expect("json").len() <= PAGE_BYTES);
            assert_eq!((answer.count, answer.total), (first.count, first.total));
            let [page] = answer.groups.as_slice() else {
                panic!("a cursor gets its group only");
            };
            assert_eq!((&page.option, page.count), (&group.option, group.count));
            assert!(!page.rows.is_empty() && page.rows.len() <= 256);
            rows.extend(page.rows.iter().map(|r| r.path.clone()));
            next = page.next_cursor.clone();
        }
        assert_eq!(rows.len(), group.count as usize);
        all.push((group.option.clone(), rows));
    }
    all
}

#[tokio::test]
async fn pages_join_into_one_order() -> T {
    let option = |i: usize| ["a", "b", "z", ""][i % 4];
    let number = |i: usize| (i * 37) % 101;
    let names: Vec<(String, String)> = (0..600)
        .map(|i| {
            let value = format!("num: {}\ns: {}\n", number(i), option(i));
            (
                format!("rows/{i:03}.md"),
                row(&format!("ops/r{i:03}"), &value),
            )
        })
        .collect();
    let definition = ops();
    let mut notes = vec![("db.md", definition.as_str()), ("other.md", "본문")];
    notes.extend(names.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let n = fixture(&notes).await;

    // The same order, sorted here: by number, then by row ID.
    let mut sorted: Vec<usize> = (0..600).collect();
    sorted.sort_by_key(|&i| (number(i), i));
    let path = |i: &usize| format!("rows/{i:03}.md");
    let whole: Vec<String> = sorted.iter().map(path).collect();

    let table = view(&n, "db.md", None).await;
    assert_eq!(
        (table.view.as_deref(), table.count, table.total),
        (Some("all"), 600, 600)
    );
    assert_eq!(table.groups[0].rows.len(), 256);
    assert_eq!(walk(&n, "db.md", &table).await, [(None, whole)]);

    let board = view(&n, "db.md", Some("k")).await;
    assert!(
        board.groups.iter().all(|g| g.rows.len() == 64),
        "256 over four groups"
    );
    let groups: Vec<(Option<String>, Vec<String>)> = [Some("a"), Some("b"), Some("z"), None]
        .into_iter()
        .map(|group| {
            let of = sorted.iter().filter(|&&i| option(i) == group.unwrap_or(""));
            (group.map(str::to_owned), of.map(path).collect())
        })
        .collect();
    assert_eq!(walk(&n, "db.md", &board).await, groups);

    // Another view's cursor, a note that shows nowhere, a changed row, a changed
    // definition and a snapshot that is over a minute old.
    let cursor = table.groups[0].next_cursor.clone().expect("more");
    let next = |view: &'static str, cursor: String| {
        let n = &n;
        async move { ask(n, by_path("db.md"), Some(view), Some(&cursor)).await }
    };
    assert_eq!(
        domain(next("k", cursor.clone()).await),
        NotesError::StaleCursor
    );
    assert_eq!(
        domain(next("all", "x".into()).await),
        NotesError::InvalidInput
    );
    n.write("other.md", "고친 본문");
    refresh(&n, &["other.md"])
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(next("all", cursor.clone()).await.is_ok());
    n.advance(61_000);
    assert_eq!(domain(next("all", cursor).await), NotesError::StaleCursor);

    let cursor = view(&n, "db.md", None).await.groups[0].next_cursor.clone();
    n.write("rows/000.md", row("ops/r000", "num: 500\ns: a\n"));
    refresh(&n, &["rows/000.md"])
        .await
        .map_err(|e| format!("{e:?}"))?;
    let stale = next("all", cursor.expect("more")).await;
    assert_eq!(domain(stale), NotesError::StaleCursor);

    let cursor = view(&n, "db.md", None).await.groups[0].next_cursor.clone();
    // Written but not indexed yet: the definition is read from the file.
    n.write(
        "db.md",
        page("ops", FIELDS, &VIEWS.replace("\"asc\"", "\"desc\"")),
    );
    let stale = next("all", cursor.expect("more")).await;
    assert_eq!(domain(stale), NotesError::StaleCursor);
    Ok(())
}

#[tokio::test]
async fn a_page_of_large_values_stays_under_the_size_limit() -> T {
    let fields: Vec<String> = (0..8)
        .map(|i| format!(r#"{{"key":"t{i}","type":"text","name":"글"}}"#))
        .collect();
    let columns: Vec<String> = (0..8).map(|i| format!("\"t{i}\"")).collect();
    let options = r#"{"key":"s","type":"select","name":"상태","options":[{"value":"a","name":"A"},{"value":"b","name":"B"}]}"#;
    let columns = columns.join(",");
    let views = format!(
        r#"[{{"id":"all","name":"전체","type":"table","columns":[{columns}],"filters":[],"sort":[]}},{{"id":"k","name":"판","type":"board","groupBy":"s","columns":[{columns}],"filters":[],"sort":[]}}]"#
    );
    let definition = page("big", &format!("[{},{options}]", fields.join(",")), &views);
    let large: String = (0..8)
        .map(|i| format!("t{i}: {}\n", "가".repeat(1000)))
        .collect();
    let names: Vec<(String, String)> = (0..90)
        .map(|i| {
            let value = format!("{large}s: {}\n", ["a", "b"][i % 2]);
            (
                format!("rows/{i:02}.md"),
                row(&format!("big/r{i:02}"), &value),
            )
        })
        .collect();
    let mut notes = vec![("db.md", definition.as_str())];
    notes.extend(names.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let n = fixture(&notes).await;

    for (asked, count) in [("all", 1), ("k", 3)] {
        let first = view(&n, "db.md", Some(asked)).await;
        let size = serde_json::to_string(&first)?.len();
        assert!(size <= PAGE_BYTES && size > PAGE_BYTES / 2, "{size}");
        assert_eq!(first.groups.len(), count);
        if asked == "k" {
            // The first group fills the answer; the others give a cursor only.
            let rows: Vec<usize> = first.groups.iter().map(|g| g.rows.len()).collect();
            assert!(rows[0] > 0 && rows[1] == 0, "{rows:?}");
            assert!(first.groups[1].next_cursor.is_some());
            assert_eq!(first.groups[2].next_cursor, None, "an empty group");
        }
        let joined = walk(&n, "db.md", &first).await;
        assert_eq!(joined.iter().map(|g| g.1.len()).sum::<usize>(), 90);
    }
    Ok(())
}

#[tokio::test]
async fn an_incomplete_index_says_what_is_missing() -> T {
    // Before and during the first scan, which holds the update lock.
    let n = Nx::empty();
    n.write("db.md", ops());
    n.write("r.md", row("ops/a", "s: a\n"));
    n.write("plain.md", "본문");
    let scanning = n.svc.s.update.lock().await;
    let answer = view(&n, "db.md", None).await;
    let incomplete = answer.incomplete.expect("still reading");
    assert_eq!(
        (incomplete.scanning, incomplete.failed, incomplete.unread),
        (true, false, 0)
    );
    assert_eq!(
        domain(ask(&n, by_id("ops"), None, None).await),
        NotesError::Scanning
    );
    for at in [
        id_at("ops", "a"),
        RowAt::Path {
            path: "r.md".into(),
        },
    ] {
        assert_eq!(domain(row_of(&n, at).await), NotesError::Scanning);
    }
    assert_eq!(note(&n, "plain.md").await.map(|r| r.row).ok(), Some(None));
    drop(scanning);
    // Right after the notice that the scan ended.
    let mut told = n.hub.subscribe("notes.changed");
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let notice = tokio::time::timeout(Duration::from_secs(10), told.recv()).await?;
    assert!(matches!(notice, Some(HubMessage::Event { .. })));
    assert_eq!(view(&n, "db.md", None).await.incomplete, None);

    // A folder that cannot be listed, then a note too large to read.
    std::fs::create_dir(n.vault().join("locked"))?;
    mode(&n, "locked", 0o000);
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    mode(&n, "locked", 0o755);
    let incomplete = view(&n, "db.md", None).await.incomplete.expect("a folder");
    assert_eq!(
        (incomplete.scanning, incomplete.failed, incomplete.unread),
        (false, true, 0)
    );
    n.write("large.md", "x".repeat(NOTE_LIMIT as usize + 1));
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let incomplete = view(&n, "db.md", None)
        .await
        .incomplete
        .expect("a large note");
    assert_eq!((incomplete.failed, incomplete.unread), (false, 1));
    assert_eq!(incomplete.unread_paths, ["large.md"]);

    // A first scan that fails.
    let n = Nx::empty();
    n.write("db.md", ops());
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(|tx| tx.execute_batch("ALTER TABLE notes_files RENAME TO notes_paused"))
        .await?;
    assert!(n.svc.rescan().await.is_err());
    db.write(|tx| tx.execute_batch("ALTER TABLE notes_paused RENAME TO notes_files"))
        .await?;
    let incomplete = view(&n, "db.md", None).await.incomplete.expect("failed");
    assert_eq!((incomplete.scanning, incomplete.failed), (false, true));
    Ok(())
}

#[tokio::test]
async fn a_row_note_that_cannot_be_read_is_told_and_not_just_gone() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", &row("ops/a", "s: a\n"))]).await;
    let mut told = n.hub.subscribe("notes.changed");
    let databases = |message: Option<HubMessage>| match message {
        Some(HubMessage::Event { payload, .. }) => {
            serde_json::from_str::<NotesChanged>(&payload).map(|c| c.databases)
        }
        other => panic!("no notice: {other:?}"),
    };
    mode(&n, "r.md", 0o000);
    refresh(&n, &["r.md"]).await.map_err(|e| format!("{e:?}"))?;
    assert!(databases(told.recv().await)?);
    let answer = view(&n, "db.md", None).await;
    assert_eq!((answer.total, failed(&answer)), (0, true));
    // It stays unread after a second try.
    n.svc.catch_up().await.map_err(|e| format!("{e:?}"))?;
    assert!(failed(&view(&n, "db.md", None).await));
    mode(&n, "r.md", 0o644);
    refresh(&n, &["r.md"]).await.map_err(|e| format!("{e:?}"))?;
    assert!(databases(told.recv().await)?);
    let answer = view(&n, "db.md", None).await;
    assert_eq!((answer.total, failed(&answer)), (1, false));
    // A whole scan reads it too.
    mode(&n, "r.md", 0o000);
    refresh(&n, &["r.md"]).await.map_err(|e| format!("{e:?}"))?;
    mode(&n, "r.md", 0o644);
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(view(&n, "db.md", None).await.incomplete, None);
    Ok(())
}

#[tokio::test]
async fn what_is_asked_is_read_from_the_file() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", &row("ops/a", "s: a\n"))]).await;
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
             BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
        )
    })
    .await?;
    let value = |answer: RowOfNote| answer.row.expect("row").cells["s"].value.clone();
    let b = Some(CellValue::Text("b".into()));
    // Written, not indexed: the second path is not even visited, and both are kept.
    n.write("r.md", row("ops/a", "s: b\n"));
    n.write("new.md", row("ops/new", ""));
    n.write("z.md", page("more", "[]", "[]"));
    assert!(refresh(&n, &["r.md", "new.md", "z.md"]).await.is_err());
    assert!(failed(&view(&n, "db.md", None).await));
    assert_eq!(
        value(note(&n, "r.md").await.map_err(|e| format!("{e:?}"))?),
        b
    );
    let asked = row_of(&n, id_at("ops", "a")).await;
    assert!(
        matches!(asked, Err(devbox_protocol::Fail::Internal(_))),
        "{asked:?}"
    );
    db.write(|tx| tx.execute_batch("DROP TRIGGER owned_row_failure"))
        .await?;
    // By ID the index first catches up.
    let more = ask(&n, by_id("more"), None, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((more.path.as_str(), more.incomplete), ("z.md", None));
    let new = row_of(&n, id_at("ops", "new"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(new.row.expect("row").path, "new.md");
    let answer = view(&n, "db.md", None).await;
    assert_eq!((answer.total, answer.incomplete), (2, None));

    // Changed outside and not seen yet: the answer has the file, then the index does.
    n.write("db.md", ops().replace("전체", "모두"));
    let answer = view(&n, "db.md", None).await;
    assert_eq!(answer.definition.expect("definition").views[0].name, "모두");
    n.write("r.md", row("ops/a", "s: z\n"));
    let z = Some(CellValue::Text("z".into()));
    assert_eq!(
        value(note(&n, "r.md").await.map_err(|e| format!("{e:?}"))?),
        z
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let rows = n.svc.s.index.rows_of("templates", "ops".into()).await;
            let rows = rows.expect("rows");
            let seen = rows.iter().find(|r| r.path == "r.md").expect("row");
            if seen.record.values[0].1.value == z {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_definition_problem_and_a_double_id_are_answers() -> T {
    let odd = page("odd", "[]", "[]").replace("\"version\":1", "\"version\":2");
    let n = fixture(&[
        ("a.md", &page("two", FIELDS, VIEWS)),
        ("b.md", &page("two", FIELDS, VIEWS)),
        ("odd.md", &page("odd", "[]", r#"[{"id":"v"}]"#)),
        ("later.md", &odd),
        ("broken.md", "```devbox-db\n{\n```\n"),
        ("plain.md", "본문"),
        ("templates/db.md", &page("kept", FIELDS, VIEWS)),
        ("r.md", &row("two/x", "s: a\n")),
    ])
    .await;
    for path in ["a.md", "b.md"] {
        let answer = view(&n, path, None).await;
        let problem = answer.problem.expect("shared ID");
        assert_eq!(problem.kind, ProblemKind::SameId);
        assert_eq!(problem.paths, ["a.md", "b.md"]);
        assert_eq!(
            (answer.definition, answer.view, answer.groups),
            (None, None, vec![])
        );
        assert_eq!((answer.id.as_deref(), answer.total), (Some("two"), 1));
    }
    let first = ask(&n, by_id("two"), None, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (first.path.as_str(), first.problem.map(|p| p.kind)),
        ("a.md", Some(ProblemKind::SameId))
    );
    let broken = view(&n, "broken.md", None).await;
    assert_eq!(broken.problem.map(|p| p.kind), Some(ProblemKind::BadJson));
    assert_eq!((broken.id, broken.groups), (None, vec![]));
    let shaped = ask(&n, by_id("odd"), None, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(shaped.path, "later.md");
    for at in [
        by_path("plain.md"),
        by_path("gone.md"),
        by_path("templates/db.md"),
        by_id("kept"),
        by_id("none"),
    ] {
        assert_eq!(domain(ask(&n, at, None, None).await), NotesError::NotFound);
    }
    let shared = note(&n, "r.md").await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(shared.page.map(|p| p.path).as_deref(), Some("a.md"));
    assert_eq!(shared.definition, None);
    assert_eq!(shared.problem.map(|p| p.kind), Some(ProblemKind::SameId));
    Ok(())
}

#[tokio::test]
async fn a_view_shows_its_own_columns_and_a_note_says_which_row_it_is() -> T {
    let value = "s: gone\nnum: 2\nw: 숨김\n";
    let n = fixture(&[
        ("db.md", &ops()),
        ("none.md", &page("empty", "[]", "[]")),
        ("r.md", &row("ops/a", value)),
        ("same-1.md", &row("ops/s", "")),
        ("same-2.md", &row("ops/s", "")),
        ("lost.md", &row("nowhere/a", "s: a\n")),
        ("e.md", &row("empty/a", "")),
        ("plain.md", "본문"),
        ("templates/r.md", &row("ops/t", "")),
    ])
    .await;
    let table = view(&n, "db.md", Some("gone")).await;
    assert_eq!((table.view.as_deref(), table.total), (Some("all"), 3));
    assert_eq!(
        (table.title.as_str(), table.id.as_deref()),
        ("db", Some("ops"))
    );
    assert_eq!(paths(&table), ["r.md", "same-1.md", "same-2.md"]);
    let cells: Vec<&String> = table.groups[0].rows[0].cells.keys().collect();
    assert_eq!(cells, ["s"]);
    let board = view(&n, "db.md", Some("k")).await;
    let options: Vec<Option<&str>> = board.groups.iter().map(|g| g.option.as_deref()).collect();
    assert_eq!(options, [Some("a"), Some("b"), Some("z"), None]);
    assert_eq!(board.groups[3].count, 3);
    assert!(matches!(
        board.groups[3].rows[0].cells["s"].issue,
        Some(CellIssue::Unknown { .. })
    ));
    let none = view(&n, "none.md", None).await;
    assert_eq!(
        (none.view, none.groups, none.count, none.total),
        (None, vec![], 1, 1)
    );

    let answer = note(&n, "r.md").await.map_err(|e| format!("{e:?}"))?;
    let found = answer.row.expect("row");
    assert_eq!(
        (found.id.as_deref(), found.title.as_str()),
        (Some("a"), "r")
    );
    let cells: Vec<&String> = found.cells.keys().collect();
    assert_eq!(cells, ["num", "s", "w"], "every field");
    assert_eq!(answer.database.as_deref(), Some("ops"));
    assert_eq!(
        answer.page.map(|p| (p.path, p.title)),
        Some(("db.md".into(), "db".into()))
    );
    assert_eq!(answer.definition.map(|d| d.id), Some("ops".into()));
    let again = row_of(&n, id_at("ops", "a"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(again.row, Some(found));

    let same = row_of(&n, id_at("ops", "s"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let same = same.row.expect("row");
    assert_eq!(same.path, "same-1.md");
    let paths = vec!["same-1.md".to_owned(), "same-2.md".to_owned()];
    assert_eq!(same.problem, Some(RowProblem::SameId { paths }));

    let lost = note(&n, "lost.md").await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (lost.database.as_deref(), lost.page),
        (Some("nowhere"), None)
    );
    assert!(lost.row.is_some_and(|r| r.cells.is_empty()));
    for path in ["plain.md", "templates/r.md", "db.md"] {
        let answer = note(&n, path).await.map_err(|e| format!("{e:?}"))?;
        assert_eq!((answer.row, answer.database), (None, None), "{path}");
    }
    for at in [
        id_at("ops", "none"),
        id_at("ops", "t"),
        RowAt::Path {
            path: "gone.md".into(),
        },
    ] {
        assert_eq!(domain(row_of(&n, at).await), NotesError::NotFound);
    }
    assert!(n.svc.s.first_scan_ended.load(Ordering::SeqCst));
    Ok(())
}
