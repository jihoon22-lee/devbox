use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devbox_core::{HubMessage, HubReceiver, IndexDb};
use devbox_protocol::router::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, Semaphore};

use crate::database_index::{IndexedDatabase, IndexedRow, RowProblem, StoredValue};
use crate::fixture::*;
use crate::properties::{CellValue, Form};
use crate::*;

const TEMPLATES: &str = "templates";

fn page(id: &str) -> String {
    format!(
        "# 점검\n\n```devbox-db\n{{\"version\":1,\"id\":\"{id}\",\"fields\":[],\"views\":[]}}\n```\n"
    )
}
fn row(named: &str, rest: &str) -> String {
    format!("---\ndevbox-row: {named}\n{rest}---\n본문\n")
}
fn text(value: &str) -> Option<CellValue> {
    Some(CellValue::Text(value.into()))
}

async fn rows(n: &Nx, database: &str) -> Vec<IndexedRow> {
    let rows = n.svc.s.index.rows_of(TEMPLATES, database.into()).await;
    rows.expect("rows_of")
}
async fn row_at(n: &Nx, path: &str) -> Option<IndexedRow> {
    let row = n.svc.s.index.row_at(TEMPLATES, path.into()).await;
    row.expect("row_at")
}
async fn database_at(n: &Nx, path: &str) -> Option<IndexedDatabase> {
    let database = n.svc.s.index.database_at(TEMPLATES, path.into()).await;
    database.expect("database_at")
}
async fn databases_with(n: &Nx, id: &str) -> Vec<IndexedDatabase> {
    let databases = n.svc.s.index.databases_with(TEMPLATES, id.into()).await;
    databases.expect("databases_with")
}
fn paths(rows: &[IndexedRow]) -> Vec<&str> {
    rows.iter().map(|r| r.path.as_str()).collect()
}
fn kind(database: &IndexedDatabase) -> Option<ProblemKind> {
    database.record.found.as_ref().err().map(|p| p.kind)
}

#[tokio::test]
async fn rows_and_definitions_are_stored_as_read() -> T {
    let full = row(
        "ops/a1 # 행",
        "title: 첫 점검\ntags: [x]\n# 주석\nstatus: 'open'\nwhen: 2026-12-30\ndone:\nwho: [a, b]\nodd: {x: 1}\n",
    );
    let large = "x".repeat(devbox_documents::NOTE_LIMIT as usize + 1);
    let n = fixture(&[
        ("db.md", &page("ops")),
        ("templates/db.md", &page("ops")),
        (".trash/2026-12-01/db.md", &page("ops")),
        ("two-a.md", &page("two")),
        (
            "two-b.md",
            "```devbox-db\n{\"version\":1,\"id\":\"two\"}\n```\n",
        ),
        ("broken.md", "```devbox-db\n{\n```\n"),
        ("rows/a.md", &full),
        ("rows/bom.md", &format!("\u{feff}{}", row("ops/bom", ""))),
        ("rows/no-slash.md", &row("ops", "")),
        ("rows/no-id.md", &row("\"ops/\"", "")),
        ("rows/bad-id.md", &row("ops/a b", "")),
        ("rows/bad-twice.md", &row("ops/a b", "k: 1\nk: 2\n")),
        ("rows/bad-database.md", &row("o ps/x", "")),
        ("rows/twice.md", &row("ops/t", "k: 1\nk: 2\n")),
        ("rows/same-1.md", &row("ops/s", "")),
        ("rows/same-2.md", &row("'ops/s'", "k: 1\nk: 2\n")),
        ("rows/other.md", &row("other/s", "")),
        ("rows/list.md", "---\ndevbox-row: [ops/l]\n---\n"),
        ("rows/open.md", "---\ndevbox-row: ops/o\n"),
        (
            "rows/too-large.md",
            &row("ops/big", &format!("k: {}\n", "x".repeat(64 * 1024))),
        ),
        ("rows/body.md", "devbox-row: ops/body\n"),
        ("templates/row.md", &row("ops/a1", "")),
        (".trash/2026-12-01/row.md", &row("ops/a1", "")),
    ])
    .await;
    n.write("large.md", &large);
    n.write("binary.md", [0xff, 0xfe]);
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;

    let ops = rows(&n, "ops").await;
    assert_eq!(
        paths(&ops),
        [
            "rows/a.md",
            "rows/bad-id.md",
            "rows/bad-twice.md",
            "rows/bom.md",
            "rows/no-id.md",
            "rows/no-slash.md",
            "rows/same-1.md",
            "rows/same-2.md",
            "rows/twice.md",
        ]
    );
    let at = |path: &str| &ops.iter().find(|r| r.path == path).expect("row").record;
    let a = at("rows/a.md");
    assert_eq!((a.row.as_deref(), &a.problem), (Some("a1"), &None));
    assert_eq!(ops[0].title, "첫 점검");
    let stored = |form, value, raw: Option<&str>, line| StoredValue {
        form,
        value,
        raw: raw.map(Into::into),
        line,
    };
    let expected = [
        ("status", stored(Form::Single, text("open"), None, 6)),
        ("when", stored(Form::Plain, text("2026-12-30"), None, 7)),
        ("done", stored(Form::Empty, None, None, 8)),
        (
            "who",
            stored(
                Form::FlowList,
                Some(CellValue::List(vec!["a".into(), "b".into()])),
                None,
                9,
            ),
        ),
        ("odd", stored(Form::Unsupported, None, Some("{x: 1}"), 10)),
    ];
    let expected: Vec<(String, StoredValue)> =
        expected.into_iter().map(|(k, v)| (k.into(), v)).collect();
    assert_eq!(a.values, expected);
    for (path, id) in [("rows/no-slash.md", None), ("rows/no-id.md", None)] {
        assert_eq!((at(path).row.as_deref(), &at(path).problem), (id, &None));
    }
    assert_eq!(at("rows/bom.md").row.as_deref(), Some("bom"));
    let bad = at("rows/bad-id.md");
    assert_eq!(
        (&bad.row, &bad.problem),
        (&None, &Some(RowProblem::BadRowId))
    );
    assert!(matches!(
        at("rows/bad-twice.md").problem,
        Some(RowProblem::Twice { .. })
    ));
    let twice = at("rows/twice.md");
    assert_eq!(
        twice.problem,
        Some(RowProblem::Twice {
            key: "k".into(),
            first: 3,
            second: 4
        })
    );
    assert_eq!(twice.values.len(), 1);
    assert_eq!(twice.values[0].1.value, text("1"));
    let same = Some(RowProblem::SameId {
        paths: vec!["rows/same-1.md".into(), "rows/same-2.md".into()],
    });
    assert_eq!(at("rows/same-1.md").problem, same);
    // Said over the note's own problem: this one also has a name twice.
    assert_eq!(at("rows/same-2.md").problem, same);
    // A template with the same row ID is not counted.
    assert_eq!(
        row_at(&n, "rows/a.md").await.and_then(|r| r.record.problem),
        None
    );
    assert_eq!(
        row_at(&n, "rows/same-2.md").await.map(|r| r.record.problem),
        Some(same)
    );
    // The same row ID in another database is another row, kept without any definition.
    assert_eq!(rows(&n, "other").await[0].record.problem, None);
    for path in [
        "rows/open.md",
        "rows/list.md",
        "rows/too-large.md",
        "rows/body.md",
        "db.md",
    ] {
        assert_eq!(row_at(&n, path).await, None, "{path}");
    }

    let db = database_at(&n, "db.md").await.expect("definition");
    assert_eq!(
        (db.title.as_str(), db.record.id.as_deref()),
        ("db", Some("ops"))
    );
    assert_eq!(db.record.found.as_ref().map(|d| d.id.as_str()), Ok("ops"));
    assert_eq!(databases_with(&n, "ops").await, [db]);
    let two = databases_with(&n, "two").await;
    assert_eq!(two.len(), 2);
    for found in [&two[0], &two[1]] {
        let problem = found.record.found.as_ref().expect_err("shared id");
        assert_eq!(problem.kind, ProblemKind::SameId);
        assert_eq!(problem.paths, ["two-a.md", "two-b.md"]);
    }
    assert_eq!(database_at(&n, "two-b.md").await, Some(two[1].clone()));
    let broken = database_at(&n, "broken.md").await.expect("kept");
    assert_eq!(broken.record.id, None);
    assert_eq!(kind(&broken), Some(ProblemKind::BadJson));
    assert_eq!(database_at(&n, "rows/a.md").await, None);
    assert_eq!(database_at(&n, ".trash/2026-12-01/db.md").await, None);

    // Templates are left out on reading, by the folder that is asked for now.
    assert_eq!(database_at(&n, "templates/db.md").await, None);
    assert_eq!(row_at(&n, "templates/row.md").await, None);
    let index = &n.svc.s.index;
    let other = "rows";
    assert_eq!(index.row_at(other, "rows/a.md".into()).await?, None);
    assert_eq!(
        paths(&index.rows_of(other, "ops".into()).await?),
        ["templates/row.md"]
    );
    assert!(
        index
            .database_at(other, "templates/db.md".into())
            .await?
            .is_some()
    );
    let shared = index.databases_with(other, "ops".into()).await?;
    assert_eq!(shared.len(), 2);
    assert_eq!(kind(&shared[0]), Some(ProblemKind::SameId));

    assert_eq!(
        index.unread().await?,
        (2, vec!["binary.md".into(), "large.md".into()])
    );
    for i in 0..5 {
        n.write(&format!("z{i}.md"), [0xff]);
    }
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let (count, shown) = index.unread().await?;
    assert_eq!((count, shown.len()), (7, 5));
    Ok(())
}

/// The next `notes.changed`, if one is already there.
async fn published(rx: &mut HubReceiver) -> Option<NotesChanged> {
    match tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
        Ok(Some(HubMessage::Event { payload, .. })) => {
            Some(serde_json::from_str(&payload).expect("notes.changed"))
        }
        Err(_) => None,
        Ok(_) => panic!("the subscription lagged or closed"),
    }
}
fn version(n: &Nx) -> u64 {
    let databases = n.svc.s.databases_rev.load(Ordering::SeqCst);
    assert!(databases <= n.svc.rev(), "never above the notice's rev");
    databases
}
async fn refresh(n: &Nx, paths: &[&str]) -> T {
    let paths = paths.iter().map(|p| (*p).to_owned()).collect();
    n.svc.refresh(paths).await.map_err(|e| format!("{e:?}"))?;
    Ok(())
}
/// The version after the one notice of `paths`, and whether it said `databases`.
async fn after(n: &Nx, rx: &mut HubReceiver, paths: &[&str]) -> (u64, bool) {
    refresh(n, paths).await.expect("refresh");
    let told = published(rx).await.expect("notes.changed");
    assert_eq!(published(rx).await, None, "one notice");
    (version(n), told.databases)
}

#[tokio::test]
async fn only_a_changed_row_or_definition_moves_the_version() -> T {
    let n = Nx::empty();
    let flags = || {
        (
            n.svc.s.first_scan_ended.load(Ordering::SeqCst),
            n.svc.s.scan_failed.load(Ordering::SeqCst),
        )
    };
    n.write("db.md", page("ops"));
    n.write("r.md", row("ops/a", "status: open\n"));
    n.write("plain.md", "x\n");
    let mut rx = n.hub.subscribe("notes.changed");
    assert_eq!((version(&n), flags()), (0, (false, false)));
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let first = published(&mut rx).await.expect("the first scan");
    assert_eq!(
        (version(&n), first.databases, flags()),
        (1, true, (true, false))
    );
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(published(&mut rx).await, None);

    n.write(
        "r.md",
        row("ops/a", "status: open\n").replace("본문", "새 본문"),
    );
    assert_eq!(after(&n, &mut rx, &["r.md"]).await, (1, false), "body only");
    n.write("r.md", row("ops/a", "status: done\n"));
    assert_eq!(after(&n, &mut rx, &["r.md"]).await, (2, true), "value");
    n.write("r.md", row("ops/a", "status: done\ntitle: 새 제목\n"));
    assert_eq!(after(&n, &mut rx, &["r.md"]).await, (3, true), "title");
    std::fs::rename(n.vault().join("r.md"), n.vault().join("s.md"))?;
    assert_eq!(
        after(&n, &mut rx, &["r.md", "s.md"]).await,
        (4, true),
        "path"
    );
    n.write("db.md", page("ops2"));
    assert_eq!(
        after(&n, &mut rx, &["db.md"]).await,
        (5, true),
        "definition"
    );
    std::fs::remove_file(n.vault().join("s.md"))?;
    assert_eq!(after(&n, &mut rx, &["s.md"]).await, (6, true), "removed");
    n.write("plain.md", "y\n");
    assert_eq!(
        after(&n, &mut rx, &["plain.md"]).await,
        (6, false),
        "unrelated"
    );

    // What could not be read moves it too, also when no row changed.
    n.write("plain.md", [0xff]);
    assert_eq!(after(&n, &mut rx, &["plain.md"]).await, (7, true), "unread");
    let folder = n.vault().join("닫힘");
    std::fs::create_dir(&folder)?;
    let mode = |mode| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
    };
    mode(0o000)?;
    let scanned = n.svc.rescan().await;
    mode(0o755)?;
    scanned.map_err(|e| format!("{e:?}"))?;
    let told = published(&mut rx).await.expect("a folder was not read");
    assert_eq!(
        (version(&n), told.databases, flags()),
        (8, true, (true, true))
    );
    assert!(told.paths.is_empty());
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    let told = published(&mut rx).await.expect("read again");
    assert_eq!(
        (version(&n), told.databases, flags()),
        (9, true, (true, false))
    );
    Ok(())
}

#[tokio::test]
async fn a_first_scan_that_fails_still_ends_and_says_so() -> T {
    let n = Nx::empty();
    n.write("r.md", row("ops/a", ""));
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(|tx| tx.execute_batch("ALTER TABLE notes_files RENAME TO notes_paused"))
        .await?;
    let mut rx = n.hub.subscribe("notes.changed");
    assert!(n.svc.rescan().await.is_err());
    assert!(n.svc.s.first_scan_ended.load(Ordering::SeqCst));
    assert!(n.svc.s.scan_failed.load(Ordering::SeqCst));
    let told = published(&mut rx).await.expect("told");
    assert_eq!((told.databases, version(&n)), (true, 1));
    Ok(())
}

#[tokio::test]
async fn a_moved_or_restored_row_keeps_its_id() -> T {
    let text_of = row("ops/a", "status: open\n");
    let n = fixture(&[("db.md", &page("ops")), ("r.md", &text_of)]).await;
    let record = rows(&n, "ops").await.remove(0).record;
    let moved = |path: &str| {
        let n = &n;
        let record = record.clone();
        let path = path.to_owned();
        async move {
            let rows = rows(n, "ops").await;
            assert_eq!(paths(&rows), [path.as_str()]);
            assert_eq!(rows[0].record, record);
        }
    };

    n.renamed("r.md", "s.md").await?;
    moved("s.md").await;
    std::fs::create_dir(n.vault().join("sub"))?;
    std::fs::rename(n.vault().join("s.md"), n.vault().join("sub/s.md"))?;
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    moved("sub/s.md").await;
    let trashed = n
        .svc
        .delete(NotePath {
            path: "sub/s.md".into(),
        })
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(rows(&n, "ops").await.is_empty());
    n.svc
        .restore(RestoreNote {
            trash_path: trashed.trash_path,
            path: "sub/s.md".into(),
        })
        .await
        .map_err(|e| format!("{e:?}"))?;
    moved("sub/s.md").await;
    assert_eq!(n.read("sub/s.md"), text_of);

    // A `devbox-row` edited by hand moves the row to that database.
    n.write("sub/s.md", text_of.replace("ops/a", "other/a"));
    refresh(&n, &["sub/s.md"]).await?;
    assert!(rows(&n, "ops").await.is_empty());
    assert_eq!(paths(&rows(&n, "other").await), ["sub/s.md"]);
    n.write("sub/s.md", &text_of);
    refresh(&n, &["sub/s.md"]).await?;

    // Removing the definition page leaves the rows.
    std::fs::remove_file(n.vault().join("db.md"))?;
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    assert!(databases_with(&n, "ops").await.is_empty());
    moved("sub/s.md").await;
    Ok(())
}

#[tokio::test]
async fn a_failed_index_write_is_repaired_by_the_next_start() -> T {
    let mut n = fixture(&[("r.md", &row("ops/a", "status: open\n"))]).await;
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
             BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
        )
    })
    .await?;
    n.write("r.md", row("ops/a", "status: done\n"));
    assert!(refresh(&n, &["r.md"]).await.is_err());
    db.write(|tx| tx.execute_batch("DROP TRIGGER owned_row_failure"))
        .await?;
    let status = |rows: Vec<IndexedRow>| rows[0].record.values[0].1.value.clone();
    assert_eq!(status(rows(&n, "ops").await), text("open"));
    n.restart();
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(status(rows(&n, "ops").await), text("done"));
    Ok(())
}

#[tokio::test]
async fn a_refresh_that_fails_midway_still_tells_what_it_wrote() -> T {
    let n = fixture(&[("a.md", &row("ops/a", "")), ("b.md", &row("ops/b", ""))]).await;
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows WHEN NEW.path = 'b.md'
             BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
        )
    })
    .await?;
    let before = version(&n);
    n.write("a.md", row("ops/a", "status: done\n"));
    n.write("b.md", row("ops/b", "status: done\n"));
    let mut rx = n.hub.subscribe("notes.changed");
    assert!(refresh(&n, &["a.md", "b.md"]).await.is_err());
    let told = published(&mut rx).await.expect("the first write");
    assert_eq!((told.paths, told.databases), (vec!["a.md".into()], true));
    assert_eq!(version(&n), before + 1);
    Ok(())
}

/// Holds each indexing call until the test lets it go.
struct Held {
    entered: Arc<Notify>,
    go: Arc<Semaphore>,
}
impl NoteSink for Held {
    fn indexed(&self, _: Vec<u8>, _: Vec<SinkNote>) -> BoxFuture<()> {
        let (entered, go) = (self.entered.clone(), self.go.clone());
        Box::pin(async move {
            entered.notify_one();
            go.acquire().await.expect("open gate").forget();
        })
    }
    fn removed(&self, _: Vec<String>) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

#[tokio::test]
async fn each_batch_of_a_scan_is_told_before_the_next_one() -> T {
    let mut n = Nx::empty();
    n.write("a.md", row("ops/a", ""));
    n.write("b.md", row("ops/b", ""));
    let (entered, go) = (Arc::new(Notify::new()), Arc::new(Semaphore::new(0)));
    let held = Held {
        entered: entered.clone(),
        go: go.clone(),
    };
    n.restart_with(Arc::new(held), false);
    let mut rx = n.hub.subscribe("notes.changed");
    let svc = n.svc.clone();
    let scan = tokio::spawn(async move { svc.rescan_by(1).await });
    let next = || tokio::time::timeout(Duration::from_secs(10), entered.notified());
    next().await?;
    assert_eq!(version(&n), 0);
    go.add_permits(1);
    next().await?;
    let told = published(&mut rx).await.expect("the first batch");
    assert_eq!((told.paths, told.databases), (vec!["a.md".into()], true));
    assert_eq!(version(&n), 1);
    assert!(!n.svc.s.first_scan_ended.load(Ordering::SeqCst));
    go.add_permits(1);
    scan.await?.map_err(|e| format!("{e:?}"))?;
    let told = published(&mut rx).await.expect("the end of the scan");
    assert_eq!((told.paths, told.databases), (vec!["b.md".into()], true));
    assert_eq!(version(&n), 2);
    Ok(())
}

/// The `notes` domain as version 4 left it.
const SCHEMA_4: &str = "
CREATE TABLE notes_files(path TEXT PRIMARY KEY, title TEXT NOT NULL, hash TEXT NOT NULL);
CREATE TABLE notes_keys(key TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(key, path));
CREATE INDEX notes_keys_path ON notes_keys(path);
CREATE TABLE notes_links(src TEXT NOT NULL, raw TEXT NOT NULL, key TEXT, heading TEXT,
  kind TEXT NOT NULL, line INTEGER NOT NULL, from_utf16 INTEGER NOT NULL, to_utf16 INTEGER NOT NULL);
CREATE INDEX notes_links_key ON notes_links(key);
CREATE INDEX notes_links_src ON notes_links(src);
CREATE TABLE notes_tags(path TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(path, tag));";

#[tokio::test]
async fn the_old_index_is_rebuilt_without_touching_a_note() -> T {
    let mut n = Nx::empty();
    n.write("db.md", page("ops"));
    n.write(
        "r.md",
        format!("\u{feff}{}", row("ops/a", "status: open\n")),
    );
    let index = IndexDb::open(&n.data.join("index.db"))?;
    index.ensure_domain("notes", 4, SCHEMA_4)?;
    // A kept hash would skip the note.
    let (hash, _) = crate::vault::read_note(&n.vault(), "r.md").ok_or("fixture note")?;
    index
        .write(move |tx| {
            tx.execute(
                "INSERT INTO notes_files(path, title, hash) VALUES ('r.md', 'r', ?1)",
                [hash],
            )
        })
        .await?;
    let files = |n: &Nx| {
        ["db.md", "r.md"].map(|path| {
            let path = n.vault().join(path);
            let bytes = std::fs::read(&path).expect("fixture note");
            let modified = std::fs::metadata(&path).and_then(|m| m.modified());
            (Sha256::digest(bytes), modified.expect("mtime"))
        })
    };
    let before = files(&n);
    n.restart();
    n.svc.rescan().await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(paths(&rows(&n, "ops").await), ["r.md"]);
    assert_eq!(databases_with(&n, "ops").await.len(), 1);
    assert_eq!(files(&n), before);
    Ok(())
}
