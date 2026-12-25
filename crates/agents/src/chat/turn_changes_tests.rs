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
        ("c", answer("no report"), false),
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
}
