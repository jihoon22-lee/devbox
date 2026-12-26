//! The table of the reasons a conversation is opened again for.

use super::model::ChatProcess;
use super::reopen::{ReopenFor, Standing, may_open};
use crate::model::AgentsError;

const NOW: i64 = 1_000_000;

fn standing(process: ChatProcess) -> Standing {
    Standing {
        generation: 1,
        process,
        failed: false,
        turn: false,
        requests: false,
        awaiting_since: None,
        sending_since: None,
        unknown: false,
        missing_link: false,
        stopping: None,
        asked_since: None,
        compacting_since: None,
    }
}

/// `ok`, or the code of the refusal.
fn asked(why: ReopenFor, standing: Standing) -> String {
    match may_open(why, &standing, NOW) {
        Ok(()) => "ok".into(),
        Err(error) => format!("{error:?}"),
    }
}

fn user(standing: Standing) -> String {
    asked(ReopenFor::User, standing)
}

fn name(error: AgentsError) -> String {
    format!("{error:?}")
}

#[test]
fn what_is_not_connected_opens() {
    use ChatProcess::{Off, On, Starting, Unknown};
    for process in [Off, Unknown] {
        assert_eq!(user(standing(process)), "ok", "{process:?}");
    }
    for process in [Off, Starting, On, Unknown] {
        let failed = Standing {
            failed: true,
            turn: true,
            ..standing(process)
        };
        assert_eq!(user(failed), "ok", "{process:?}");
    }
    let open = name(AgentsError::ChatOpen {});
    assert_eq!(user(standing(Starting)), open);
    assert_eq!(user(standing(On)), open);
}

#[test]
fn a_task_that_never_started_cannot_be_opened() {
    let never = Standing {
        generation: 0,
        failed: true,
        ..standing(ChatProcess::Off)
    };
    for why in [
        ReopenFor::User,
        ReopenFor::Trust,
        ReopenFor::Instruction,
        ReopenFor::Setting,
    ] {
        let answer = asked(why, never);
        assert_eq!(answer, name(AgentsError::ResumeUnavailable), "{why:?}");
    }
}

#[test]
fn the_reasons_of_the_daemon_were_decided_by_its_next_step() {
    for why in [ReopenFor::Instruction, ReopenFor::Setting] {
        assert_eq!(asked(why, standing(ChatProcess::Off)), "ok", "{why:?}");
    }
}

#[test]
fn restoring_a_missing_link_requires_an_idle_settled_parent() {
    let missing = Standing {
        missing_link: true,
        ..standing(ChatProcess::On)
    };
    assert_eq!(user(missing), "ok");
    for busy in [
        Standing {
            turn: true,
            ..missing
        },
        Standing {
            requests: true,
            ..missing
        },
        Standing {
            awaiting_since: Some(NOW),
            ..missing
        },
        Standing {
            sending_since: Some(NOW),
            ..missing
        },
        Standing {
            asked_since: Some(NOW),
            ..missing
        },
        Standing {
            compacting_since: Some(NOW),
            ..missing
        },
    ] {
        assert_ne!(user(busy), "ok", "{busy:?}");
    }
}

#[test]
fn an_open_conversation_can_reopen_to_look_for_a_delivery() {
    let open = name(AgentsError::ChatOpen {});
    let running = name(AgentsError::TurnRunning {});
    for turn in [false, true] {
        for requests in [false, true] {
            for sending in [false, true] {
                for unknown in [false, true] {
                    let standing = Standing {
                        turn,
                        requests,
                        sending_since: sending.then_some(NOW - 1),
                        unknown,
                        ..standing(ChatProcess::On)
                    };
                    let expected = if turn || requests || sending {
                        &running
                    } else if unknown {
                        "ok"
                    } else {
                        &open
                    };
                    assert_eq!(user(standing), expected, "{standing:?}");
                }
            }
        }
    }
    let waiting = Standing {
        awaiting_since: Some(NOW - 1),
        unknown: true,
        ..standing(ChatProcess::On)
    };
    assert_eq!(user(waiting), running);
}

#[test]
fn a_changed_answer_about_the_folder_opens_an_idle_conversation() {
    use ChatProcess::{Off, On, Starting};
    let changed = |standing| asked(ReopenFor::Trust, standing);
    assert_eq!(changed(standing(Off)), "ok");
    assert_eq!(changed(standing(On)), "ok");
    assert_eq!(changed(standing(Starting)), name(AgentsError::ChatOpen {}));
    let running = name(AgentsError::TurnRunning {});
    let busy = |turn, requests| Standing {
        turn,
        requests,
        ..standing(On)
    };
    assert_eq!(changed(busy(true, false)), running);
    assert_eq!(changed(busy(false, true)), running);
}

#[test]
fn a_tool_that_does_not_answer_is_opened_again_after_a_while() {
    let stopping = |ago| Standing {
        turn: true,
        stopping: Some(NOW - ago),
        ..standing(ChatProcess::On)
    };
    let running = name(AgentsError::TurnRunning {});
    assert_eq!(user(stopping(10_000)), running);
    assert_eq!(user(stopping(10_001)), "ok");
    let sending = |turn, ago| Standing {
        turn,
        sending_since: Some(NOW - ago),
        ..standing(ChatProcess::On)
    };
    assert_eq!(user(sending(false, 30_000)), running);
    assert_eq!(user(sending(false, 30_001)), "ok");
    // A steering instruction in a turn that runs says nothing about the tool.
    assert_eq!(user(sending(true, 30_001)), running);
    // A confirmed instruction that never got a turn ages like one that is being sent.
    let awaiting = |turn, ago| Standing {
        turn,
        awaiting_since: Some(NOW - ago),
        ..standing(ChatProcess::On)
    };
    let running = name(AgentsError::TurnRunning {});
    assert_eq!(user(awaiting(false, 30_000)), running);
    assert_eq!(user(awaiting(false, 30_001)), "ok");
    assert_eq!(user(awaiting(true, 30_001)), running);
    // So do a setting and a compaction without an answer. Until then they hide whether anything
    // arrived. A turn shows that the compaction did, and says nothing of the setting.
    let open = name(AgentsError::ChatOpen {});
    for unknown in [false, true] {
        let asked = |turn, ago| Standing {
            turn,
            unknown,
            asked_since: Some(NOW - ago),
            ..standing(ChatProcess::On)
        };
        assert_eq!(user(asked(false, 30_000)), open);
        assert_eq!(user(asked(true, 30_000)), running);
        assert_eq!(user(asked(false, 30_001)), "ok");
        assert_eq!(user(asked(true, 30_001)), "ok");
        let compacting = |turn, ago| Standing {
            asked_since: None,
            compacting_since: Some(NOW - ago),
            ..asked(turn, ago)
        };
        assert_eq!(user(compacting(false, 30_000)), open);
        assert_eq!(user(compacting(false, 30_001)), "ok");
        assert_eq!(user(compacting(true, 30_001)), running);
    }
}
