use super::model::*;
use super::store as chats;
use super::test_fixture::{Fixture, answer, item, task};
use crate::{model::AgentsError, state::AgentState, store};
use devbox_harness::model::{ChatItemBody, ChatOutput, ItemStatus};
use devbox_protocol::Fail;

fn page(before: Option<u64>, after_change: Option<u64>, limit: Option<u32>) -> GetTimeline {
    GetTimeline {
        resume: vec![],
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

#[test]
fn only_utf8_text_counts_toward_the_page_even_when_json_is_broken() {
    let db = rusqlite::Connection::open_in_memory().expect("database");
    let item = answer("한글\n\"🧩\"");
    let body = serde_json::to_string(&item).expect("body");
    let mut query = db
        .prepare(
            "SELECT 1, 'k', 2, 'answer', 1, ?1
             UNION ALL SELECT 2, 'k', 3, 'answer', 1, CAST(?1 AS BLOB)
             UNION ALL SELECT 3, 'k', 4, 'answer', 1, CAST(x'FF' AS TEXT)
             UNION ALL SELECT 4, 'k', 5, 'answer', 1, '손상' ORDER BY 1",
        )
        .expect("query");
    let mut rows = query.query_map([&body], chats::item_row).expect("rows");
    let (row, _, size) = rows.next().expect("text").expect("row");
    assert_eq!(row.stored, item);
    assert_eq!(size, body.len());
    for expected in [0, 0, "손상".len()] {
        let (row, _, size) = rows.next().expect("broken body").expect("row");
        assert_eq!(row.stored.item.kind(), "hidden");
        assert_eq!(size, expected);
    }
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

fn returning(page: &ChatTimeline) -> GetTimeline {
    let item = &page.items[0];
    returning_with_bytes(page, text_of(&item.body).len())
}

fn returning_with_bytes(page: &ChatTimeline, bytes: usize) -> GetTimeline {
    let item = &page.items[0];
    GetTimeline {
        resume: vec![ResumeText {
            position: item.position,
            part: item.part,
            bytes: bytes as u32,
            continuation: item.continuation.clone().expect("open text"),
        }],
        ..self::page(None, Some(page.change), None)
    }
}

#[tokio::test]
async fn wrong_saved_boundary_on_a_valid_codepoint_returns_the_entire_answer() {
    use super::apply_fixture::{said, text};
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![said("k", "turn", true, "abc")]).await;
    let first = f
        .svc
        .timeline(page(None, None, None))
        .await
        .expect("before");
    f.apply("a", vec![text("k", 1, "def")]).await;
    f.write("a", |tx, _, _| {
        tx.execute(
            "UPDATE agents_items SET body=json_set(body,'$.tail.sizes[0]',2) WHERE chat='a'",
            [],
        )
    })
    .await;
    let full = f.svc.timeline(returning(&first)).await.expect("full");
    assert_eq!(full.items[0].after_part, None);
    assert_eq!(text_of(&full.items[0].body), "abcdef");
}

#[tokio::test]
async fn resume_text_never_joins_pieces_taken_before_a_concurrent_replay() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    save(&f, "base", 1).await;
    let first = f.svc.timeline(page(None, None, None)).await.expect("start");
    f.svc.live.push("a", 1, 2, "old");
    let (copied, resume) = f.svc.live.pause_after_copy();
    let svc = f.svc.clone();
    let read = tokio::spawn(async move { svc.timeline(returning(&first)).await });
    copied.await.expect("copy");
    f.svc.live.clear("a");
    f.svc.live.push("a", 1, 2, "new");
    resume.send(()).expect("resume");
    let row = read
        .await
        .expect("reading")
        .expect("result")
        .items
        .remove(0);
    assert_eq!(text_of(&row.body), "basenew");
    assert_eq!(row.after_part, None);
}

#[tokio::test]
async fn resume_text_returns_whole_row_when_the_boundary_has_expired() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    save(&f, "start", 0).await;
    let first = f.svc.timeline(page(None, None, None)).await.expect("start");
    for part in 1..=64 {
        f.svc.live.push("a", 1, part, "가");
    }
    let covered = f.svc.timeline(returning(&first)).await.expect("covered");
    assert_eq!(covered.items[0].after_part, Some(0));
    assert_eq!(text_of(&covered.items[0].body), "가".repeat(64));
    f.svc.live.push("a", 1, 65, "끝");
    let expired = f.svc.timeline(returning(&first)).await.expect("expired");
    assert_eq!(expired.items[0].after_part, None);
    assert_eq!(
        text_of(&expired.items[0].body),
        format!("start{}끝", "가".repeat(64))
    );
}

#[tokio::test]
async fn resume_text_is_scoped_to_one_chat_and_optional_metadata_can_be_lost() {
    use super::apply_fixture::{said, text};
    let f = Fixture::new();
    for id in ["a", "b"] {
        f.running(id).await;
        f.apply(id, vec![said("k", "t", true, id), text("k", 1, "!")])
            .await;
    }
    let first = f.svc.timeline(page(None, None, None)).await.expect("a");
    let mut req = returning(&first);
    req.id = "b".into();
    let other = f.svc.timeline(req).await.expect("b");
    assert_eq!(other.items[0].after_part, None);
    assert_eq!(text_of(&other.items[0].body), "b!");
    f.write("a", |tx, _, _| {
        tx.execute(
            "UPDATE agents_items SET body=json_set(body,'$.tail','unavailable') WHERE chat='a'",
            [],
        )
    })
    .await;
    let row = f.svc.timeline(returning(&first)).await.expect("body");
    assert_eq!(row.items[0].after_part, None);
    assert_eq!(text_of(&row.items[0].body), "a!");
}

#[tokio::test]
async fn resume_text_joins_saved_and_live_suffixes_once_with_a_small_reply() {
    use super::apply_fixture::{said, text};
    let f = Fixture::new();
    f.running("a").await;
    let prefix = "가".repeat(349_520);
    f.apply("a", vec![said("k", "turn", true, &prefix)]).await;
    let before = f
        .svc
        .timeline(page(None, None, None))
        .await
        .expect("snapshot");
    assert_eq!(before.items.len(), 1);
    f.svc.live.push("a", 1, 1, "abc");
    let live = f.svc.timeline(returning(&before)).await.expect("live");
    assert_eq!(live.items[0].after_part, Some(0));
    assert_eq!(text_of(&live.items[0].body), "abc");
    assert_eq!(live.change, before.change);
    f.apply("a", vec![text("k", 1, "abc"), text("k", 2, "한글")])
        .await;
    f.svc.live.saved("a", 1, 2);
    f.svc.live.push("a", 1, 3, "🧩");
    let update = f
        .svc
        .timeline(returning_with_bytes(&live, prefix.len() + 3))
        .await
        .expect("resume");
    assert!(serde_json::to_vec(&update).expect("json").len() < 4096);
    assert_eq!(update.items[0].after_part, Some(1));
    assert_eq!(update.items[0].part, 3);
    assert_eq!(text_of(&update.items[0].body), "한글🧩");
    let bytes = prefix.len() + "abc한글🧩".len();
    let same = f
        .svc
        .timeline(returning_with_bytes(&update, bytes))
        .await
        .expect("same");
    assert_eq!(same.items[0].after_part, Some(3));
    assert_eq!(text_of(&same.items[0].body), "");
    assert_eq!(read_joined(&f).await, (format!("{prefix}abc한글🧩"), 3));
    // A bounded answer loses text in its middle. It cannot be an append.
    f.svc.live.push("a", 1, 4, "more text");
    let trimmed = f
        .svc
        .timeline(returning_with_bytes(&update, bytes))
        .await
        .expect("limit");
    assert!(trimmed.items[0].after_part.is_none());
    assert!(text_of(&trimmed.items[0].body).len() <= 1024 * 1024);
    // Until the next commit the actor still emits the original series.
    // Accept its next numbered notice without fetching the whole row for
    // every piece, but never accept a suffix across the changed prefix.
    assert_eq!(trimmed.items[0].continuation, before.items[0].continuation);
    f.svc.live.push("a", 1, 5, "end");
    let next = f
        .svc
        .timeline(returning(&trimmed))
        .await
        .expect("limit again");
    assert_eq!(next.items[0].continuation, before.items[0].continuation);
    assert!(next.items[0].after_part.is_none());
    assert!(text_of(&next.items[0].body).ends_with("more textend"));
    f.apply(
        "a",
        vec![
            text("k", 3, "🧩"),
            text("k", 4, "more text"),
            text("k", 5, "end"),
        ],
    )
    .await;
    f.svc.live.saved("a", 1, 5);
    let committed = f.svc.timeline(returning(&trimmed)).await.expect("saved");
    assert_ne!(
        committed.items[0].continuation,
        before.items[0].continuation
    );
    assert!(committed.items[0].after_part.is_none());
}

#[tokio::test]
async fn resume_text_falls_back_after_replacement_gap_replay_or_restart() {
    use super::apply_fixture::{said, text};
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![said("k", "turn", true, "first")]).await;
    let start = f.svc.timeline(page(None, None, None)).await.expect("start");
    f.apply(
        "a",
        vec![said("k", "turn", true, "other"), text("k", 1, "!")],
    )
    .await;
    let replaced = f.svc.timeline(returning(&start)).await.expect("replace");
    assert_eq!(text_of(&replaced.items[0].body), "other!");
    assert_eq!(replaced.items[0].after_part, None);
    f.apply("a", vec![text("k", 3, "?")]).await;
    let gap = f.svc.timeline(returning(&replaced)).await.expect("gap");
    assert_eq!(gap.items[0].after_part, None);
    assert_eq!(text_of(&gap.items[0].body), "other!?");
    f.svc.live.push("a", 1, 4, "late");
    let last = f.svc.timeline(returning(&gap)).await.expect("next");
    assert_eq!(last.items[0].after_part, Some(3));
    f.svc.live.clear("a");
    f.svc.live.push("a", 1, 4, "new");
    let replay = f
        .svc
        .timeline(returning_with_bytes(&last, "other!?late".len()))
        .await
        .expect("replay");
    assert_eq!(replay.items[0].after_part, None);
    assert_eq!(text_of(&replay.items[0].body), "other!?new");
    let fresh = f
        .again()
        .timeline(returning(&replay))
        .await
        .expect("restart");
    assert_eq!(fresh.items[0].after_part, None);
    assert_eq!(text_of(&fresh.items[0].body), "other!?");
    f.write("a", |_, chat, _| {
        chat.generation += 1;
        Ok(())
    })
    .await;
    let changed = f
        .svc
        .timeline(returning(&replay))
        .await
        .expect("new generation");
    assert_eq!(changed.items[0].after_part, None);
}
