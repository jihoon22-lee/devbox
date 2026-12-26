//! New databases and rows over an owned vault: the files they are, one for one request,
//! and what is there already is shown before a note becomes a row.
use std::time::Duration;

use crate::database_view_tests::{id_at, mode, note, ops, page, refresh, row, row_of, view};
use crate::fixture::*;
use crate::row_ops_tests::trouble;
use crate::*;

mod attach;

const WAIT: Duration = Duration::from_secs(10);
const DEFAULT: &str = include_str!("../tests/fixtures/default-definition.txt");
const FAIL_ROWS: &str = "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
    BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;";
const FAIL_PAGES: &str = "CREATE TRIGGER owned_page_failure BEFORE INSERT ON notes_databases
    BEGIN SELECT RAISE(ABORT, 'owned page failure'); END;";

/// The definition at `path` as the screen has it.
async fn shown(n: &Nx, path: &str) -> ShownDatabase {
    let definition = view(n, path, None).await.definition.expect("definition");
    ShownDatabase {
        path: path.into(),
        id: definition.id,
        fields_rev: definition.fields_rev,
    }
}
async fn database(n: &Nx, folder: &str, name: &str, id: &str) -> R<DatabaseCreated> {
    let made = n.svc.database_create(CreateDatabase {
        folder: folder.into(),
        name: name.into(),
        id: id.into(),
    });
    let made = tokio::time::timeout(WAIT, made).await;
    made.expect("an answer in time")
}
async fn new_row(n: &Nx, database: &ShownDatabase, id: &str, title: &str) -> R<RowMade> {
    let made = n.svc.row_create(CreateRow {
        database: database.clone(),
        id: id.into(),
        title: title.into(),
    });
    let made = tokio::time::timeout(WAIT, made).await;
    made.expect("an answer in time")
}
fn made(path: &str, id: &str) -> RowMade {
    let (path, id) = (path.into(), id.into());
    RowMade { path, id }
}
fn taken(path: &str, free: &str) -> NotesError {
    let (path, free) = (path.into(), free.into());
    NotesError::IdTaken { path, free }
}
fn stale() -> NotesError {
    let (what, current) = (ChangedPart::Definition, None);
    NotesError::StateChanged { what, current }
}
fn internal<V: std::fmt::Debug>(answer: R<V>) {
    let failed = matches!(answer, Err(devbox_protocol::Fail::Internal(_)));
    assert!(failed, "{answer:?}");
}
fn files(n: &Nx) -> Vec<String> {
    crate::vault::scan(&n.vault()).files
}
async fn rescan(n: &Nx) {
    n.svc.rescan().await.expect("scan");
}

#[tokio::test]
async fn created_files_are_exactly_these() -> T {
    let broken = page("broken", "[]", "[]").replace("\"version\":1", "\"version\":2");
    let n = fixture(&[
        ("운영/메모.md", "메모\n"),
        ("broken.md", &broken),
        ("templates/t.md", &page("tpl", "[]", "[]")),
        ("templates/r.md", &row("ops/tpl", "")),
    ])
    .await;
    let answer = database(&n, "운영", "운영 점검", "ops").await;
    let answer = answer.expect("a database");
    assert_eq!(
        (answer.path.as_str(), answer.id.as_str()),
        ("운영/운영 점검.md", "ops")
    );
    let text = format!("---\ntitle: 운영 점검\n---\n# 운영 점검\n\n```devbox-db\n{DEFAULT}```\n");
    assert_eq!(n.read(&answer.path), text);

    // A row goes beside the definition, and the view has it before the answer.
    let ops = shown(&n, &answer.path).await;
    let (id, title) = ("재시작-후-로그-점검", "재시작 후 로그 점검");
    let answer = new_row(&n, &ops, id, &format!("  {title} ")).await;
    let first = format!("운영/{title}.md");
    assert_eq!(answer.expect("a row"), made(&first, id));
    let text = "---\ntitle: 재시작 후 로그 점검\ndevbox-row: ops/재시작-후-로그-점검\n---\n";
    assert_eq!(n.read(&first), text);
    let listed = view(&n, &ops.path, None).await;
    assert_eq!((listed.total, listed.problem), (1, None));
    assert_eq!(listed.groups[0].rows[0].id.as_deref(), Some(id));

    // A name that is there gets a number. No file is written over, indexed or not.
    n.write("운영/새 글.md", "사용자의 글");
    let answer = new_row(&n, &ops, "new", "새 글").await;
    assert_eq!(answer.expect("a row"), made("운영/새 글 2.md", "new"));
    assert_eq!(n.read("운영/새 글.md"), "사용자의 글");
    assert_eq!(
        n.read("운영/새 글 2.md"),
        "---\ntitle: 새 글\ndevbox-row: ops/new\n---\n"
    );
    let answer = database(&n, "운영", "운영 점검", "ops-2").await;
    let answer = answer.expect("a database");
    assert_eq!(answer.path, "운영/운영 점검 2.md");
    let second = n.read(&answer.path);
    assert!(second.starts_with("---\ntitle: 운영 점검\n---\n# 운영 점검\n"));
    assert!(second.contains("\n  \"id\": \"ops-2\",\n"));

    // An ID that is used, also by a definition that is broken, and the next free one.
    let before = files(&n);
    for (id, path, free) in [
        ("ops", "운영/운영 점검.md", "ops-3"),
        ("ops-2", "운영/운영 점검 2.md", "ops-2-2"),
        ("broken", "broken.md", "broken-2"),
    ] {
        let refused = domain(database(&n, "", "다른 이름", id).await);
        assert_eq!(refused, taken(path, free));
    }
    let refused = domain(new_row(&n, &ops, "new", "다른 이름").await);
    assert_eq!(refused, taken("운영/새 글 2.md", "new-2"));
    // What cannot be an ID or a name, and folders where nothing would be a database.
    for id in ["", "a b", "-a", "a/b", &"가".repeat(65)] {
        let refused = domain(database(&n, "", "이름", id).await);
        assert_eq!(refused, NotesError::InvalidName, "{id}");
        let refused = domain(new_row(&n, &ops, id, "이름").await);
        assert_eq!(refused, NotesError::InvalidName, "{id}");
    }
    for name in ["", " ", "???", "a\nb"] {
        let refused = domain(database(&n, "", name, "x").await);
        assert_eq!(refused, NotesError::InvalidName, "{name}");
        let refused = domain(new_row(&n, &ops, "x", name).await);
        assert_eq!(refused, NotesError::InvalidName, "{name}");
    }
    for (folder, error) in [
        ("../x", NotesError::InvalidName),
        (".trash", NotesError::InvalidName),
        ("templates", NotesError::InvalidInput),
        ("templates/x", NotesError::InvalidInput),
    ] {
        let refused = domain(database(&n, folder, "이름", "x").await);
        assert_eq!(refused, error, "{folder}");
    }
    let mut other = ops.clone();
    other.fields_rev = "0".into();
    let refused = domain(new_row(&n, &other, "x", "이름").await);
    assert_eq!(refused, stale());
    assert_eq!(files(&n), before);

    // The top folder, the IDs of the templates, and a row ID of another database.
    let answer = database(&n, "", "맨 위", "tpl").await;
    assert_eq!(answer.expect("a database").path, "맨 위.md");
    let top = shown(&n, "맨 위.md").await;
    let answer = new_row(&n, &top, "new", "점검").await;
    assert_eq!(answer.expect("a row"), made("점검.md", "new"));
    let answer = new_row(&n, &ops, "tpl", "견본").await;
    assert_eq!(answer.expect("a row"), made("운영/견본.md", "tpl"));

    // Whatever the title, the note is read as having it.
    for (at, title) in [
        "#657",
        "Yes",
        "null",
        "2026-12-30: 장애",
        "[긴급] '점검'",
        "\"따옴표\" 와 \\",
        "devbox-db ```",
        "---",
    ]
    .into_iter()
    .enumerate()
    {
        let answer = new_row(&n, &top, &format!("t{at}"), title).await;
        let answer = answer.expect(title);
        let text = n.read(&answer.path);
        assert_eq!(
            frontmatter::parse(&text).0.title.as_deref(),
            Some(title),
            "{text}"
        );
        assert_eq!(n.index_title(&answer.path).await?, title);
        let there = note(&n, &answer.path).await.expect("note").row;
        assert_eq!(there.expect("a row").id, Some(answer.id));
        let answer = database(&n, "db", title, &format!("d{at}")).await;
        let there = view(&n, &answer.expect(title).path, None).await;
        assert_eq!((there.title.as_str(), there.problem), (title, None));
    }
    assert_eq!(
        n.read("657.md"),
        "---\ntitle: \"#657\"\ndevbox-row: tpl/t0\n---\n"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repeated_create_makes_one_row() -> T {
    let mut n = fixture(&[("db.md", &ops()), ("메모.md", "메모\n")]).await;
    let ops = shown(&n, "db.md").await;
    // Its answer is lost.
    new_row(&n, &ops, "a", "점검").await.expect("a row");
    database(&n, "", "자산", "assets").await.expect("a page");
    let there = files(&n);
    let again = async |n: &Nx| {
        let row = domain(new_row(n, &ops, "a", "점검").await);
        assert_eq!(row, taken("점검.md", "a-2"));
        let page = domain(database(n, "", "자산", "assets").await);
        assert_eq!(page, taken("자산.md", "assets-2"));
        assert_eq!(files(n), there);
    };
    again(&n).await;

    // The daemon starts again: which IDs are used is known after its first scan.
    n.restart();
    let row = domain(new_row(&n, &ops, "a", "점검").await);
    let page = domain(database(&n, "", "자산", "assets").await);
    assert_eq!((row, page), (NotesError::Scanning, NotesError::Scanning));
    assert_eq!(files(&n), there);
    rescan(&n).await;
    again(&n).await;

    // The file is written and the index is not. Nothing more is written until it is.
    for (id, asked_first) in [("b", true), ("c", false)] {
        trouble(&n, FAIL_ROWS).await?;
        internal(new_row(&n, &ops, id, id).await);
        let there = files(&n);
        assert!(there.contains(&format!("{id}.md")));
        internal(new_row(&n, &ops, id, id).await);
        internal(new_row(&n, &ops, "other", id).await);
        trouble(&n, "DROP TRIGGER owned_row_failure").await?;
        if asked_first {
            let found = row_of(&n, id_at("ops", id)).await.expect("the row");
            assert_eq!(found.row.expect("the row").path, "b.md");
        }
        let refused = domain(new_row(&n, &ops, id, id).await);
        assert_eq!(refused, taken(&format!("{id}.md"), &format!("{id}-2")));
        assert_eq!(files(&n), there);
    }
    trouble(&n, FAIL_PAGES).await?;
    internal(database(&n, "", "로그", "logs").await);
    trouble(&n, "DROP TRIGGER owned_page_failure").await?;
    let refused = domain(database(&n, "", "로그", "logs").await);
    assert_eq!(refused, taken("로그.md", "logs-2"));

    // Two at once.
    let n = std::sync::Arc::new(n);
    let rows = [(); 2].map(|()| {
        let (n, ops) = (n.clone(), ops.clone());
        tokio::spawn(async move { new_row(&n, &ops, "d", "함께").await })
    });
    let pages = [(); 2].map(|()| {
        let n = n.clone();
        tokio::spawn(async move { database(&n, "", "같이", "both").await })
    });
    let [a, b] = rows;
    let (won, lost) = match (a.await?, b.await?) {
        (Ok(won), lost) | (lost, Ok(won)) => (won, lost),
        both => panic!("{both:?}"),
    };
    assert_eq!(
        (won, domain(lost)),
        (made("함께.md", "d"), taken("함께.md", "d-2"))
    );
    let [a, b] = pages;
    let (won, lost) = match (a.await?, b.await?) {
        (Ok(won), lost) | (lost, Ok(won)) => (won, lost),
        both => panic!("{both:?}"),
    };
    assert_eq!(
        (won.path.as_str(), domain(lost)),
        ("같이.md", taken("같이.md", "both-2"))
    );
    let numbered = files(&n).into_iter().filter(|path| path.contains(" 2."));
    assert_eq!(numbered.count(), 0);

    // A folder and a note that cannot be read stop nobody.
    n.write("locked/a.md", "잠긴 글");
    n.write("닫힌 글.md", "글");
    mode(&n, "locked", 0o000);
    mode(&n, "닫힌 글.md", 0o000);
    rescan(&n).await;
    refresh(&n, &["닫힌 글.md"]).await.expect("refresh");
    let scan_error = n.svc.s.scan_error.load(std::sync::atomic::Ordering::SeqCst);
    assert!(!scan_error, "nor do they have every request scan again");
    let row = new_row(&n, &ops, "e", "그래도").await;
    let page = database(&n, "", "그래도 표", "still").await;
    let attached = attach::attach(&n, &ops, "메모.md", "f", &[]).await;
    mode(&n, "locked", 0o755);
    mode(&n, "닫힌 글.md", 0o644);
    assert_eq!(row.expect("a row"), made("그래도.md", "e"));
    assert_eq!(page.expect("a database").path, "그래도 표.md");
    assert_eq!(attached.expect("a row"), made("메모.md", "f"));
    Ok(())
}

#[tokio::test]
async fn a_repeated_create_scans_again_when_the_last_scan_failed() -> T {
    let mut n = fixture(&[("db.md", &ops()), ("메모.md", "메모\n")]).await;
    let ops = shown(&n, "db.md").await;
    for (id, fails_again) in [("a", false), ("b", true)] {
        // The file is written and the index is not, nor is it by the first scan after a
        // restart, which has forgotten what the index lacks.
        trouble(&n, FAIL_ROWS).await?;
        internal(new_row(&n, &ops, id, id).await);
        n.restart();
        internal(n.svc.rescan().await);
        let there = files(&n);
        if fails_again {
            // Nobody knows which IDs are used.
            let row = domain(new_row(&n, &ops, id, id).await);
            let page = domain(database(&n, "", "자산", "assets").await);
            let attached = domain(attach::attach(&n, &ops, "메모.md", id, &[]).await);
            assert_eq!(
                [row, page, attached],
                [(); 3].map(|()| NotesError::Scanning)
            );
            assert_eq!(files(&n), there);
            assert_eq!(n.read("메모.md"), "메모\n");
        }
        trouble(&n, "DROP TRIGGER owned_row_failure").await?;
        let refused = domain(new_row(&n, &ops, id, id).await);
        assert_eq!(refused, taken(&format!("{id}.md"), &format!("{id}-2")));
        assert_eq!(files(&n), there);
    }
    assert_eq!(view(&n, "db.md", None).await.total, 2);
    Ok(())
}

#[tokio::test]
async fn review_links_are_occupied_and_parents_are_exact() -> T {
    use std::os::unix::fs::symlink;
    let n = fixture(&[("db.md", &ops()), ("templates/base.md", "unchanged")]).await;
    symlink("templates/new.md", n.vault().join("new.md"))?;
    let db = shown(&n, "db.md").await;
    let made = new_row(&n, &db, "new", "new").await.expect("other name");
    assert_eq!(made.path, "new 2.md");
    assert!(!n.vault().join("templates/new.md").exists());
    symlink("templates", n.vault().join("alias"))?;
    assert!(database(&n, "alias/new", "book", "another").await.is_err());
    assert!(!n.vault().join("templates/new").exists());
    Ok(())
}

#[tokio::test]
async fn review_complete_paths_including_collision_suffix_fit() -> T {
    let n = fixture(&[]).await;
    let folder = vec!["a".repeat(179); 5].join("/");
    let title = "가".repeat(40);
    assert_eq!(
        domain(database(&n, &folder, &"가".repeat(50), "long").await),
        NotesError::InvalidName
    );
    let made = database(&n, &folder, &title, "one").await.expect("fits");
    assert!(crate::vault::valid_note_path(&made.path));
    assert_eq!(
        domain(database(&n, &folder, &title, "two").await),
        NotesError::InvalidName
    );
    Ok(())
}

#[tokio::test]
async fn review_an_occupied_name_needs_no_read_permission() -> T {
    let n = fixture(&[("db.md", &ops()), ("secret.md", "other")]).await;
    let db = shown(&n, "db.md").await;
    mode(&n, "secret.md", 0);
    let made = new_row(&n, &db, "test", "secret").await;
    mode(&n, "secret.md", 0o644);
    assert_eq!(made.expect("suffix").path, "secret 2.md");
    assert_eq!(n.read("secret.md"), "other");
    Ok(())
}

#[tokio::test]
async fn look_limit_refuses_both_creates_before_writing() -> T {
    let n = fixture(&[("db.md", &ops()), ("private.md", "private")]).await;
    mode(&n, "private.md", 0o000);
    rescan(&n).await;
    let db = shown(&n, "db.md").await;
    new_row(&n, &db, "first", "first")
        .await
        .expect("other unreadable note");
    let index = n.svc.s.index.bound_db().await?;
    index.write(|tx| {
        tx.execute("WITH RECURSIVE files(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM files WHERE i+1 <= ?1 - (SELECT count(*) FROM notes_files))
            INSERT INTO notes_files(path,title,hash,unread) SELECT i || '.md','t','hash',0 FROM files",[crate::vault::MAX_NOTES])
    }).await?;
    let before = files(&n);
    for _ in 0..2 {
        assert_eq!(
            domain(new_row(&n, &db, "check", "check").await),
            NotesError::NoteLimit
        );
    }
    assert_eq!(
        domain(database(&n, "", "another", "another").await),
        NotesError::NoteLimit
    );
    assert_eq!(files(&n), before);
    n.write("omitted.md", row("ops/check", ""));
    refresh(&n, &["omitted.md"]).await.expect("overflow");
    std::fs::remove_file(n.vault().join("first.md"))?;
    refresh(&n, &["first.md"]).await.expect("one slot");
    let before = files(&n);
    assert_eq!(
        domain(new_row(&n, &db, "check", "duplicate").await),
        NotesError::NoteLimit
    );
    assert_eq!(files(&n), before);
    refresh(&n, &["1.md"]).await.expect("another slot");
    assert_eq!(
        domain(new_row(&n, &db, "check", "duplicate").await),
        taken("omitted.md", "check-2")
    );
    assert_eq!(files(&n), before);
    mode(&n, "private.md", 0o644);
    Ok(())
}

#[tokio::test]
async fn look_vault_is_rechecked_after_waiting_to_allocate_an_id() -> T {
    let n = fixture(&[("db.md", &ops())]).await;
    let held = n.svc.s.ids.lock().await;
    let waiting = n.svc.choosing();
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut waiting)
            .await
            .is_err()
    );
    std::fs::rename(n.vault(), n.home.join("previous"))?;
    n.write("db.md", ops());
    n.write("other.md", row("ops/taken", ""));
    drop(held);
    assert_eq!(domain(waiting.await), NotesError::Scanning);
    Ok(())
}
