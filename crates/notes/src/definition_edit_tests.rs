//! `notes.database_update` over an owned vault: the definition becomes the wanted one,
//! and nothing around it changes.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::database_view_tests::{row, view};
use crate::definition::{Page, read_page};
use crate::definition_edit::change;
use crate::definition_json::{read_json, write_definition};
use crate::fixture::*;
use crate::row_ops_tests::after_read;
use crate::*;

mod unknown;
mod window;

const WAIT: Duration = Duration::from_secs(10);
/// What a page has around its block, with blocks that are not it.
const TOP: &str = "---\ntitle: '운영'   # 메모\n---\n# 운영  \n\n```json\n{ \"a\":1 }\n```\n\n> ```devbox-db\n> {}\n> ```\n\n";
const END: &str = "\n뒤 글\t\n\n~~~text\n```devbox-db\n```\n~~~\n끝";

fn page(json: &str) -> String {
    format!("{TOP}```devbox-db\n{json}```\n{END}")
}
/// The same block between fences that this app does not write itself.
fn tildes(json: &str) -> String {
    format!("{TOP}  ~~~~devbox-db extra\n{json}  ~~~~\n{END}")
}
/// The same file as another program on Windows writes it.
fn windows(text: &str) -> String {
    format!("\u{feff}{}", text.replace('\n', "\r\n"))
}

#[derive(serde::Deserialize)]
struct Fixture {
    changes: Changes,
}
#[derive(serde::Deserialize)]
struct Changes {
    before: Vec<String>,
    each: Vec<Each>,
}
#[derive(serde::Deserialize)]
struct Each {
    name: String,
    change: DatabaseChange,
    /// The lines of `before` that change, and what is there after it.
    lines: Vec<(String, Vec<String>)>,
}

fn listed() -> (String, Vec<Each>) {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../tests/fixtures/definitions.json")).expect("fixture");
    let Changes { before, each } = fixture.changes;
    (before.join("\n") + "\n", each)
}
/// The definition of the listed changes.
fn before() -> String {
    listed().0
}
fn replaced(text: &str, name: &str, parts: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (old, new) in parts {
        assert_eq!(text.matches(old).count(), 1, "{name}: {old}");
        text = text.replace(old, new);
    }
    text
}

fn read(text: &str) -> Definition {
    match read_page(text) {
        Page::Ready { definition, .. } => definition,
        _ => panic!("no definition: {text}"),
    }
}
fn request(definition: &Definition, change: DatabaseChange) -> UpdateDatabase {
    UpdateDatabase {
        path: "db.md".into(),
        id: definition.id.clone(),
        rev: definition.rev.clone(),
        change,
    }
}
async fn send(n: &Nx, p: UpdateDatabase) -> R<Definition> {
    let sent = tokio::time::timeout(WAIT, n.svc.database_update(p)).await;
    let answer = sent.expect("an answer in time");
    answer.map(|updated| updated.definition)
}
/// What the index has of the page, without reading its file.
async fn indexed(n: &Nx) -> Option<Definition> {
    let found = n.svc.s.index.database_at("templates", "db.md".into()).await;
    found.expect("index")?.record.found.ok()
}
fn stale() -> NotesError {
    let (what, current) = (ChangedPart::Definition, None);
    NotesError::StateChanged { what, current }
}
fn rename(key: &str, name: &str) -> DatabaseChange {
    let (key, name) = (key.into(), name.into());
    DatabaseChange::RenameField { key, name }
}
fn remove_field(key: &str) -> DatabaseChange {
    DatabaseChange::RemoveField { key: key.into() }
}
fn remove_view(id: &str) -> DatabaseChange {
    DatabaseChange::RemoveView { id: id.into() }
}
fn options(key: &str, options: &[(&str, &str)]) -> DatabaseChange {
    let choice = |(value, name): &(&str, &str)| Choice {
        value: (*value).into(),
        name: (*name).into(),
    };
    DatabaseChange::SetOptions {
        key: key.into(),
        options: options.iter().map(choice).collect(),
    }
}
fn text_field(key: &str) -> Field {
    Field {
        key: key.into(),
        r#type: FieldType::Text,
        name: "새 속성".into(),
        options: None,
    }
}
fn table(id: &str) -> View {
    View {
        id: id.into(),
        name: "새 표".into(),
        r#type: ViewType::Table,
        columns: Vec::new(),
        group_by: None,
        filters: Vec::new(),
        sort: Vec::new(),
    }
}

#[tokio::test]
async fn each_change_writes_the_listed_definition() -> T {
    let (before, each) = listed();
    // As another editor may have written it.
    let compact: String = before.lines().map(str::trim).collect::<String>() + "\n";
    let n = fixture(&[("db.md", &page(&before))]).await;
    for Each {
        name,
        change: wanted,
        lines,
    } in each
    {
        for (old, _) in &lines {
            assert_eq!(before.lines().filter(|line| line == old).count(), 1);
        }
        let mut after = String::new();
        for line in before.lines() {
            match lines.iter().find(|(old, _)| old == line) {
                Some((_, new)) => new.iter().for_each(|line| after += &format!("{line}\n")),
                None => after += &format!("{line}\n"),
            }
        }
        for (file, expected) in [
            (page(&before), page(&after)),
            (windows(&page(&compact)), windows(&page(&after))),
            (tildes(&compact), tildes(&after)),
        ] {
            n.write("db.md", &file);
            let p = request(&read(&file), wanted.clone());
            let answer = send(&n, p.clone()).await.expect(&name);
            assert_eq!(n.read("db.md"), expected, "{name}");
            assert_eq!(answer, read(&expected), "{name}");
            assert_eq!(indexed(&n).await, Some(answer.clone()), "{name}");

            // Asked for again after a lost answer.
            let written = n.identity("db.md");
            assert_eq!(send(&n, p).await.expect(&name), answer, "{name}");
            assert_eq!(n.identity("db.md"), written, "{name}: written twice");
        }
    }

    // As it is wanted, though not as it would be written. The title is no property.
    n.write("db.md", page(&compact));
    let shown = read(&page(&compact));
    let same = DatabaseChange::SetView {
        origins: None,
        view: shown.views[1].clone(),
    };
    for there in [same, remove_field("title"), remove_view("gone")] {
        let answer = send(&n, request(&shown, there.clone())).await;
        assert_eq!(answer.expect("there"), shown, "{there:?}");
        assert_eq!(n.read("db.md"), page(&compact), "{there:?}");
    }
    Ok(())
}

#[tokio::test]
async fn the_second_window_changes_nothing() -> T {
    let start = page(&before());
    let n = fixture(&[("db.md", &start)]).await;
    let shown = read(&start);

    // Another view, but the same definition: it is not put together.
    let first = send(&n, request(&shown, remove_view("all"))).await;
    let first = first.expect("the first");
    let file = (n.read("db.md"), n.identity("db.md"));
    let mut board = shown.views[1].clone();
    board.name = "판".into();
    for late in [
        DatabaseChange::SetView {
            view: board,
            origins: None,
        },
        rename("due", "마감"),
        // What it changes is gone, and that is the reason it hears.
        DatabaseChange::SetView {
            origins: None,
            view: shown.views[0].clone(),
        },
        DatabaseChange::AddField {
            field: text_field("memo"),
            view: Some("all".into()),
        },
        remove_field("status"),
        rename("gone", "없음"),
        options("status", &[("yes", "예")]),
    ] {
        let refused = send(&n, request(&shown, late.clone())).await;
        assert_eq!(domain(refused), stale(), "{late:?}");
    }
    let again = send(&n, request(&shown, remove_view("all"))).await;
    assert_eq!(again.expect("the same"), first);
    assert_eq!((n.read("db.md"), n.identity("db.md")), file);

    // The other one writes between the read and the write.
    for (theirs, same) in [("마감", true), ("끝", false)] {
        n.write("db.md", &start);
        let (path, once) = (n.vault().join("db.md"), AtomicBool::new(false));
        let write = replaced(&start, "theirs", &[("기한", theirs)]);
        let other = write.clone();
        after_read(&n, move || {
            if !once.swap(true, Ordering::SeqCst) {
                std::fs::write(&path, &write).expect("the other window");
            }
        });
        let answer = send(&n, request(&shown, rename("due", "마감"))).await;
        match same {
            true => assert_eq!(answer.expect("the same"), read(&other)),
            false => assert_eq!(domain(answer), stale()),
        }
        assert_eq!(n.read("db.md"), other);
    }
    *n.svc.s.after_read.lock().expect("hook") = None;

    // The page is not the one that was shown any more.
    let other = replaced(&start, "id", &[(r#""id": "ops""#, r#""id": "ops2""#)]);
    let plain = "# 운영\n".to_owned();
    for text in [other, plain] {
        n.write("db.md", &text);
        let refused = send(&n, request(&shown, rename("due", "마감"))).await;
        assert_eq!(domain(refused), stale());
        assert_eq!(n.read("db.md"), text);
    }
    let broken = replaced(&start, "json", &[(r#""version": 1,"#, r#""version": 1"#)]);
    n.write("db.md", &broken);
    let NotesError::DefinitionProblem { problem } =
        domain(send(&n, request(&shown, rename("due", "마감"))).await)
    else {
        panic!("a broken definition is not changed");
    };
    let line = TOP.lines().count() as u32 + 4;
    assert_eq!(
        (problem.kind, problem.line),
        (ProblemKind::BadJson, Some(line))
    );
    assert_eq!(n.read("db.md"), broken);

    // It is gone: also for what would have been there already.
    std::fs::remove_file(n.vault().join("db.md"))?;
    for late in [rename("due", "마감"), remove_field("gone")] {
        let refused = send(&n, request(&shown, late)).await;
        assert_eq!(domain(refused), stale());
    }
    assert!(!n.vault().join("db.md").exists());

    // A page of the templates folder is no definition, and one outside is no note.
    n.write("templates/db.md", &start);
    for (path, error) in [
        ("templates/db.md", stale()),
        (".trash/db.md", NotesError::OutOfVault),
    ] {
        let mut p = request(&shown, rename("due", "마감"));
        p.path = path.into();
        assert_eq!(domain(send(&n, p).await), error);
    }
    assert_eq!(n.read("templates/db.md"), start);
    Ok(())
}

#[tokio::test]
async fn a_removed_field_keeps_its_values() -> T {
    let start = page(&before());
    let rows = [
        (
            "a.md",
            row(
                "ops/a",
                "due: 2026-12-30 # 확인\nstatus: todo\nkind: [a, b]\n",
            ),
        ),
        ("b.md", row("ops/b", "status: done\ndue: '곧'\n")),
    ];
    let n = fixture(&[
        ("db.md", &start),
        (rows[0].0, &rows[0].1),
        (rows[1].0, &rows[1].1),
    ])
    .await;
    let hashes = || {
        rows.each_ref()
            .map(|(path, _)| Sha256::digest(n.read(path)))
    };
    let whole = View {
        columns: vec!["status".into(), "kind".into(), "due".into()],
        ..table("whole")
    };
    let added = request(&read(&start), DatabaseChange::AddView { view: whole });
    let mut shown = send(&n, added).await.expect("a view");
    let first = view(&n, "db.md", Some("whole")).await;
    let files = hashes();
    let due = shown.fields[1].clone();
    assert_eq!(due.key, "due");

    shown = send(&n, request(&shown, remove_field("due")))
        .await
        .expect("removed");
    let without = view(&n, "db.md", Some("whole")).await;
    let cells = |view: &DatabaseView| -> Vec<Row> {
        view.groups
            .iter()
            .flat_map(|group| group.rows.clone())
            .collect()
    };
    assert!(
        cells(&without)
            .iter()
            .all(|row| !row.cells.contains_key("due"))
    );
    assert_eq!(cells(&without).len(), 2);

    let again = DatabaseChange::AddField {
        field: due,
        view: Some("whole".into()),
    };
    send(&n, request(&shown, again)).await.expect("added again");
    let last = view(&n, "db.md", Some("whole")).await;
    assert_eq!(cells(&last), cells(&first));
    assert!(cells(&last).iter().all(|row| row.cells.contains_key("due")));
    // A choice that is left out neither.
    let shown = last.definition.expect("definition");
    send(&n, request(&shown, options("status", &[("done", "완료")])))
        .await
        .expect("left out");
    assert_eq!(hashes(), files);
    Ok(())
}

#[tokio::test]
async fn limits_and_names_are_checked_before_writing() -> T {
    let list = |count: usize, item: fn(usize) -> String| {
        (0..count).map(item).collect::<Vec<_>>().join(",")
    };
    let full = page(&format!(
        "{{\"version\":1,\"id\":\"ops\",\"fields\":[{}],\"views\":[{}]}}\n",
        list(64, |n| format!(
            r#"{{"key":"f{n}","type":"text","name":"n"}}"#
        )),
        list(32, |n| format!(
            r#"{{"id":"v{n}","name":"n","type":"table"}}"#
        )),
    ));
    let start = page(&before());
    let n = fixture(&[("db.md", &start)]).await;
    let add = |key: &str, view: Option<&str>| DatabaseChange::AddField {
        field: text_field(key),
        view: view.map(Into::into),
    };
    let add_view = |view: View| DatabaseChange::AddView { view };
    use ProblemKind as K;
    for (file, wanted, kind, at, found) in [
        (
            &full,
            add("memo", None),
            K::Limit,
            "fields",
            Some("65개(64개까지)"),
        ),
        (
            &full,
            add_view(table("n")),
            K::Limit,
            "views",
            Some("33개(32개까지)"),
        ),
        (
            &start,
            options("status", &[("todo", "할 일"), ("yes", "예")]),
            K::BadName,
            "fields[0].options[1].value",
            Some("yes"),
        ),
        (
            &start,
            options("kind", &[("a", "A"), ("a", "B")]),
            K::Repeated,
            "fields[2].options[1].value",
            Some("a"),
        ),
        (
            &start,
            add("title", None),
            K::BadName,
            "fields[3].key",
            Some("title"),
        ),
        (
            &start,
            rename("due", ""),
            K::BadName,
            "fields[1].name",
            Some(""),
        ),
        // One with this name that is not the same.
        (
            &start,
            add("due", None),
            K::Repeated,
            "fields[3].key",
            Some("due"),
        ),
        (
            &start,
            add_view(table("kanban")),
            K::Repeated,
            "views[2].id",
            Some("kanban"),
        ),
        (
            &start,
            add_view(View {
                columns: vec!["gone".into()],
                ..table("n")
            }),
            K::UnknownName,
            "views[2].columns[0]",
            Some("gone"),
        ),
        (
            &start,
            add_view(View {
                group_by: Some("due".into()),
                r#type: ViewType::Board,
                ..table("n")
            }),
            K::WrongShape,
            "views[2].groupBy",
            None,
        ),
    ] {
        n.write("db.md", file);
        let refused = domain(send(&n, request(&read(file), wanted)).await);
        // No line: it would be one of a text that is not there.
        let problem = DefinitionProblem {
            kind,
            at: Some(at.into()),
            line: None,
            found: found.map(Into::into),
            paths: Vec::new(),
        };
        assert_eq!(refused, NotesError::DefinitionProblem { problem });
        assert_eq!(&n.read("db.md"), file, "{at}");
    }

    let shown = read(&start);
    let grouped = send(&n, request(&shown, remove_field("status"))).await;
    let views = vec!["상태별".to_owned()];
    assert_eq!(domain(grouped), NotesError::FieldInUse { views });
    let set = |view: View| DatabaseChange::SetView {
        view,
        origins: None,
    };
    let board = shown.views[1].clone();
    for wanted in [
        // Another type, no such view, a board without a group and a table with one.
        set(table("kanban")),
        set(table("gone")),
        set(View {
            group_by: None,
            ..board.clone()
        }),
        set(View {
            group_by: Some("status".into()),
            ..shown.views[0].clone()
        }),
        add_view(View {
            group_by: Some("status".into()),
            ..table("n")
        }),
        rename("gone", "이름"),
        options("gone", &[]),
        options("due", &[("a", "A")]),
        add("memo", Some("gone")),
    ] {
        let refused = send(&n, request(&shown, wanted.clone())).await;
        assert_eq!(domain(refused), NotesError::InvalidInput, "{wanted:?}");
    }
    assert_eq!(n.read("db.md"), start);
    Ok(())
}
