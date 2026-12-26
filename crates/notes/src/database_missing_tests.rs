//! What an answer says when the index does not have, or no longer has, what is asked.

use std::time::Duration;

use devbox_protocol::Fail;

use crate::database_view_tests::*;
use crate::fixture::*;
use crate::index::analyze;
use crate::*;

fn internal<V: std::fmt::Debug>(answer: R<V>) {
    assert!(matches!(answer, Err(Fail::Internal(_))), "{answer:?}");
}

#[tokio::test]
async fn nothing_is_called_missing_while_something_could_not_be_read() -> T {
    let other = page("other", "[]", "[]");
    let n = fixture(&[
        ("db.md", &ops()),
        ("other.md", &other),
        ("r.md", &row("ops/a", "s: a\n")),
        ("s.md", &row("ops/b", "")),
        ("t.md", &row("other/c", "")),
    ])
    .await;
    // A row and a definition that are there and cannot be read.
    mode(&n, "r.md", 0o000);
    mode(&n, "other.md", 0o000);
    refresh(&n, &["r.md", "other.md"])
        .await
        .map_err(|e| format!("{e:?}"))?;
    internal(row_of(&n, id_at("ops", "a")).await);
    internal(row_of(&n, id_at("ops", "none")).await);
    internal(ask(&n, by_id("other"), None, None).await);
    internal(note(&n, "t.md").await);
    internal(row_of(&n, id_at("other", "c")).await);
    // What is found is answered.
    let found = row_of(&n, id_at("ops", "b"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(found.page.map(|p| p.path).as_deref(), Some("db.md"));
    assert!(ask(&n, by_id("ops"), None, None).await.is_ok());
    mode(&n, "r.md", 0o644);
    mode(&n, "other.md", 0o644);
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let gone = row_of(&n, id_at("ops", "none")).await;
    assert_eq!(domain(gone), NotesError::NotFound);

    // A scan that could not list a folder, with nothing left behind.
    std::fs::create_dir(n.vault().join("locked"))?;
    mode(&n, "locked", 0o000);
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    mode(&n, "locked", 0o755);
    internal(row_of(&n, id_at("ops", "none")).await);
    internal(ask(&n, by_id("none"), None, None).await);
    assert!(row_of(&n, id_at("ops", "a")).await.is_ok());
    Ok(())
}

#[tokio::test]
async fn an_indexed_note_that_is_gone_leaves_the_index() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", &row("ops/a", ""))]).await;
    std::fs::remove_file(n.vault().join("r.md"))?;
    assert_eq!(domain(note(&n, "r.md").await), NotesError::NotFound);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let rows = n.svc.s.index.rows_of("templates", "ops".into()).await;
            if rows.expect("rows").is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_page_is_refused_when_its_rows_no_longer_stand_there() -> T {
    let names: Vec<(String, String)> = (0..300)
        .map(|i| {
            let value = format!("s: a\nnum: {i}\n");
            (format!("{i:03}.md"), row(&format!("ops/r{i:03}"), &value))
        })
        .collect();
    let definition = ops();
    let mut notes = vec![("db.md", definition.as_str())];
    notes.extend(names.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let n = fixture(&notes).await;

    // A new value that is indexed while its notice is still to come.
    for (asked, value) in [("k", "s: b\nnum: 299\n"), ("all", "s: a\nnum: -1\n")] {
        let first = view(&n, "db.md", Some(asked)).await;
        let cursor = first.groups[0].next_cursor.clone().expect("more");
        let text = row("ops/r299", value);
        let changed = analyze("299.md", format!("new-{asked}"), Some(&text));
        n.svc.s.index.upsert(vec![changed]).await?;
        let next = ask(&n, by_path("db.md"), Some(asked), Some(&cursor)).await;
        assert_eq!(domain(next), NotesError::StaleCursor, "{asked}");
    }
    Ok(())
}

#[tokio::test]
async fn a_shared_id_names_at_most_twenty_notes() -> T {
    let definition = page("copied", "[]", "[]");
    let row_text = row("ops/a", "");
    let mut names: Vec<(String, &str)> = (0..25)
        .map(|i| (format!("page-{i:02}.md"), definition.as_str()))
        .collect();
    names.extend((0..25).map(|i| (format!("row-{i:02}.md"), row_text.as_str())));
    let ops = ops();
    let mut notes = vec![("db.md", ops.as_str())];
    notes.extend(names.iter().map(|(p, t)| (p.as_str(), *t)));
    let n = fixture(&notes).await;

    let paths = |problem: Option<RowProblem>| match problem {
        Some(RowProblem::SameId { paths }) => paths,
        other => panic!("{other:?}"),
    };
    let listed = view(&n, "db.md", None).await;
    assert_eq!(listed.total, 25);
    for row in &listed.groups[0].rows {
        assert_eq!(paths(row.problem.clone()).len(), 20);
    }
    let last = note(&n, "row-24.md").await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(paths(last.row.expect("row").problem).len(), 20);
    let definition = listed.definition.expect("definition");
    let refused = n.svc.row_update(UpdateRow {
        rev: None,
        database: ShownDatabase {
            path: "db.md".into(),
            id: definition.id,
            fields_rev: definition.fields_rev,
        },
        path: "row-24.md".into(),
        row: Some("a".into()),
        change: RowChange::Set {
            key: "w".into(),
            was: None,
            value: Some(CellValue::Text("a".into())),
        },
        view: None,
    });
    let NotesError::RowProblem { problem } = domain(refused.await) else {
        panic!("a shared row is not changed");
    };
    assert_eq!(paths(Some(problem)).len(), 20);
    let copy = view(&n, "page-24.md", None).await;
    assert_eq!(copy.problem.expect("shared").paths.len(), 20);
    Ok(())
}
