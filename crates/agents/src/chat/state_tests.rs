use super::model::*;
use super::state::{ChatFacts, task_state};
use crate::state::AgentState as S;
use devbox_harness::adapter::{OpenFailure, TurnBy};

fn facts<'a>() -> ChatFacts<'a> {
    ChatFacts {
        process: ChatProcess::On,
        turn: None,
        open_requests: 0,
        sending: false,
        failure: None,
    }
}

fn turn() -> OpenTurn {
    OpenTurn {
        id: "t".into(),
        by: TurnBy::User,
        quiet: false,
        started_ms: 1,
    }
}

#[test]
fn a_failure_comes_first_and_names_its_reason() {
    let open = turn();
    for (failure, reason) in [
        (ChatFailure::Start { text: "x".into() }, "start_failed"),
        (ChatFailure::Prepare { code: 3 }, "setup:3"),
        (
            ChatFailure::Open {
                why: OpenFailure::SignIn,
            },
            "open_failed",
        ),
        (ChatFailure::Lost, "session_lost"),
    ] {
        let facts = ChatFacts {
            process: ChatProcess::Starting,
            turn: Some(&open),
            open_requests: 1,
            failure: Some(&failure),
            ..facts()
        };
        assert_eq!(
            task_state((S::Idle, None), &facts),
            (S::Failed, Some(reason.into()))
        );
    }
}

#[test]
fn starting_is_preparing_also_after_a_failure() {
    let facts = ChatFacts {
        process: ChatProcess::Starting,
        open_requests: 1,
        ..facts()
    };
    assert_eq!(
        task_state((S::Failed, Some("session_lost")), &facts),
        (S::Preparing, None)
    );
}

#[test]
fn a_failed_task_without_a_failure_stays_as_it_is() {
    let open = turn();
    let facts = ChatFacts {
        turn: Some(&open),
        open_requests: 1,
        ..facts()
    };
    assert_eq!(
        task_state((S::Failed, Some("branch_exists")), &facts),
        (S::Failed, Some("branch_exists".into()))
    );
}

#[test]
fn an_open_request_waits_and_a_turn_or_a_send_runs() {
    let open = turn();
    let asked = ChatFacts {
        turn: Some(&open),
        open_requests: 1,
        ..facts()
    };
    assert_eq!(task_state((S::Running, None), &asked), (S::Waiting, None));
    let working = ChatFacts {
        turn: Some(&open),
        ..facts()
    };
    assert_eq!(task_state((S::Idle, None), &working), (S::Running, None));
    let sending = ChatFacts {
        sending: true,
        ..facts()
    };
    assert_eq!(task_state((S::Idle, None), &sending), (S::Running, None));
}

#[test]
fn review_stays_until_a_turn_starts_and_the_rest_is_idle() {
    assert_eq!(task_state((S::Review, None), &facts()), (S::Review, None));
    let open = turn();
    let working = ChatFacts {
        turn: Some(&open),
        ..facts()
    };
    assert_eq!(task_state((S::Review, None), &working), (S::Running, None));
    for before in [S::Preparing, S::Running, S::Waiting, S::Idle] {
        assert_eq!(task_state((before, None), &facts()), (S::Idle, None));
    }
}

#[test]
fn a_task_being_prepared_stays_so_while_its_process_is_unknown() {
    let unknown = ChatFacts {
        process: ChatProcess::Unknown,
        ..facts()
    };
    let before = (S::Preparing, None);
    assert_eq!(task_state(before, &unknown), (S::Preparing, None));
}
