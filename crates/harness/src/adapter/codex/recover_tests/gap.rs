//! After lines are missing: one recovery at a time, and nothing is guessed.

use super::lost::{ITEMS, READ, TURNS, answer_item, answered, last, page, said, status};
use super::*;

fn too_long(drive: &mut Drive) -> Step {
    drive.input(Input::TooLong {
        stream: Stream::Out,
    })
}

fn count(drive: &Drive, method: &str) -> usize {
    let found = drive.sent.iter().filter(|line| line["method"] == method);
    found.count()
}

/// A conversation that was reopened, with `unsettled` still to be found.
fn reopened(unsettled: &[&str]) -> Drive {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-1".into(),
        used: true,
    });
    open.unsettled = unsettled.iter().map(|id| (*id).to_owned()).collect();
    Drive::opened(open)
}

fn turn_started(turn: &str, by: TurnBy) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by,
        quiet: false,
    }
}

fn has_start(events: &[Event]) -> bool {
    let mut events = events.iter();
    events.any(|event| matches!(event, Event::TurnStarted { .. }))
}

fn accepted(instruction: &str) -> Event {
    Event::Accepted {
        instruction: instruction.into(),
    }
}

#[test]
fn a_page_that_does_not_fit_is_tried_small_once_and_then_given_up() {
    let mut drive = running();
    too_long(&mut drive);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    let step = too_long(&mut drive);
    assert!(step.events.is_empty(), "{step:?}");
    assert_eq!(
        drive.asked(ITEMS)["params"],
        json!({"threadId": "t-1", "turnId": "u-1", "limit": 10, "deferImages": true})
    );
    let before = drive.sent.len();
    let step = too_long(&mut drive);
    assert_eq!(step.events, [ended("u-1", TurnEnd::Completed)]);
    assert_eq!(drive.sent.len(), before);
    assert_eq!(count(&drive, READ), 1);
}

#[test]
fn a_history_page_that_does_not_fit_is_tried_small_once() {
    let mut drive = reopened(&["i-9"]);
    let before = drive.sent.len();
    too_long(&mut drive);
    assert_eq!(drive.sent.len(), before + 1);
    assert_eq!(
        drive.asked(ITEMS)["params"],
        json!({"threadId": "t-1", "limit": 10, "sortDirection": "desc", "deferImages": true})
    );
    too_long(&mut drive);
    assert_eq!(drive.sent.len(), before + 1);
}

#[test]
fn lines_lost_during_a_recovery_start_it_over_once() {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    let stale = drive.asked(ITEMS)["id"].clone();
    let before = drive.sent.len();
    drive.input(Input::Lost);
    let methods: Vec<_> = drive.sent[before..]
        .iter()
        .map(|line| line["method"].clone())
        .collect();
    assert_eq!(methods, [json!(READ), json!(TURNS)]);
    // The page of the run that was given up says nothing.
    let late = json!({"id": stale, "result": page(&[("u-1", answer_item("old"))])});
    assert!(drive.line(&late).events.is_empty());
    drive.reply(TURNS, last("u-1", "completed"));
    let step = drive.reply(ITEMS, page(&[]));
    assert_eq!(step.events, [ended("u-1", TurnEnd::Completed)]);
}

fn file_item() -> Value {
    item(
        "item/started",
        "u-1",
        json!({"type": "fileChange", "id": "f", "status": "inProgress",
            "changes": [{"path": "/w/a", "kind": {"type": "add"}, "diff": "x\n"}]}),
    )
}

fn card(events: &[Event], key: &str) -> Option<ChatRequest> {
    events.iter().rev().find_map(|event| match event {
        Event::Item(update) if update.key == key => match &update.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn no_change_is_allowed_after_lines_are_missing() {
    let mut drive = running();
    drive.line(&file_item());
    let step = drive.line(
        &json!({"id": 7, "method": "item/fileChange/requestApproval",
        "params": {"threadId": "t-1", "turnId": "u-1", "itemId": "f"}}),
    );
    assert!(card(&step.events, "g1-7").is_some_and(|card| card.complete));
    let step = drive.input(Input::Lost);
    let shown = card(&step.events, "g1-7").expect("told again");
    assert!(!shown.complete);
    assert_eq!(
        shown.answers,
        [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
    );
    let step = drive.command(Command::Answer {
        request: "g1-7".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        },
    });
    assert_eq!(
        step.events,
        [Event::AnswerFailed {
            request: "g1-7".into()
        }]
    );
    // The changes as Codex says them again are whole.
    let step = drive.line(&file_item());
    assert!(card(&step.events, "g1-7").is_some_and(|card| card.complete));
}

fn old_turn_is_left_alone(drive: &mut Drive) {
    drive.reply(READ, status(&[]));
    let before = drive.sent.len();
    let step = drive.reply(TURNS, last("u-old", "completed"));
    assert!(step.events.is_empty(), "{step:?}");
    assert_eq!(drive.sent.len(), before);
}

#[test]
fn a_reopened_thread_knows_its_last_turn() {
    let mut drive = reopened(&[]);
    assert_eq!(
        drive.asked(TURNS)["params"],
        json!({"threadId": "t-1", "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded"})
    );
    drive.reply(TURNS, last("u-old", "completed"));
    drive.input(Input::Lost);
    old_turn_is_left_alone(&mut drive);
}

#[test]
fn a_gap_before_the_last_turn_is_known_replays_nothing_old() {
    let mut drive = reopened(&[]);
    drive.input(Input::Lost);
    old_turn_is_left_alone(&mut drive);
    // And it stays old.
    drive.input(Input::Lost);
    old_turn_is_left_alone(&mut drive);
}

/// An instruction is out, and lines are missing before anything of its turn was seen.
fn gap_before_a_turn() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    instruct(&mut drive, "i-1");
    drive.input(Input::Lost);
    drive
}

#[test]
fn a_live_line_of_an_unknown_turn_starts_it() {
    let mut drive = gap_before_a_turn();
    let step = drive.line(&item("item/started", "u-9", answer_item("")));
    assert_eq!(
        step.events.first(),
        Some(&turn_started("u-9", TurnBy::User))
    );
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-9", "completed"));
    // It is still read back.
    let step = drive.reply(
        ITEMS,
        page(&[("u-9", said("i-1")), ("u-9", answer_item("done"))]),
    );
    assert_eq!(step.events.first(), Some(&accepted("i-1")));
    assert_eq!(answered(&step.events, "done"), 1);
    assert_eq!(step.events.last(), Some(&ended("u-9", TurnEnd::Completed)));
}

#[test]
fn a_wrong_guess_leaves_the_answers_own_turn_to_the_user() {
    let mut drive = gap_before_a_turn();
    drive.line(&item("item/started", "u-8", answer_item("late")));
    drive.line(&completed("u-8", "completed"));
    let step = drive.line(&started("u-9"));
    assert_eq!(step.events, [turn_started("u-9", TurnBy::User)]);
    // Only once: what follows it is the tool's.
    drive.line(&completed("u-9", "completed"));
    let step = drive.line(&started("u-10"));
    assert_eq!(step.events, [turn_started("u-10", TurnBy::Tool)]);
}

#[test]
fn a_request_of_an_unknown_turn_starts_it() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.input(Input::Lost);
    let step = drive.line(&json!({"id": 7, "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "t-1", "turnId": "u-9", "itemId": "c", "command": "ls", "cwd": "/w"}}));
    assert_eq!(
        step.events.first(),
        Some(&turn_started("u-9", TurnBy::Tool))
    );
}

#[test]
fn what_is_known_and_the_end_of_a_command_start_no_turn() {
    let ran =
        json!({"type": "commandExecution", "id": "c", "command": "ls", "status": "completed"});
    let output = notice(
        "item/commandExecution/outputDelta",
        json!({"turnId": "u-7", "itemId": "c", "delta": "x"}),
    );
    let mut drive = running();
    drive.line(&command_item("u-1", "c", "p1"));
    drive.line(&completed("u-1", "completed"));
    drive.line(&started("u-2"));
    drive.line(&completed("u-2", "completed"));
    drive.input(Input::Lost);
    for line in [
        // Of a command that runs on, and of the turn that ended last.
        item("item/started", "u-1", answer_item("late")),
        item("item/started", "u-2", answer_item("late")),
        // The end and the output of a command come at any time.
        item("item/completed", "u-7", ran),
        output,
    ] {
        let step = drive.line(&line);
        assert!(!has_start(&step.events), "{line}");
    }
    // Once the list of turns is here, an unknown turn waits for its `turn/started`.
    drive.reply(TURNS, last("u-2", "completed"));
    let step = drive.line(&item("item/started", "u-8", answer_item("late")));
    assert!(!has_start(&step.events));
}

#[test]
fn a_list_of_work_that_may_be_lost_is_asked_again() {
    const LIST: &str = "thread/backgroundTerminals/list";
    let mut drive = running();
    drive.line(&command_item("u-1", "c", "p1"));
    drive.command(Command::Interrupt { turn: "u-1".into() });
    drive.line(&completed("u-1", "interrupted"));
    let lists = count(&drive, LIST);
    drive.input(Input::Lost);
    assert_eq!(count(&drive, LIST), lists + 1);
    // Still the list after the user's interrupt, which ends its command.
    drive.reply(LIST, listed(&[("c", "p1", "sleep")]));
    let terminate = drive.asked("thread/backgroundTerminals/terminate");
    assert_eq!(terminate["params"]["processId"], "p1");
}

#[test]
fn a_compaction_that_may_be_over_does_not_mark_the_next_turn() {
    for (turn_status, dropped) in [("completed", true), ("inProgress", false)] {
        let mut drive = running();
        drive.line(&completed("u-1", "completed"));
        drive.command(Command::Compact);
        drive.input(Input::Lost);
        drive.reply(READ, status(&[]));
        let step = drive.reply(TURNS, last("u-1", turn_status));
        let failed = step
            .events
            .iter()
            .any(|event| matches!(event, Event::CompactFailed { .. }));
        assert_eq!(failed, dropped, "{turn_status}");
        let step = drive.line(&started("u-2"));
        assert_eq!(
            step.events.last(),
            Some(&Event::TurnStarted {
                turn: "u-2".into(),
                by: if dropped { TurnBy::Tool } else { TurnBy::User },
                quiet: !dropped,
            }),
        );
    }
}

/// A turn running and the page of its items out, with rights that Codex has taken since.
fn items_out() -> Drive {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "inProgress"));
    instruct(&mut drive, "i-2");
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    drive
}

/// A reopened thread whose history is being searched, with a turn running.
fn history_out() -> Drive {
    let mut drive = reopened(&["i-9"]);
    instruct(&mut drive, "i-1");
    drive.line(&started("u-1"));
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    drive
}

/// The page that is out takes the blame, but the line may as well have been another one.
#[test]
fn a_dropped_line_is_a_gap_whatever_page_is_out() {
    for mut drive in [items_out(), history_out()] {
        drive.line(&file_item());
        let step = drive.line(
            &json!({"id": 7, "method": "item/fileChange/requestApproval",
            "params": {"threadId": "t-1", "turnId": "u-1", "itemId": "f"}}),
        );
        assert!(card(&step.events, "g1-7").is_some_and(|card| card.complete));
        // Its standard error says nothing of what Codex did.
        let step = drive.input(Input::TooLong {
            stream: Stream::Err,
        });
        assert_eq!(step, Step::default());

        let pages = count(&drive, ITEMS);
        let step = too_long(&mut drive);
        let shown = card(&step.events, "g1-7").expect("told again");
        assert!(!shown.complete);
        assert_eq!(
            shown.answers,
            [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
        );
        assert_eq!(count(&drive, ITEMS), pages + 1);
        instruct(&mut drive, "i-3");
        let params = &drive.asked("turn/start")["params"];
        for key in ["model", "effort", "approvalPolicy", "sandboxPolicy"] {
            assert!(params.get(key).is_some(), "{key} in {params}");
        }
    }
}

#[test]
fn the_page_that_did_not_fit_is_the_one_tried_again() {
    let mut first = page(&[("u-1", answer_item("first"))]);
    first["nextCursor"] = json!("c-2");

    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    drive.reply(ITEMS, first.clone());
    too_long(&mut drive);
    assert_eq!(
        drive.asked(ITEMS)["params"],
        json!({"threadId": "t-1", "turnId": "u-1", "limit": 10, "deferImages": true,
            "cursor": "c-2"})
    );

    let mut drive = reopened(&["i-9"]);
    drive.reply(ITEMS, first);
    too_long(&mut drive);
    assert_eq!(drive.asked(ITEMS)["params"]["cursor"], "c-2");
    assert_eq!(drive.asked(ITEMS)["params"]["limit"], 10);
}

#[test]
fn a_list_that_already_names_the_new_turn_does_not_make_it_old() {
    let mut drive = reopened(&[]);
    instruct(&mut drive, "i-1");
    drive.reply(TURNS, last("u-new", "inProgress"));
    let step = drive.line(&started("u-new"));
    assert_eq!(step.events, [turn_started("u-new", TurnBy::User)]);
    // What was not learned stays unknown: a later gap takes nothing that is over as new.
    let mut drive = reopened(&[]);
    instruct(&mut drive, "i-1");
    drive.reply(TURNS, last("u-old", "completed"));
    drive.input(Input::Lost);
    old_turn_is_left_alone(&mut drive);
}

#[test]
fn a_second_gap_keeps_what_the_first_one_knew() {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.line(&completed("u-1", "completed"));
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    assert_eq!(drive.asked(ITEMS)["params"]["turnId"], "u-1");
    drive.reply(ITEMS, page(&[]));
    // That run finished, so the next gap starts from what holds then.
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    let before = drive.sent.len();
    drive.reply(TURNS, last("u-1", "completed"));
    assert_eq!(drive.sent.len(), before);
}

#[test]
fn a_page_that_comes_after_all_means_another_line_was_lost() {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "inProgress"));
    let blamed = drive.asked(ITEMS)["id"].clone();
    too_long(&mut drive);
    let late = json!({"id": blamed, "result": page(&[])});
    drive.line(&late);
    assert_eq!(count(&drive, READ), 2);
    drive.line(&late);
    assert_eq!(count(&drive, READ), 2);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    let step = drive.reply(ITEMS, page(&[]));
    assert_eq!(step.events, [ended("u-1", TurnEnd::Completed)]);
}

#[test]
fn a_turn_of_the_resume_reply_that_cannot_be_read_does_not_fail_the_opening() {
    for (turns, asked) in [
        (json!([{"id": "u-old", "status": 7}]), 0),
        (json!([{"id": 5}]), 1),
        (json!({"id": "u-old"}), 1),
    ] {
        let mut open = open_of("/w");
        open.conversation = Some(Conversation {
            id: "t-1".into(),
            used: true,
        });
        let mut drive = Drive::configured(open, json!([]));
        drive.answer(|result| result["thread"]["turns"] = turns.clone());
        assert_eq!(drive.failure(), None, "{turns}");
        assert_eq!(count(&drive, TURNS), asked, "{turns}");
    }
}

#[test]
fn a_change_that_may_not_have_been_seen_leaves_the_card_refusals_only() {
    let patch = notice(
        "item/fileChange/patchUpdated",
        json!({"turnId": "u-1", "changes": []}),
    );
    for bytes in [b"not json".to_vec(), patch.to_string().into_bytes()] {
        let mut drive = running();
        drive.line(&file_item());
        drive.line(
            &json!({"id": 7, "method": "item/fileChange/requestApproval",
            "params": {"threadId": "t-1", "turnId": "u-1", "itemId": "f"}}),
        );
        let reads = count(&drive, READ);
        let step = drive.input(Input::Line {
            stream: Stream::Out,
            bytes: &bytes,
        });
        assert!(card(&step.events, "g1-7").is_some_and(|card| !card.complete));
        assert_eq!(count(&drive, READ), reads);
    }
}
