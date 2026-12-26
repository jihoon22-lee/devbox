//! The vault folder alone brings every database back. A copy inside the vault is a
//! problem with a name, not a guess.
use std::collections::BTreeMap;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::database_view_tests::{ask, by_id, by_path, note, page, refresh, row, view};
use crate::fixture::*;
use crate::*;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder of the copy");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let to = to.join(entry.file_name());
        match entry.file_type().expect("its kind").is_dir() {
            true => copy(&entry.path(), &to),
            false => std::fs::copy(entry.path(), to).map(drop).expect("a file"),
        }
    }
}
/// Every file below `folder` with its SHA-256.
fn hashes(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(next).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(folder).expect("below").to_string_lossy();
            let hash = Sha256::digest(std::fs::read(&path).expect("a file"));
            found.insert(name.into_owned(), hash.to_vec());
        }
    }
    found
}

/// What the app is told about a vault, without the versions of its index. A cursor has
/// one too: what stays is where the page ends.
#[derive(Debug, PartialEq)]
struct Told {
    /// Every page of every view.
    pages: Vec<DatabaseView>,
    rows: Vec<RowOfNote>,
    texts: Vec<(String, String)>,
    links: Vec<Vec<Backlink>>,
}

async fn every_page(n: &Nx, path: &str, id: &str) -> Vec<DatabaseView> {
    let first = ask(n, by_path(path), Some(id), None).await.expect("a view");
    assert_eq!(first.view.as_deref(), Some(id));
    let next = |page: &DatabaseView| -> Vec<String> {
        let cursors = page.groups.iter().map(|group| group.next_cursor.clone());
        cursors.flatten().collect()
    };
    let mut left = next(&first);
    let mut pages = vec![first];
    while let Some(cursor) = left.pop() {
        let page = ask(n, by_path(path), Some(id), Some(&cursor)).await;
        let page = page.expect("a page");
        left.extend(next(&page));
        pages.push(page);
    }
    for page in &mut pages {
        page.rev.clear();
        for group in &mut page.groups {
            group.next_cursor = group.next_cursor.take().map(|_| "more".into());
        }
    }
    pages
}
async fn told(n: &Nx, databases: &[&str]) -> Told {
    let mut told = Told {
        pages: Vec::new(),
        rows: Vec::new(),
        texts: Vec::new(),
        links: Vec::new(),
    };
    for path in databases {
        let definition = view(n, path, None).await.definition.expect("definition");
        for shown in definition.views {
            told.pages.extend(every_page(n, path, &shown.id).await);
        }
    }
    for path in crate::vault::scan(&n.vault()).files {
        let mut row = note(n, &path).await.expect("a note");
        row.rev.clear();
        told.rows.push(row);
        let at = || NotePath { path: path.clone() };
        let links = n.svc.backlinks(at()).await.expect("backlinks");
        told.links.push(links.items);
        let read = n.svc.read(at()).await.expect("a note");
        told.texts.push((read.path, read.text));
    }
    told
}

async fn definition(n: &Nx, path: &str) -> Definition {
    view(n, path, None).await.definition.expect("definition")
}
async fn shown(n: &Nx, path: &str) -> ShownDatabase {
    let definition = definition(n, path).await;
    ShownDatabase {
        path: path.into(),
        id: definition.id,
        fields_rev: definition.fields_rev,
    }
}
async fn change(n: &Nx, path: &str, change: &str) {
    let shown = definition(n, path).await;
    let changed = n.svc.database_update(UpdateDatabase {
        path: path.into(),
        id: shown.id,
        rev: shown.rev,
        change: serde_json::from_str(change).expect("a change"),
    });
    changed.await.expect("changed");
}
async fn set(n: &Nx, database: &str, path: &str, row: &str, key: &str, value: &str) {
    let changed = n.svc.row_update(UpdateRow {
        rev: None,
        database: shown(n, database).await,
        path: path.into(),
        row: Some(row.into()),
        change: RowChange::Set {
            key: key.into(),
            was: None,
            value: Some(CellValue::Text(value.into())),
        },
        view: None,
    });
    changed.await.expect("changed");
}

#[tokio::test]
async fn a_copied_vault_answers_every_view_the_same() -> T {
    const OPS: &str = "운영/운영 점검.md";
    const ASSETS: &str = "자산/자산.md";
    let assets = page(
        "assets",
        r#"[{"key":"kind","type":"select","name":"종류","options":[{"value":"pc","name":"PC"}],"x-unit":"대"}]"#,
        r#"[{"id":"all","name":"전체","type":"table","columns":["kind"],"filters":[],"sort":[]}]"#,
    );
    // What the app does not write itself: more than one page of rows, unknown and
    // unfitting values, comments, a template and a note that is in no database.
    let odd = "---\n# 손으로 씀\ntitle: '점검'\ndevbox-row: 'ops/odd' # 행\nstatus: \"할 일\"\ndue: 곧\nmemo: \"숨은 값\"\n담당: 김\nodd: {x: 1}\n---\n[[운영 점검]]과 [[옮긴 점검]]\n\n---\n끝";
    let mut notes = vec![
        ("운영/점검.md".to_owned(), odd.to_owned()),
        (ASSETS.into(), assets),
        ("자산/pc.md".into(), row("assets/pc", "kind: pc\n")),
        ("자산/모름.md".into(), row("assets", "kind: 화분\n")),
        (
            "templates/행.md".into(),
            row("ops/template", "status: todo\n"),
        ),
        ("메모.md".into(), "[[점검]] 옆의 메모\n".into()),
    ];
    notes.extend((0..300).map(|i| {
        let status = ["todo", "doing", "done", ""][i % 4];
        let values = format!("status: {status}\ndue: 2026-12-{:02}\n", i % 28 + 1);
        (
            format!("운영/행/{i:03}.md"),
            row(&format!("ops/r{i:03}"), &values),
        )
    }));
    let notes: Vec<(&str, &str)> = notes
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let n = fixture(&notes).await;

    // The rest is made as the app makes it.
    let made = n.svc.database_create(CreateDatabase {
        folder: "운영".into(),
        name: "운영 점검".into(),
        id: "ops".into(),
    });
    assert_eq!(made.await.expect("a database").path, OPS);
    for wanted in [
        r#"{"kind":"add_field","field":{"key":"due","type":"date","name":"기한"},"view":"all"}"#,
        r#"{"kind":"add_field","field":{"key":"memo","type":"text","name":"메모"},"view":null}"#,
        r#"{"kind":"add_view","view":{"id":"open","name":"남은 일","type":"table","columns":["due"],
            "filters":[{"key":"status","op":"is","value":"doing"},{"key":"due","op":"after","value":"2026-12-03"}],
            "sort":[{"key":"due","dir":"desc"},{"key":"title","dir":"asc"}]}}"#,
    ] {
        change(&n, OPS, wanted).await;
    }
    let database = shown(&n, OPS).await;
    for (id, title) in [("same", "점검"), ("moved", "옮긴 점검")] {
        let made = n.svc.row_create(CreateRow {
            database: database.clone(),
            id: id.into(),
            title: title.into(),
        });
        let made = made.await.expect("a row");
        set(&n, OPS, &made.path, id, "status", "doing").await;
        set(&n, OPS, &made.path, id, "due", "2026-12-30").await;
    }
    let moved = n
        .renamed("운영/옮긴 점검.md", "운영/지난 일/옮긴 점검.md")
        .await?;
    assert_eq!(moved.state, RenameState::Done);
    let attached = n.svc.row_attach(AttachRow {
        rev: n.file_rev("메모.md"),
        database: shown(&n, ASSETS).await,
        path: "메모.md".into(),
        id: "memo".into(),
        seen: Vec::new(),
    });
    attached.await.expect("a row");

    let files = hashes(&n.vault());
    let before = told(&n, &[OPS, ASSETS]).await;
    assert_eq!(hashes(&n.vault()), files);
    // The vault has what this is about.
    let page = |view: &'static str| {
        let shown = move |page: &&DatabaseView| page.view.as_deref() == Some(view);
        before.pages.iter().filter(shown)
    };
    assert_eq!(
        page("all").count(),
        3,
        "two of one table and one of the other"
    );
    assert_eq!(page("kanban").count(), 5, "one more for each group");
    let open = page("open").next().expect("the view");
    assert!(open.count > 2 && open.count < open.total && open.total == 303);
    let named = open.groups[0].rows.iter().filter(|r| r.title == "점검");
    assert_eq!(named.count(), 1, "the other one has no status that fits");
    let at = before
        .texts
        .iter()
        .position(|(path, _)| path == "운영/점검.md");
    let odd_row = before.rows[at.expect("listed")].row.clone().expect("a row");
    let issue = |key: &str| odd_row.cells[key].issue.clone();
    assert!(matches!(issue("status"), Some(CellIssue::Unknown { .. })));
    assert_eq!(
        (issue("due"), issue("memo")),
        (Some(CellIssue::Invalid), None)
    );
    assert!(before.links.iter().any(|links| links.len() == 1));

    let other = Nx::empty();
    copy(&n.vault(), &other.vault());
    other.svc.rescan().await.expect("scan the copy");
    let after = told(&other, &[OPS, ASSETS]).await;
    assert!(after == before, "{after:?}\n\n{before:?}");
    assert_eq!(hashes(&other.vault()), files);
    assert_eq!(hashes(&n.vault()), files);
    Ok(())
}

#[tokio::test]
async fn a_folder_copied_inside_the_vault_is_a_named_problem() -> T {
    let database = crate::database_view_tests::ops();
    let n = fixture(&[
        ("운영/점검표.md", &database),
        ("운영/a.md", &row("ops/a", "s: a\n")),
        ("운영/b.md", &row("ops/b", "s: b\nnum: 2\n")),
    ])
    .await;
    let first = told(&n, &["운영/점검표.md"]).await;
    let ops = shown(&n, "운영/점검표.md").await;

    let original = definition(&n, "운영/점검표.md").await;
    copy(&n.vault().join("운영"), &n.vault().join("운영 사본"));
    n.svc.rescan().await.expect("scan");
    let files = hashes(&n.vault());
    let both = ["운영 사본/점검표.md", "운영/점검표.md"];
    for at in [by_path(both[0]), by_path(both[1]), by_id("ops")] {
        let answer = ask(&n, at, None, None).await.expect("an answer");
        let problem = answer.problem.expect("a problem");
        assert_eq!(problem.kind, ProblemKind::SameId);
        assert_eq!(problem.paths, both);
        assert_eq!((answer.definition, answer.groups), (None, Vec::new()));
    }
    let update = n
        .svc
        .database_update(UpdateDatabase {
            path: both[1].into(),
            id: original.id,
            rev: original.rev,
            change: DatabaseChange::RenameField {
                key: "s".into(),
                name: "다른 이름".into(),
            },
        })
        .await;
    assert_eq!(
        domain(update),
        NotesError::StateChanged {
            what: ChangedPart::Definition,
            current: None
        }
    );
    assert_eq!(hashes(&n.vault()), files);
    // Nobody knows which of the two is meant, so nothing is changed or made.
    for path in ["운영/a.md", "운영 사본/a.md"] {
        for page in both {
            let mut database = ops.clone();
            database.path = page.into();
            let change = RowChange::Set {
                key: "num".into(),
                was: None,
                value: Some(CellValue::Text("1".into())),
            };
            let refused = n.svc.row_update(UpdateRow {
                rev: None,
                database: database.clone(),
                path: path.into(),
                row: Some("a".into()),
                change,
                view: None,
            });
            let (what, current) = (ChangedPart::Definition, None);
            let stale = NotesError::StateChanged { what, current };
            assert_eq!(domain(refused.await), stale);
            let (id, title) = ("c".into(), "새 행".into());
            let refused = n.svc.row_create(CreateRow {
                database,
                id,
                title,
            });
            assert_eq!(domain(refused.await), stale);
        }
    }
    assert_eq!(hashes(&n.vault()), files);

    std::fs::remove_dir_all(n.vault().join("운영 사본"))?;
    refresh(&n, &["운영 사본"]).await.expect("refresh");
    assert_eq!(told(&n, &["운영/점검표.md"]).await, first);
    Ok(())
}
