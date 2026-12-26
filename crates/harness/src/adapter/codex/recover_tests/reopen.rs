//! Reopening a conversation: what a failed `thread/resume` means and which instructions are found.

use super::*;
use crate::adapter::codex::Codex;
use crate::adapter::codex::open_tests::user_layer;
use std::time::Duration;

fn resumed(used: bool, unsettled: &[&str]) -> Open {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-old".into(),
        used,
    });
    open.unsettled = unsettled.iter().map(|id| (*id).to_owned()).collect();
    open
}

fn refused(used: bool, message: &str) -> Drive {
    let mut drive = Drive::configured(resumed(used, &["i-9"]), json!([user_layer(json!({}))]));
    drive.error("thread/resume", message);
    drive
}

#[test]
fn a_thread_that_is_not_there_is_gone_or_made_anew() {
    for message in [
        "no rollout found for thread id t-old",
        "failed to read thread t-old",
    ] {
        let drive = refused(true, message);
        assert_eq!(drive.failure(), Some(&OpenFailure::Gone), "{message}");

        let mut drive = refused(false, message);
        assert_eq!(drive.failure(), None, "{message}");
        let params = drive.asked("thread/start")["params"].clone();
        assert!(params.get("threadId").is_none() && params.get("excludeTurns").is_none());
        let step = drive.reply(
            "thread/start",
            json!({"thread": {"id": "t-new"}, "model": "gpt-d", "approvalPolicy": "on-request",
                "approvalsReviewer": "user",
                "sandbox": {"type": "workspaceWrite", "writableRoots": [], "networkAccess": false}}),
        );
        assert_eq!(
            step.events.first(),
            Some(&Event::Opened {
                conversation: "t-new".into(),
                version: Some("0.180.0".into()),
                replaced: true,
            })
        );
        // A new thread has no history to search.
        assert!(step.writes.is_empty(), "{step:?}");
    }
    let drive = refused(false, "thread t-old already has an active writer");
    assert_eq!(drive.failure(), Some(&OpenFailure::InUse));
    let drive = refused(false, "something else");
    assert_eq!(
        drive.failure(),
        Some(&OpenFailure::Tool {
            message: "something else".into()
        })
    );
}

#[test]
fn the_recorded_refusals_to_resume() {
    let with = |name: &str, used: bool| {
        let play = Play {
            used: Some(used),
            ..Play::default()
        };
        replay(name, &play)
    };
    // Never used, it is made anew; the trace ends before a reply, so it is driven by hand.
    let fixture = crate::adapter::codex::replay::fixture("06-first-rollout-kill-00-resume.jsonl");
    let line = fixture.lines().nth(5).expect("line 6");
    let line: Value = serde_json::from_str(line).expect("JSON");
    let message = line["msg"]["error"]["message"].as_str().expect("an error");
    let drive = refused(false, message);
    assert_eq!(drive.failure(), None);
    assert!(
        drive.asked("thread/start")["params"]
            .get("threadId")
            .is_none()
    );

    let gone = with("06-first-rollout-kill-00-resume", true);
    assert_eq!(gone.at(6), [Event::OpenFailed(OpenFailure::Gone)]);
    let held = with("06-two-servers-B", true);
    assert_eq!(held.at(7), [Event::OpenFailed(OpenFailure::InUse)]);
}

const HELD: &str = "thread t-old already has an active writer";

/// A conversation the terminal had last, whose first `thread/resume` failed with `message`.
fn back(message: &str) -> Drive {
    let open = Open {
        from_terminal: true,
        ..resumed(true, &["i-9"])
    };
    let mut drive = Drive::configured(open, json!([]));
    drive.error("thread/resume", message);
    drive
}

fn resumes(drive: &Drive) -> usize {
    let asked = drive.sent.iter();
    asked
        .filter(|line| line["method"] == "thread/resume")
        .count()
}

fn waits(drive: &Drive) -> usize {
    let said = drive.events.iter();
    said.filter(|event| **event == Event::OpenWaits).count()
}

/// The five seconds pass: the thread is asked for once more, and once only.
fn asks_again(drive: &mut Drive) {
    assert_eq!(drive.adapter.wake(), Some(Duration::from_secs(5)));
    let before = resumes(drive);
    let step = drive.input(Input::Wake);
    assert_eq!((step.events.len(), step.writes.len()), (0, 1));
    assert_eq!(drive.adapter.wake(), None, "its answer is waited for");
    assert_eq!(drive.input(Input::Wake), Step::default());
    assert_eq!(resumes(drive), before + 1);
}

#[test]
fn codex_is_asked_again_while_it_holds() {
    // Refused three times, then taken.
    let mut drive = back(HELD);
    for _ in 0..2 {
        asks_again(&mut drive);
        drive.error("thread/resume", HELD);
    }
    asks_again(&mut drive);
    let step = drive.answer(|_| {});
    assert!(matches!(
        step.events.first(),
        Some(Event::Opened {
            replaced: false,
            ..
        })
    ));
    assert_eq!((waits(&drive), resumes(&drive)), (1, 4));
    assert_eq!((drive.failure(), drive.adapter.wake()), (None, None));

    // Never let go. What was counted survives a restart of the daemon.
    let mut drive = back(HELD);
    for _ in 0..18 {
        assert_eq!(drive.failure(), None);
        drive.adapter = Codex.load(&drive.adapter.save()).expect("saved");
        asks_again(&mut drive);
        drive.adapter = Codex.load(&drive.adapter.save()).expect("saved");
        drive.error("thread/resume", HELD);
    }
    assert_eq!(drive.failure(), Some(&OpenFailure::InUse));
    assert_eq!((waits(&drive), resumes(&drive)), (1, 19));
    assert_eq!(drive.adapter.wake(), None);
    assert_eq!(drive.input(Input::Wake), Step::default());

    // Another error, and a conversation that does not come from the terminal, fail at once.
    let failure = OpenFailure::Tool {
        message: "something else".into(),
    };
    for (drive, failure) in [
        (back("something else"), failure),
        (refused(true, HELD), OpenFailure::InUse),
    ] {
        assert_eq!(drive.failure(), Some(&failure));
        assert_eq!((waits(&drive), resumes(&drive)), (0, 1));
        assert_eq!(drive.adapter.wake(), None);
    }

    // Nothing is asked for once the tool is to end.
    let mut drive = back(HELD);
    drive.input(Input::Close);
    assert_eq!(drive.adapter.wake(), None);
    assert_eq!(drive.input(Input::Wake), Step::default());
    let mut drive = back(HELD);
    asks_again(&mut drive);
    drive.input(Input::Close);
    drive.error("thread/resume", HELD);
    assert_eq!(drive.failure(), Some(&OpenFailure::InUse));
    assert_eq!((drive.adapter.wake(), resumes(&drive)), (None, 2));
}

fn said(turn: &str, client: &str) -> Value {
    json!({"turnId": turn, "item": {"type": "userMessage", "id": format!("m-{client}"),
        "clientId": client, "content": []}})
}

#[test]
fn what_was_not_confirmed_is_searched_in_the_history() {
    let mut drive = Drive::configured(resumed(true, &["i-1", "i-2", "i-3"]), json!([]));
    drive.answer(|_| {});
    let params = drive.asked("thread/items/list")["params"].clone();
    assert_eq!(
        params,
        json!({"threadId": "t-old", "limit": 100, "sortDirection": "desc", "deferImages": true})
    );
    let accepted = |id: &str| Event::Accepted {
        instruction: id.into(),
    };
    let answer = json!({"turnId": "u", "item": {"type": "agentMessage", "id": "a", "text": "x"}});
    let step = drive.reply(
        "thread/items/list",
        json!({"data": [said("u-2", "i-2"), answer, said("u-2", "i-2")], "nextCursor": "c-2"}),
    );
    // Nothing else of the past comes into the timeline.
    assert_eq!(step.events, [accepted("i-2")]);
    assert_eq!(drive.asked("thread/items/list")["params"]["cursor"], "c-2");
    for page in 3..=10 {
        drive.reply(
            "thread/items/list",
            json!({"data": [], "nextCursor": format!("c-{page}")}),
        );
    }
    let before = drive.sent.len();
    let step = drive.reply(
        "thread/items/list",
        json!({"data": [said("u-1", "i-1")], "nextCursor": "c-11"}),
    );
    assert_eq!(step.events, [accepted("i-1")]);
    // Ten pages at most: `i-3` stays unconfirmed.
    assert_eq!(drive.sent.len(), before);
}

#[test]
fn the_recorded_reopening_finds_the_instruction() {
    let play = Play {
        unsettled: &["cm-command"],
        ..Play::default()
    };
    let replay = replay("06-danger-full-access-command-2-resume", &play);
    assert!(matches!(
        replay.at(8),
        [
            Event::Opened {
                replaced: false,
                ..
            },
            ..
        ]
    ));
    let accepted = Event::Accepted {
        instruction: "cm-command".into(),
    };
    assert_eq!(replay.at(12), [accepted]);
    assert!(matches!(
        replay.at(26),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Completed,
                ..
            }
        ]
    ));
}
