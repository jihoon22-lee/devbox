//! What the files of the folder do to a conversation: an instruction held back because they changed,
//! and the question that is then asked.

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::queue::chat_queue;
use super::queue_tests;
use super::settings_turn_tests::{QUESTION, paused, shown, step};
use super::test_fixture::Fixture;
use super::trust::hold_for_trust;
use crate::state::AgentState;
use devbox_harness::adapter::{Event, FolderSettings, Open, TurnBy};
use std::path::PathBuf;

/// A direct instruction was given to the tool, which is another one than its folder's files say.
pub(super) async fn held_back(f: &Fixture, before: Option<PauseReason>) {
    f.running("a").await;
    queue_tests::asked(f, "a", "later", SubmitHow::Queue).await;
    queue_tests::asked(f, "a", "typed", SubmitHow::Send).await;
    f.write("a", move |_, chat, _| {
        chat.record.paused = before;
        Ok(())
    })
    .await;
    assert_eq!(step(f, Vec::new()).await, "send");
    let returned = event(Event::Returned {
        instruction: "typed".into(),
    });
    let changed = Change::FolderChanged { at_ms: 7 };
    assert_eq!(step(f, vec![returned, changed]).await, "nothing");
}

#[tokio::test]
async fn an_instruction_held_back_for_the_folder_waits_first() {
    use PauseReason::{Interrupted, Returned, Trust, User};
    for (before, after) in [
        (None, Trust),
        (Some(Returned), Trust),
        (Some(User), User),
        (Some(Interrupted), Interrupted),
    ] {
        let f = Fixture::new();
        held_back(&f, before).await;
        let queue = f.write("a", |tx, chat, _| chat_queue(tx, chat)).await;
        let order: Vec<_> = queue.items.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(order, ["typed", "later"], "{before:?}");
        assert_eq!((queue.paused, queue.direct), (Some(after), None));
        // Nothing went wrong with it: the question alone is told, whatever stopped the queue.
        let (state, notice) = shown(&f).await;
        assert_eq!(notice.expect("told").1, QUESTION, "{before:?}");
        assert_eq!(state, AgentState::Idle);
    }
}

#[tokio::test]
async fn an_answer_about_new_files_has_the_tool_opened_first() {
    let f = Fixture::new();
    held_back(&f, None).await;
    let answered = async || {
        f.write("a", |_, chat, _| {
            chat.record.paused = None;
            chat.record.folder_changed = true;
            Ok(())
        })
        .await;
    };
    answered().await;
    // Not in the middle of a turn that the tool began.
    let begins = event(Event::TurnStarted {
        turn: "t2".into(),
        by: TurnBy::Tool,
        quiet: false,
    });
    assert_eq!(step(&f, vec![begins]).await, "nothing");
    assert_eq!(step(&f, vec![completed("t2")]).await, "reopen");
    // Files that came again since are asked about again.
    f.write("a", |tx, chat, task| {
        hold_for_trust(tx, chat, task, 7).expect("held");
        Ok(())
    })
    .await;
    assert_eq!(paused(&f).await, Some(PauseReason::Trust));
    assert_eq!(step(&f, Vec::new()).await, "nothing");
    assert_eq!(shown(&f).await.1.expect("told").1, QUESTION);
    answered().await;
    assert_eq!(step(&f, vec![over(true)]).await, "open");
    // The next one is opened with the files of then.
    assert!(!f.row("a").await.record.folder_changed);
}

#[test]
fn a_tool_finds_what_it_was_opened_with() {
    use FolderSettings::{NotAsked, Use, Without};
    let open = |trust, shown: &[&str]| Open {
        trust,
        shown: shown.iter().map(PathBuf::from).collect(),
        ..Default::default()
    };
    let cases = [
        ((NotAsked, &[][..]), (NotAsked, &[][..]), true),
        ((NotAsked, &[]), (Use, &["a"]), false),
        ((Use, &["a", "b"]), (Use, &["a"]), true),
        ((Use, &["a"]), (Use, &["a", "b"]), false),
        // The files are gone, or are left out now.
        ((Use, &["a"]), (NotAsked, &[]), false),
        ((Use, &["a"]), (Without, &["a"]), false),
        // What came since is left out as well, and there may be nothing left to leave out.
        ((Without, &["a"]), (Without, &["a", "b"]), true),
        ((Without, &["a"]), (NotAsked, &[]), true),
        ((Without, &["a"]), (Use, &["a"]), false),
    ];
    for ((trust, shown), (now, found), same) in cases {
        let used = UsedTrust {
            settings: now,
            shown: found.iter().map(PathBuf::from).collect(),
        };
        let opened = open(trust, shown);
        assert_eq!(used.is_of(&opened), same, "{opened:?} {used:?}");
    }
}
