//! When the tool of a conversation may be ended because nobody uses it.

use super::{
    idle::{ConversationSettings, IdleFacts, may_stop, rest_failed},
    model::*,
    settings_tests::{asking, changed},
    store::InstructionRow,
    work::StillRunning,
};
use devbox_harness::{
    adapter::{Conversation, OpenFailure, TurnBy},
    model::SettingKey,
};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(60);

fn nothing() -> StillRunning {
    StillRunning {
        state: "1:".into(),
        turn: false,
        items: vec![],
        total: 0,
        known: true,
    }
}

fn all_yes(running: &StillRunning) -> IdleFacts<'_> {
    IdleFacts {
        quiet: LIMIT,
        turn: false,
        requests: 0,
        waiting: 0,
        pending: false,
        partner: false,
        running,
        version: Some("1.0.0"),
        proven: Some("1.0.0"),
        conversation_used: true,
    }
}

#[test]
fn every_fact_alone_can_say_no() {
    let running = nothing();
    let yes = || all_yes(&running);
    assert!(may_stop(&yes(), LIMIT));
    assert!(!may_stop(&yes(), Duration::ZERO), "never");
    let server = StillRunning {
        items: vec!["sleep 300".into()],
        total: 1,
        ..nothing()
    };
    let hidden = StillRunning {
        known: false,
        ..nothing()
    };
    let changed = [
        (
            "a use a moment ago",
            IdleFacts {
                quiet: LIMIT - Duration::from_millis(1),
                ..yes()
            },
        ),
        (
            "a turn",
            IdleFacts {
                turn: true,
                ..yes()
            },
        ),
        (
            "a request",
            IdleFacts {
                requests: 1,
                ..yes()
            },
        ),
        (
            "an instruction",
            IdleFacts {
                waiting: 1,
                ..yes()
            },
        ),
        (
            "a setting",
            IdleFacts {
                pending: true,
                ..yes()
            },
        ),
        ("a server", all_yes(&server)),
        ("what cannot be read", all_yes(&hidden)),
        (
            "no proof",
            IdleFacts {
                proven: None,
                ..yes()
            },
        ),
        (
            "nothing said yet",
            IdleFacts {
                conversation_used: false,
                ..yes()
            },
        ),
    ];
    for (what, facts) in changed {
        assert!(!may_stop(&facts, LIMIT), "{what}");
    }
    for version in [Some("0.9.9"), None, Some("dev")] {
        let facts = IdleFacts { version, ..yes() };
        assert!(!may_stop(&facts, LIMIT), "{version:?}");
    }
    let later = IdleFacts {
        version: Some("1.2.0"),
        quiet: LIMIT * 9,
        ..yes()
    };
    assert!(may_stop(&later, LIMIT));
}

#[test]
fn idle_stop_starts_at_the_proven_patch_version() {
    let running = nothing();
    for (version, stops) in [
        (Some("2.6.6"), false),
        (Some("2.6.7"), true),
        (Some("2.6.8"), true),
        (Some("next"), false),
        (None, false),
    ] {
        let facts = IdleFacts {
            version,
            proven: Some("2.6.7"),
            ..all_yes(&running)
        };
        assert_eq!(may_stop(&facts, LIMIT), stops, "{version:?}");
    }
}

pub(super) fn rested() -> ChatRecord {
    ChatRecord {
        tool: "synthetic".into(),
        process: ChatProcess::On,
        version: Some("1.0.0".into()),
        conversation: Some(Conversation {
            id: "c".into(),
            used: true,
        }),
        ..Default::default()
    }
}

type Changes = fn(&mut ChatRecord);

fn row(state: InstructionState) -> InstructionRow {
    InstructionRow {
        id: "i".into(),
        place: 1,
        state,
        version: 1,
        hash: String::new(),
        stored: None,
    }
}

#[test]
fn what_is_stored_of_a_conversation_keeps_its_tool() {
    let running = nothing();
    let stops = |record: &ChatRecord, rows: &[InstructionRow], requests| {
        let facts = IdleFacts::of(record, rows, requests, &running, LIMIT, Some("1.0.0"));
        may_stop(&facts, LIMIT)
    };
    assert!(stops(&rested(), &[], 0));
    // It was turned down, and only the user can do something with it.
    assert!(stops(&rested(), &[row(InstructionState::Refused)], 0));
    assert!(!stops(&rested(), &[], 1), "a request");
    for state in [
        InstructionState::Queued,
        InstructionState::Sending,
        InstructionState::Unknown,
    ] {
        assert!(!stops(&rested(), &[row(state)], 0), "{state:?}");
    }
    let keeps: [(&str, Changes); 8] = [
        ("a turn", |record| {
            record.turn = Some(OpenTurn {
                id: "t".into(),
                by: TurnBy::Tool,
                quiet: true,
                started_ms: 0,
            });
        }),
        ("a turn to come", |record| {
            record.awaiting_turn = Some("i".into());
        }),
        ("a compaction", |record| record.compacting = Some(1)),
        ("one that goes first", |record| {
            record.direct = Some("i".into());
        }),
        ("a setting that waits", |record| {
            changed(record, SettingKey::Effort, Some("high"));
        }),
        ("a setting that is out", |record| {
            *record = ChatRecord {
                asked: asking("high").asked,
                ..rested()
            };
        }),
        ("no conversation", |record| record.conversation = None),
        ("a version nobody knows", |record| record.version = None),
    ];
    for (what, change) in keeps {
        let mut record = rested();
        change(&mut record);
        assert!(!stops(&record, &[], 0), "{what}");
    }
}

#[test]
fn only_a_failed_reopening_after_a_rest_says_something_about_resting() {
    use OpenFailure::{Gone, OtherConversation, SignIn, Tool};
    let failed = |idle_stopped, why| {
        rest_failed(&ChatRecord {
            idle_stopped,
            failure: Some(ChatFailure::Open { why }),
            ..rested()
        })
    };
    let tool = || Tool {
        message: "no".into(),
    };
    assert!(failed(true, Gone));
    assert!(failed(true, OtherConversation));
    assert!(failed(true, tool()));
    assert!(!failed(true, SignIn));
    assert!(!failed(false, tool()));
    let lost = ChatRecord {
        idle_stopped: true,
        failure: Some(ChatFailure::Lost),
        ..rested()
    };
    assert!(!rest_failed(&lost));
}

#[test]
fn the_section_takes_one_whole_number_of_minutes() {
    let read = |text: &str| ConversationSettings::from_table(&text.parse().expect("TOML"));
    let minutes = |text| read(text).map(|settings| settings.idle_stop_minutes);
    assert_eq!(minutes(""), Ok(60));
    assert_eq!(minutes("idle_stop_minutes = 0"), Ok(0));
    assert_eq!(minutes("idle_stop_minutes = 10080"), Ok(10_080));
    for wrong in [
        "idle_stop_minutes = 'x'",
        "idle_stop_minutes = -1",
        "idle_stop_minutes = 1.5",
        "idle_stop_minutes = 10081",
        "idle_stop_hours = 1",
    ] {
        assert!(minutes(wrong).is_err(), "{wrong}");
    }
}
