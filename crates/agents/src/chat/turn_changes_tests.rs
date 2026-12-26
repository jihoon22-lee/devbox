use super::{
    model::{OpenTurn, StoredItem},
    store::put_item,
    test_fixture::{Fixture, answer, item},
    turn_changes::{GetTurnChanges, REPORTS, TurnChanges},
};
use crate::{AgentsError, limits::PAGE_BYTES, state::AgentState};
use devbox_harness::{
    adapter::TurnBy,
    model::{ChatFile, ChatFileChange, ChatItemBody, ItemStatus},
};
use devbox_protocol::Fail;

fn files(path: &str) -> StoredItem {
    item(ChatItemBody::Files {
        status: ItemStatus::Done,
        files: vec![ChatFile {
            path: path.into(),
            diff: "+first".into(),
            ..Default::default()
        }],
        more: 0,
    })
}

fn command() -> StoredItem {
    item(ChatItemBody::Command {
        command: "test".into(),
        folder: None,
        output: Default::default(),
        exit_code: Some(0),
        status: ItemStatus::Done,
    })
}

async fn seeded(rows: Vec<(&'static str, StoredItem, bool)>) -> Fixture {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", move |tx, chat, _| {
        for (index, (turn, mut row, open)) in rows.into_iter().enumerate() {
            row.turn = (!turn.is_empty()).then(|| turn.into());
            row.at_ms = (index as i64 + 1) * 10;
            put_item(tx, chat, &index.to_string(), open, &row)?;
        }
        Ok(())
    })
    .await;
    f
}

fn get(turn: Option<&str>) -> GetTurnChanges {
    GetTurnChanges {
        id: "a".into(),
        turn: turn.map(str::to_owned),
    }
}

async fn read(f: &Fixture, turn: Option<&str>) -> TurnChanges {
    f.svc.turn_changes(get(turn)).await.expect("turn")
}

#[tokio::test]
async fn one_file_twice_is_two_steps() {
    let f = seeded(vec![
        ("t", files("x"), false),
        ("t", files("X"), false),
        ("t", files("x"), false),
    ])
    .await;
    let page = read(&f, None).await;
    assert_eq!(page.started_ms, Some(10));
    assert_eq!(
        page.files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["x", "X"]
    );
    let steps = &page.files[0].steps;
    assert_eq!(
        steps
            .iter()
            .map(|step| (step.position, step.at_ms))
            .collect::<Vec<_>>(),
        [(1, 10), (3, 30)]
    );
}

#[tokio::test]
async fn a_refused_edit_is_not_counted() {
    let mut rows = vec![
        ("", files("none"), false),
        ("t", files("open"), true),
        ("t", command(), true),
    ];
    for status in [
        ItemStatus::Refused,
        ItemStatus::Stopped,
        ItemStatus::Failed,
        ItemStatus::Running,
    ] {
        let mut row = files("bad");
        if let ChatItemBody::Files {
            status: s, more, ..
        } = &mut row.item
        {
            *s = status;
            *more = 9;
        }
        rows.push(("t", row, false));
    }
    let page = read(&seeded(rows).await, None).await;
    assert_eq!((page.files.len(), page.more, page.commands), (0, 0, 0));
}

#[tokio::test]
async fn a_moved_file_goes_on_under_its_new_name() {
    let mut moved = files("a");
    if let ChatItemBody::Files { files, .. } = &mut moved.item {
        files[0].change = ChatFileChange::Move { to: "b".into() };
    }
    let page = read(
        &seeded(vec![("t", moved, false), ("t", files("b"), false)]).await,
        None,
    )
    .await;
    assert_eq!(page.files.len(), 2);
    assert_eq!(page.files[0].path, "a");
    assert_eq!(page.files[1].path, "b");
    assert_eq!(
        page.files[0].steps[0].change,
        ChatFileChange::Move { to: "b".into() }
    );
}

#[tokio::test]
async fn a_turn_without_reports_is_not_called_unchanged() {
    let f = seeded(vec![("t", command(), false)]).await;
    let page = read(&f, None).await;
    assert_eq!((page.files.len(), page.commands), (0, 1));
    assert_eq!(page.started_ms, Some(10));
}

#[tokio::test]
async fn a_big_turn_keeps_every_path() {
    let rows = (0..300)
        .map(|n| {
            let mut row = files(&format!("f{}", n % 2 * 150 + n / 2));
            if let ChatItemBody::Files { files, more, .. } = &mut row.item {
                files[0].diff = "\"".repeat(PAGE_BYTES * 3 / 300);
                files[0].left_out = n;
                *more = 1;
            }
            ("t", row, false)
        })
        .collect();
    let page = read(&seeded(rows).await, None).await;
    assert_eq!(page.files.len(), 300);
    assert_eq!(page.more, 300);
    assert!(page.cut);
    assert!(serde_json::to_vec(&page).expect("json").len() <= PAGE_BYTES);
    assert!(!page.files[0].steps[0].diff.is_empty());
    let mut cut = false;
    for (n, file) in page.files.iter().enumerate() {
        assert_eq!(file.path, format!("f{}", n % 2 * 150 + n / 2));
        assert_eq!(file.steps[0].left_out, n as u64);
        if cut {
            assert!(file.steps[0].diff.is_empty());
        }
        cut |= file.steps[0].diff.is_empty();
    }
    assert!(cut);
}

#[tokio::test]
async fn turns_are_walked_in_order() {
    let user = item(ChatItemBody::User {
        text: "start".into(),
        instruction: None,
        images: vec![],
    });
    let f = seeded(vec![
        ("z", files("a"), false),
        ("b", user.clone(), false),
        ("b", user, false),
        ("b", command(), false),
        ("z", files("late"), false),
        ("c", answer("no report"), false),
        ("b", command(), false),
        ("d", files("d"), false),
        ("a", command(), false),
    ])
    .await;
    let second = read(&f, Some("b")).await;
    assert_eq!(second.started_ms, Some(20));
    assert_eq!(second.previous.as_deref(), Some("z"));
    assert_eq!(second.next.as_deref(), Some("d"));
    let third = read(&f, Some("c")).await;
    assert_eq!(third.started_ms, None);
    assert_eq!(third.previous.as_deref(), Some("b"));
    assert_eq!(third.next.as_deref(), Some("d"));
    assert_eq!(read(&f, None).await.turn.as_deref(), Some("a"));
    assert!(matches!(
        f.svc.turn_changes(get(Some("other"))).await,
        Err(Fail::Domain(AgentsError::InvalidInput))
    ));
}

#[tokio::test]
async fn the_last_turn_can_be_only_words() {
    let f = seeded(vec![("", files("none"), false)]).await;
    assert_eq!(read(&f, None).await.turn, None);
    f.write("a", |tx, chat, _| {
        chat.record.turn = Some(OpenTurn {
            id: "now".into(),
            by: TurnBy::User,
            quiet: false,
            started_ms: 1,
        });
        let mut earlier = files("old");
        earlier.turn = Some("before".into());
        put_item(tx, chat, "earlier", false, &earlier)?;
        for n in 0..5000 {
            let mut row = answer("words");
            row.turn = Some("before".into());
            put_item(tx, chat, &n.to_string(), false, &row)?;
        }
        let mut last = answer("only words");
        last.turn = Some("now".into());
        put_item(tx, chat, "last", true, &last)?;
        let mut explain = tx.prepare(&format!("EXPLAIN QUERY PLAN {REPORTS}"))?;
        let plan = explain
            .query_map(["a", "now"], |row| row.get::<_, String>(3))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        println!("{plan:?}");
        assert!(plan.iter().any(|line| line.contains("agents_items_turn")));
        Ok(())
    })
    .await;
    let page = read(&f, None).await;
    assert!(page.running);
    assert_eq!(page.turn.as_deref(), Some("now"));
    assert_eq!(page.started_ms, None);
    assert_eq!(page.previous.as_deref(), Some("before"));
    assert!(page.files.is_empty());
    assert!(read(&f, Some("now")).await.running);
    assert!(!read(&f, Some("before")).await.running);
    f.write("a", |tx, chat, _| {
        chat.record.turn = None;
        super::store::close_item(tx, chat, "last")?;
        Ok(())
    })
    .await;
    let closed = read(&f, None).await;
    assert!(!closed.running);
    assert_eq!(closed.turn.as_deref(), Some("now"));
}

#[tokio::test]
async fn unrelated_turns_do_not_add_query_work() {
    let f = seeded(vec![]).await;
    f.write("a", |tx, _, _| {
        let measure = |n: i32| -> rusqlite::Result<Vec<i32>> {
            tx.execute("DELETE FROM agents_items", [])?;
            tx.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1)
                INSERT INTO agents_items(chat,position,key,change,kind,open,body)
                SELECT 'a',i,i,i,'command',0,json_object('turn','old'||i,'atMs',i,'item',
                json_object('kind','command','status','done')) FROM n", [n])?;
            let selected = [
                ("chosen", "user"),
                ("chosen", "files"),
                ("bare", "command"),
                ("words", "answer"),
                ("last", "files"),
            ];
            for (i, (turn, kind)) in selected.into_iter().enumerate() {
                tx.execute("INSERT INTO agents_items(chat,position,key,change,kind,open,body)
                    VALUES('a',?1,?1,?1,?2,0,json_object('turn',?3,'atMs',?1,'item',json_object('kind',?2,'status','done')))",
                    rusqlite::params![n + i as i32 + 1, kind, turn])?;
            }
            // Even the newest non-null turn can be far from the end.
            tx.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1)
                INSERT INTO agents_items(chat,position,key,change,kind,open,body)
                SELECT 'a',?1+5+i,?1+5+i,?1+5+i,'answer',0,'{}' FROM n", [n])?;
            let mut counts = Vec::new();
            for turn in [Some("chosen"), Some("bare"), Some("words"), None, Some("missing")] {
                let result = super::turn_changes::read(tx, get(turn))?;
                assert_eq!(result.is_err(), turn == Some("missing"));
                let count = super::turn_changes::steps(tx)?;
                assert!(count > 0);
                counts.push(count);
            }
            Ok(counts)
        };
        let before = measure(500)?;
        let after = measure(5000)?;
        println!("VM steps (chosen, bare, words, latest, missing): {before:?} -> {after:?}");
        for (a, b) in before.into_iter().zip(after) {
            assert!(b <= a + 10, "{a} -> {b}");
        }
        Ok(())
    }).await;
}

#[tokio::test]
async fn command_output_and_cut_differences_need_no_decoding() {
    let mut large = files("first");
    if let ChatItemBody::Files { files, .. } = &mut large.item {
        files[0].diff = "a".repeat(PAGE_BYTES);
    }
    let f = seeded(vec![
        ("t", command(), false),
        ("t", large, false),
        ("t", files("last"), false),
    ])
    .await;
    f.write("a", |tx, _, _| {
        // The shape of payloads that are never shown must not matter to this reader.
        tx.execute("UPDATE agents_items SET body=json_set(body,'$.item.output',42) WHERE position=1", [])?;
        tx.execute("UPDATE agents_items SET body=json_set(body,'$.item.files[0].diff',42) WHERE position=3", [])?;
        Ok(())
    }).await;
    let page = read(&f, None).await;
    assert_eq!(page.commands, 1);
    assert!(page.cut);
    assert_eq!(page.files[1].path, "last");
    assert!(page.files[1].steps[0].diff.is_empty());
}

#[tokio::test]
async fn turn_metadata_alone_cannot_exceed_the_page() {
    let rows = (0..600)
        .map(|i| ("t", files(&format!("{i}{}", "x".repeat(4000))), false))
        .collect();
    let page = read(&seeded(rows).await, None).await;
    assert!(page.cut);
    assert_eq!(page.files.len() + page.more as usize, 600);
    assert!(serde_json::to_vec(&page).expect("page").len() <= PAGE_BYTES);
}
