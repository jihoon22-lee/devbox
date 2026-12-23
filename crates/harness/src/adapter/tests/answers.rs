//! An answer to a closed request, or a second one while one waits, is dropped.

use super::traces::{after_open, answer_request, line, request};
use super::{Broken, check_contract};
use crate::adapter::*;

fn closed() -> (Input<'static>, Step) {
    line(vec![Event::RequestClosed {
        request: "r".into(),
    }])
}

fn asked() -> (Input<'static>, Step) {
    line(vec![request()])
}

fn dropped() -> (Input<'static>, Step) {
    (answer_request(), Step::default())
}

#[test]
fn an_answer_to_a_closed_request_or_a_second_one_owes_nothing() {
    for steps in [
        vec![asked(), closed(), dropped()],
        vec![asked(), dropped(), dropped(), closed()],
    ] {
        assert_eq!(check_contract(&after_open(steps)), Ok(()));
    }
}

#[test]
fn a_dropped_answer_that_does_something_is_caught() {
    let mut written = Step::default();
    written.writes.push(Write {
        id: 1,
        bytes: b"x\n".to_vec(),
    });
    let failed = Step {
        events: vec![Event::AnswerFailed {
            request: "r".into(),
        }],
        ..Step::default()
    };
    let rule = "a late answer is dropped";
    for (step, steps) in [
        (
            4,
            vec![asked(), closed(), (answer_request(), written.clone())],
        ),
        (4, vec![asked(), dropped(), (answer_request(), written)]),
        (4, vec![asked(), dropped(), (answer_request(), failed)]),
    ] {
        let found = check_contract(&after_open(steps));
        assert_eq!(found, Err(Broken { step, rule }));
    }
}
