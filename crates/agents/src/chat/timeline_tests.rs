use super::model::*;
use super::store as chats;
use super::test_fixture::{Fixture, answer, item, task};
use crate::{model::AgentsError, state::AgentState, store};
use devbox_harness::model::{ChatItemBody, ChatOutput, ItemStatus};
use devbox_protocol::Fail;

fn page(before: Option<u64>, after_change: Option<u64>, limit: Option<u32>) -> GetTimeline {
    GetTimeline {
        id: "a".into(),
        before,
        after_change,
        limit,
    }
}

#[tokio::test]
async fn ten_thousand_items_are_read_without_gap_or_overlap() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        for n in 0..10_000 {
            chats::put_item(tx, chat, &format!("k{n}"), false, &answer("x"))?;
        }
        Ok(())
    })
    .await;
    let all: Vec<u64> = (1..=10_000).collect();
    let mut before = None;
    let mut back = vec![];
    loop {
        let read = f
            .svc
            .timeline(page(before, None, None))
            .await
            .expect("page");
        assert_eq!((read.items.len(), read.change), (100, 10_000));
        before = Some(read.items[0].position);
        back.splice(0..0, read.items.iter().map(|item| item.position));
        if !read.more {
            break;
        }
    }
    assert_eq!(back, all);
    let mut after = 0;
    let mut forward = vec![];
    loop {
        let read = f
            .svc
            .timeline(page(None, Some(after), Some(200)))
            .await
            .expect("page");
        forward.extend(read.items.iter().map(|item| item.position));
        after = read.change;
        if !read.more {
            break;
        }
    }
    assert_eq!(forward, all);
}

#[tokio::test]
async fn two_large_answers_are_two_pages() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let large = "x".repeat(1024 * 1024);
    f.write("a", move |tx, chat, _| {
        chats::put_item(tx, chat, "one", false, &answer(&large))?;
        chats::put_item(tx, chat, "two", false, &answer(&large))
    })
    .await;
    let last = f.svc.timeline(page(None, None, None)).await.expect("page");
    assert_eq!((last.items.len(), last.more, last.change), (1, true, 2));
    assert_eq!(last.items[0].position, 2);
    let older = f
        .svc
        .timeline(page(Some(2), None, None))
        .await
        .expect("page");
    assert_eq!((older.items.len(), older.more), (1, false));
    let first = f
        .svc
        .timeline(page(None, Some(0), None))
        .await
        .expect("page");
    assert_eq!((first.items.len(), first.more, first.change), (1, true, 1));
}

fn text_of(body: &ChatItemBody) -> &str {
    match body {
        ChatItemBody::Answer { text, .. } => text,
        ChatItemBody::Preparation { output, .. } => &output.text,
        _ => panic!("no text"),
    }
}

async fn read_joined(f: &Fixture) -> (String, u32) {
    let read = f.svc.timeline(page(None, None, None)).await.expect("page");
    (text_of(&read.items[0].body).to_owned(), read.items[0].part)
}

/// What the actor does with one save: the row holds the text up to `part`.
async fn save(f: &Fixture, text: &'static str, part: u32) {
    f.write("a", move |tx, chat, _| {
        let mut stored = answer(text);
        stored.part = part;
        chats::put_item(tx, chat, "k", true, &stored)
    })
    .await;
}

#[tokio::test]
async fn text_between_two_saves_is_joined_to_the_row() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    save(&f, "ab", 1).await;
    f.svc.live.push("a", 1, 2, "cd");
    f.svc.live.push("a", 1, 3, "ef");
    assert_eq!(read_joined(&f).await, ("abcdef".into(), 3));
}

/// A connection that replays numbers its pieces again from the stored row.
#[tokio::test]
async fn a_replay_wins_over_the_pieces_held_before_it() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    save(&f, "ab", 1).await;
    f.svc.live.push("a", 1, 2, "old");
    f.svc.live.clear("a");
    f.svc.live.push("a", 1, 2, "new");
    assert_eq!(read_joined(&f).await, ("abnew".into(), 2));
}

#[tokio::test]
async fn text_already_saved_is_not_joined_twice() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.svc.live.push("a", 1, 2, "cd");
    f.svc.live.push("a", 1, 3, "ef");
    save(&f, "abcdef", 3).await;
    assert_eq!(read_joined(&f).await, ("abcdef".into(), 3));
    f.svc.live.saved("a", 1, 3);
    f.svc.live.push("a", 1, 4, "g");
    assert_eq!(read_joined(&f).await, ("abcdefg".into(), 4));
}

#[tokio::test]
async fn text_saved_after_the_copy_is_not_lost() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    save(&f, "ab", 1).await;
    f.svc.live.push("a", 1, 2, "cd");
    let (copied, resume) = f.svc.live.pause_after_copy();
    let svc = f.svc.clone();
    let reading = tokio::spawn(async move { svc.timeline(page(None, None, None)).await });
    copied.await.expect("copied");
    // Saved and dropped from memory between the copy and the reading of the rows.
    save(&f, "abcd", 2).await;
    f.svc.live.saved("a", 1, 2);
    f.svc.live.push("a", 1, 3, "ef");
    resume.send(()).expect("reader waits");
    let read = reading.await.expect("joined").expect("page");
    // The row has what was saved; the later fragment comes with its own event.
    assert_eq!(text_of(&read.items[0].body), "abcd");
    assert_eq!(read.items[0].part, 2);
    assert_eq!(read_joined(&f).await, ("abcdef".into(), 3));
}

#[tokio::test]
async fn a_closed_row_takes_no_live_text_and_preparation_output_does() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_item(
            tx,
            chat,
            "prep",
            true,
            &item(ChatItemBody::Preparation {
                output: ChatOutput {
                    text: "one\n".into(),
                    left_out: 0,
                },
                exit_code: None,
                status: ItemStatus::Running,
            }),
        )?;
        chats::put_item(tx, chat, "done", false, &answer("done"))
    })
    .await;
    f.svc.live.push("a", 1, 1, "two\n");
    f.svc.live.push("a", 2, 1, " late");
    let read = f.svc.timeline(page(None, None, None)).await.expect("page");
    assert_eq!(text_of(&read.items[0].body), "one\ntwo\n");
    assert_eq!(read.items[0].part, 1);
    assert_eq!(text_of(&read.items[1].body), "done");
    assert_eq!(read.items[1].part, 0);
}

#[tokio::test]
async fn a_broken_body_is_a_hidden_item_between_the_others() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_item(tx, chat, "one", false, &answer("one"))?;
        chats::put_item(
            tx,
            chat,
            "two",
            true,
            &item(ChatItemBody::Command {
                command: "ls".into(),
                folder: None,
                output: ChatOutput::default(),
                exit_code: None,
                status: ItemStatus::Running,
            }),
        )?;
        chats::put_item(tx, chat, "three", false, &answer("three"))?;
        tx.execute(
            "UPDATE agents_items SET body='{\"atMs\":1}' WHERE key='two'",
            [],
        )
    })
    .await;
    let read = f.svc.timeline(page(None, None, None)).await.expect("page");
    assert_eq!(read.items.len(), 3);
    assert_eq!(read.items[0].body, answer("one").item);
    assert_eq!(
        read.items[1].body,
        ChatItemBody::Hidden {
            name: "command".into()
        }
    );
    assert_eq!((read.items[1].at_ms, read.items[1].position), (0, 2));
    assert_eq!(read.items[2].body, answer("three").item);
    let open = f
        .svc
        .db
        .read(|tx| chats::open_items(tx, "a"))
        .await
        .expect("open");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].stored.item.kind(), "hidden");
}

#[tokio::test]
async fn only_a_conversation_has_a_timeline() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.svc
        .db
        .write(|tx| store::put(tx, &task("cli", "cli", AgentState::Running)))
        .await
        .expect("command-line task");
    let of = |id: &str| GetTimeline {
        id: id.into(),
        ..page(None, None, None)
    };
    assert!(matches!(
        f.svc.timeline(of("cli")).await,
        Err(Fail::Domain(AgentsError::NotChat {}))
    ));
    assert!(matches!(
        f.svc.timeline(of("none")).await,
        Err(Fail::Domain(AgentsError::NotFound { .. }))
    ));
    for request in [
        page(Some(1), Some(1), None),
        page(None, None, Some(0)),
        page(None, None, Some(201)),
    ] {
        assert!(matches!(
            f.svc.timeline(request).await,
            Err(Fail::Domain(AgentsError::InvalidInput))
        ));
    }
    let empty = f.svc.timeline(of("a")).await.expect("empty");
    assert_eq!((empty.items.len(), empty.change, empty.more), (0, 0, false));
}

#[tokio::test]
async fn an_item_too_large_for_a_frame_is_hidden_and_the_others_stay() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_item(tx, chat, "one", false, &answer("one"))?;
        chats::put_item(
            tx,
            chat,
            "two",
            false,
            &answer(&"x".repeat(4 * 1024 * 1024)),
        )
    })
    .await;
    let read = f.svc.timeline(page(None, None, None)).await.expect("page");
    assert_eq!(read.items.len(), 2);
    assert_eq!(
        read.items[1].body,
        ChatItemBody::Hidden {
            name: "answer".into()
        }
    );
    let kept: i64 = f
        .svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT length(body) FROM agents_items WHERE key='two'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .expect("row");
    assert!(kept > 4 * 1024 * 1024, "the row itself stays");
}
