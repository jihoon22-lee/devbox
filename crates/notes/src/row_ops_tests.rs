//! `notes.row_update` over an owned vault: one value changes and nothing else, and only
//! what the screen showed is changed.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devbox_core::IndexDb;
use devbox_documents::{Claimed, Expect, SaveDocument};

use crate::fixture::*;
use crate::*;

mod ids;
mod review;
mod shown;
pub(crate) mod window;

const WAIT: Duration = Duration::from_secs(10);
const FIELDS: &str = r#"[
{"key":"t","type":"text","name":"글"},{"key":"u","type":"url","name":"주소"},
{"key":"num","type":"number","name":"수"},{"key":"due","type":"date","name":"기한"},
{"key":"ok","type":"checkbox","name":"확인"},
{"key":"s","type":"select","name":"상태","options":[{"value":"todo","name":"할 일"},{"value":"doing","name":"진행 중"},{"value":"done","name":"완료"}]},
{"key":"st","type":"status","name":"단계","options":[{"value":"todo","name":"할 일"},{"value":"done","name":"완료"}]},
{"key":"m","type":"multi","name":"분류","options":[{"value":"a","name":"A"},{"value":"b","name":"B"},{"value":"c","name":"C"}]},
{"key":"memo","type":"text","name":"메모"}]"#;
const VIEWS: &str = r#"[
{"id":"all","name":"전체","type":"table","columns":["t","u","num","due","ok","s","st","m","memo"],"filters":[],"sort":[]},
{"id":"doing","name":"하는 일","type":"table","columns":["s"],"filters":[{"key":"title","op":"filled"},{"key":"s","op":"is","value":"doing"}],"sort":[]}]"#;
const ROW: &str = "---\n# 점검\ntitle: 점검\ndevbox-row: ops/r1\nt: 'old text' # memo\nu: \"http://a.example\"\nnum: 12   # 수\ndue: 2026-12-30\nok: false\ns: todo # 확인함\nst: todo\nm:\n  - a # 첫째\n  - b\nodd: {x: 1}\n---\n본문 `---`\n\n---\n끝";

fn page(id: &str, fields: &str, views: &str) -> String {
    format!(
        "# 점검\n\n```devbox-db\n{{\"version\":1,\"id\":\"{id}\",\"fields\":{fields},\"views\":{views}}}\n```\n"
    )
}
fn ops() -> String {
    page("ops", FIELDS, VIEWS)
}
fn row(named: &str, rest: &str) -> String {
    format!("---\ndevbox-row: {named}\n{rest}---\n본문\n")
}
fn text(value: &str) -> Option<CellValue> {
    Some(CellValue::Text(value.into()))
}
fn list(items: &[&str]) -> Option<CellValue> {
    let items = items.iter().map(|item| (*item).to_owned());
    Some(CellValue::List(items.collect()))
}

async fn all(n: &Nx) -> DatabaseView {
    let at = DatabaseAt::Path {
        path: "db.md".into(),
    };
    let asked = n.svc.database_view(ViewParams {
        at,
        view: Some("all".into()),
        cursor: None,
    });
    asked.await.expect("view")
}
/// The definition as the screen has it.
async fn shown(n: &Nx) -> ShownDatabase {
    let definition = all(n).await.definition.expect("definition");
    ShownDatabase {
        path: "db.md".into(),
        id: definition.id,
        fields_rev: definition.fields_rev,
    }
}
/// What the index has of a property.
async fn seen(n: &Nx, path: &str, key: &str) -> Option<CellValue> {
    let view = all(n).await;
    let mut rows = view.groups.iter().flat_map(|group| &group.rows);
    let row = rows.find(|row| row.path == path).expect("row");
    row.cells.get(key).and_then(|cell| cell.value.clone())
}
/// What the note says of a property now.
async fn asked(n: &Nx, path: &str, key: &str) -> Option<CellValue> {
    let at = RowAt::Path { path: path.into() };
    let answer = tokio::time::timeout(WAIT, n.svc.row(RowParams { at })).await;
    let row = answer.expect("no wait").expect("row").row.expect("a row");
    row.cells.get(key).and_then(|cell| cell.value.clone())
}

fn set(key: &str, was: Option<CellValue>, value: Option<CellValue>) -> RowChange {
    let key = key.into();
    RowChange::Set { key, was, value }
}
fn request(
    database: &ShownDatabase,
    path: &str,
    row: Option<&str>,
    change: RowChange,
) -> UpdateRow {
    UpdateRow {
        rev: None,
        database: database.clone(),
        path: path.into(),
        row: row.map(Into::into),
        change,
        view: None,
    }
}
async fn send(n: &Nx, p: UpdateRow) -> R<RowUpdated> {
    let sent = tokio::time::timeout(WAIT, n.svc.row_update(p)).await;
    sent.expect("an answer in time")
}
/// Changes the row `ops/r1` in `r.md` with the definition as it is now.
async fn change(n: &Nx, change: RowChange) -> R<RowUpdated> {
    let database = shown(n).await;
    send(n, request(&database, "r.md", Some("r1"), change)).await
}
fn start(n: &Nx, p: UpdateRow) -> tokio::task::JoinHandle<R<RowUpdated>> {
    let svc = n.svc.clone();
    tokio::spawn(async move { svc.row_update(p).await })
}
async fn ended(task: tokio::task::JoinHandle<R<RowUpdated>>) -> R<RowUpdated> {
    let ended = tokio::time::timeout(WAIT, task).await;
    ended.expect("an answer in time").expect("joined")
}
fn updated(row: &str, value: Option<CellValue>) -> RowUpdated {
    RowUpdated {
        path: "r.md".into(),
        row: row.into(),
        value,
        left: None,
    }
}
fn changed(what: ChangedPart, current: Option<CellValue>) -> NotesError {
    NotesError::StateChanged { what, current }
}
fn front(problem: FrontProblem) -> NotesError {
    NotesError::FrontProblem { problem }
}
/// Runs `act` between each read and the write after it.
pub(crate) fn after_read(n: &Nx, act: impl Fn() + Send + Sync + 'static) {
    *n.svc.s.after_read.lock().expect("hook") = Some(Arc::new(act));
}
pub(crate) async fn trouble(n: &Nx, sql: &'static str) -> T {
    let db = IndexDb::open(&n.data.join("index.db"))?;
    db.write(move |tx| tx.execute_batch(sql)).await?;
    Ok(())
}

#[tokio::test]
async fn one_cell_changes_one_value() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW)]).await;
    let mut file = ROW.to_owned();
    for (key, was, value, before, after) in [
        (
            "t",
            text("old text"),
            text("#657: 새 글"),
            "t: 'old text' #",
            "t: \"#657: 새 글\" #",
        ),
        (
            "u",
            text("http://a.example"),
            text("https://b.example/?q=1"),
            "http://a.example",
            "https://b.example/?q=1",
        ),
        (
            "num",
            text("12"),
            text("-3.5"),
            "num: 12   #",
            "num: -3.5   #",
        ),
        (
            "due",
            text("2026-12-30"),
            text("2027-01-02"),
            "2026-12-30",
            "2027-01-02",
        ),
        ("ok", text("false"), text("true"), "ok: false", "ok: true"),
        ("s", text("todo"), text("done"), "s: todo #", "s: done #"),
        ("st", text("todo"), None, "st: todo", "st:"),
        (
            "m",
            list(&["a", "b"]),
            list(&["b", "c"]),
            "  - a # 첫째\n  - b\n",
            "  # 첫째\n  - b\n  - c\n",
        ),
        (
            "memo",
            None,
            text("첫 줄\n둘째 줄"),
            "odd: {x: 1}\n",
            "odd: {x: 1}\nmemo: \"첫 줄\\n둘째 줄\"\n",
        ),
    ] {
        assert_eq!(file.matches(before).count(), 1, "{key}");
        file = file.replace(before, after);
        let answer = change(&n, set(key, was, value.clone())).await;
        assert_eq!(answer.expect(key), updated("r1", value.clone()));
        assert_eq!(n.read("r.md"), file, "{key}");
        assert_eq!(seen(&n, "r.md", key).await, value, "{key} in the index");
    }

    // Another program's line endings and byte order mark stay.
    let crlf = |text: &str| format!("\u{feff}{}", text.replace('\n', "\r\n"));
    n.write("r.md", crlf(ROW));
    let answer = change(&n, set("s", text("todo"), text("done"))).await;
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(n.read("r.md"), crlf(&ROW.replace("s: todo #", "s: done #")));

    // The answer tells which filter of the shown view the row does not pass now.
    let database = shown(&n).await;
    let mut filters = Vec::new();
    for (view, was, value) in [
        ("doing", "done", "doing"),
        ("doing", "doing", "todo"),
        ("gone", "todo", "done"),
    ] {
        let mut p = request(
            &database,
            "r.md",
            Some("r1"),
            set("s", text(was), text(value)),
        );
        p.view = Some(view.into());
        filters.push(send(&n, p).await.expect("moved").left);
    }
    let left = Filter {
        key: "s".into(),
        op: Op::Is,
        value: text("doing"),
    };
    assert_eq!(filters, [None, Some(left), None]);
    Ok(())
}

#[tokio::test]
async fn a_value_that_does_not_fit_is_not_written() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW)]).await;
    let option = |value: &str| ValueProblem::Option {
        value: value.into(),
    };
    for (key, value, problem) in [
        ("num", text("1e3"), ValueProblem::Number),
        ("due", text("2026-02-30"), ValueProblem::Date),
        ("ok", text("yes"), ValueProblem::Checkbox),
        ("s", text("완료"), option("완료")),
        ("m", list(&["a", "x"]), option("x")),
        ("t", text(&"가".repeat(1001)), ValueProblem::Long),
        ("t", list(&["a"]), ValueProblem::Shape),
    ] {
        // Before what was shown is compared: the old value does not matter.
        let refused = change(&n, set(key, None, value)).await;
        assert_eq!(domain(refused), NotesError::InvalidValue { problem });
    }
    for key in ["gone", "title", "odd"] {
        let refused = change(&n, set(key, None, text("a"))).await;
        assert_eq!(domain(refused), NotesError::InvalidInput, "{key}");
    }
    assert_eq!(n.read("r.md"), ROW);
    Ok(())
}

pub(crate) async fn saved(n: &Nx, open: &Claimed, seq: u64, base: &Claimed, text: &str) -> Claimed {
    let save = SaveDocument {
        lease_id: open.lease_id.clone().expect("lease"),
        seq,
        base_rev: base.rev.clone(),
        expect: Expect::Present,
        text: text.into(),
    };
    let rev = n.docs.save(save).await.expect("saved").rev;
    Claimed {
        rev: Some(rev),
        ..base.clone()
    }
}

#[tokio::test]
async fn an_autosave_of_the_same_note_does_not_block_a_card() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW)]).await;
    let database = shown(&n).await;
    let was = seen(&n, "r.md", "s").await;
    let move_to = |value| {
        request(
            &database,
            "r.md",
            Some("r1"),
            set("s", was.clone(), text(value)),
        )
    };
    let open = n.open_note("r.md", "w1", None).await;
    let mut now = open.clone();
    let mut body = ROW.to_owned();
    for seq in 1..=3 {
        body += &format!("\n{seq}번째 줄");
        now = saved(&n, &open, seq, &now, &body).await;
    }
    let answer = send(&n, move_to("doing")).await;
    assert_eq!(answer.expect("moved"), updated("r1", text("doing")));
    let body = body.replace("s: todo #", "s: doing #");
    assert_eq!(n.read("r.md"), body);

    // A save between the read and the write: the change is made in the new text.
    let (path, count) = (n.vault().join("r.md"), Arc::new(AtomicUsize::new(0)));
    let (later, times) = (format!("{body}\n끼어든 줄"), count.clone());
    let write = later.clone();
    after_read(&n, move || {
        if times.fetch_add(1, Ordering::SeqCst) == 0 {
            std::fs::write(&path, &write).expect("a save");
        }
    });
    let answer = change(&n, set("s", text("doing"), text("done"))).await;
    assert_eq!(answer.expect("moved"), updated("r1", text("done")));
    assert_eq!(n.read("r.md"), later.replace("s: doing #", "s: done #"));
    assert_eq!(count.load(Ordering::SeqCst), 2);

    // The same with another value of this property: it is not written over.
    let (path, times) = (n.vault().join("r.md"), AtomicUsize::new(0));
    let other = n.read("r.md").replace("s: done #", "s: todo #");
    let write = other.clone();
    after_read(&n, move || {
        if times.fetch_add(1, Ordering::SeqCst) == 0 {
            std::fs::write(&path, &write).expect("a save");
        }
    });
    let refused = change(&n, set("s", text("done"), text("doing"))).await;
    assert_eq!(domain(refused), changed(ChangedPart::Value, text("todo")));
    assert_eq!(n.read("r.md"), other);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_second_of_two_moves_is_refused_with_the_current_value() -> T {
    let n = fixture(&[("db.md", &ops()), ("r.md", ROW)]).await;
    let database = shown(&n).await;
    let move_to = |was: &str, value: &str| {
        request(
            &database,
            "r.md",
            Some("r1"),
            set("s", text(was), text(value)),
        )
    };
    // The hook holds its lock while it runs: the second request reads the old value too
    // and waits there, so that both go on to write over it. Under load it may come later
    // and find the new value; the answers are the same.
    let last_read = Arc::new(Mutex::new((0, 0)));
    let together = || {
        let (reads, last, note) = (
            AtomicUsize::new(0),
            last_read.clone(),
            n.vault().join("r.md"),
        );
        after_read(&n, move || {
            *last.lock().expect("last read") = identity(&note);
            if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
        });
    };
    together();
    let (a, b) = (
        start(&n, move_to("todo", "doing")),
        start(&n, move_to("todo", "done")),
    );
    let (a, b) = (ended(a).await, ended(b).await);
    let (won, lost) = if a.is_ok() { (a, b) } else { (b, a) };
    let won = won.expect("one is written").value;
    assert_eq!(domain(lost), changed(ChangedPart::Value, won.clone()));
    let CellValue::Text(now) = won.clone().expect("a value") else {
        panic!("a select has a text");
    };
    assert_eq!(
        n.read("r.md"),
        ROW.replace("s: todo #", &format!("s: {now} #"))
    );

    // Two that want the same are both told so, and it is written once.
    n.write("r.md", ROW);
    n.svc
        .refresh(vec!["r.md".into()])
        .await
        .map_err(|e| format!("{e:?}"))?;
    together();
    let (a, b) = (
        start(&n, move_to("todo", "done")),
        start(&n, move_to("todo", "done")),
    );
    for answer in [ended(a).await, ended(b).await] {
        assert_eq!(answer.expect("both"), updated("r1", text("done")));
    }
    assert_eq!(n.read("r.md"), ROW.replace("s: todo #", "s: done #"));
    // Every write follows a read, so the request that read last has not written.
    assert_eq!(n.identity("r.md"), *last_read.lock().expect("last read"));
    Ok(())
}

#[tokio::test]
async fn what_happened_is_read_from_the_file() -> T {
    let mut n = fixture(&[("db.md", &ops()), ("r.md", ROW)]).await;
    // The file is written and the index is not: nobody can say from the answer.
    let database = shown(&n).await;
    let p = request(
        &database,
        "r.md",
        Some("r1"),
        set("s", text("todo"), text("doing")),
    );
    trouble(
        &n,
        "CREATE TRIGGER owned_row_failure BEFORE INSERT ON notes_rows
         BEGIN SELECT RAISE(ABORT, 'owned row failure'); END;",
    )
    .await?;
    let answer = send(&n, p.clone()).await;
    assert!(
        matches!(answer, Err(devbox_protocol::Fail::Internal(_))),
        "{answer:?}"
    );
    assert_eq!(asked(&n, "r.md", "s").await, text("doing"));
    trouble(&n, "DROP TRIGGER owned_row_failure").await?;
    let file = n.identity("r.md");
    let again = send(&n, p).await;
    assert_eq!(again.expect("it is there"), updated("r1", text("doing")));
    assert_eq!(n.identity("r.md"), file, "not written twice");
    assert_eq!(seen(&n, "r.md", "s").await, text("doing"));

    // After a restart, while the first scan holds the index as it was.
    n.restart();
    let p = request(
        &database,
        "r.md",
        Some("r1"),
        set("s", text("doing"), text("done")),
    );
    let scan = n.svc.clone();
    let scan = scan.s.update.lock().await;
    let task = start(&n, p.clone());
    let written = async {
        while !n.read("r.md").contains("s: done #") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(WAIT, written).await?;
    assert_eq!(asked(&n, "r.md", "s").await, text("done"));
    assert_eq!(seen(&n, "r.md", "s").await, text("doing"), "the old index");
    drop(scan);
    assert_eq!(
        ended(task).await.expect("moved"),
        updated("r1", text("done"))
    );
    assert_eq!(
        send(&n, p).await.expect("there"),
        updated("r1", text("done"))
    );
    assert_eq!(seen(&n, "r.md", "s").await, text("done"));
    Ok(())
}
