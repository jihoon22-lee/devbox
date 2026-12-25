//! The table of `next_step`, row by row.

use super::model::*;
use super::next::{Next, PendingSetting, Snapshot, next_step};
use devbox_harness::adapter::ChatContent;

fn waiting(id: &str, state: InstructionState) -> QueuedInstruction {
    QueuedInstruction {
        id: id.into(),
        content: ChatContent::Text {
            text: "go".into(),
            images: vec![],
        },
        state,
        reason: None,
        version: 1,
        at_ms: 1,
    }
}

/// An idle, running conversation with one reservation.
fn idle(queue: &[QueuedInstruction]) -> Snapshot<'_> {
    Snapshot {
        process: ChatProcess::On,
        held: false,
        turn: false,
        requests: 0,
        sending: false,
        paused: None,
        unknown: false,
        queue,
        direct: None,
        setting: None,
    }
}

#[test]
fn a_reservation_goes_out_when_nothing_is_in_the_way() {
    let queue = [
        waiting("r", InstructionState::Refused),
        waiting("a", InstructionState::Queued),
        waiting("b", InstructionState::Queued),
    ];
    assert_eq!(next_step(&idle(&queue)), Next::Send("a"));
}

#[test]
fn a_busy_conversation_waits() {
    let queue = [waiting("a", InstructionState::Queued)];
    for case in 0..6 {
        let mut s = idle(&queue);
        match case {
            0 => s.process = ChatProcess::Starting,
            1 => s.process = ChatProcess::Unknown,
            2 => s.held = true,
            3 => s.turn = true,
            4 => s.requests = 1,
            _ => s.sending = true,
        }
        s.direct = Some("a");
        assert_eq!(next_step(&s), Next::Wait, "case {case}");
    }
}

#[test]
fn a_pending_setting_comes_first_while_the_tool_runs() {
    let queue = [waiting("a", InstructionState::Queued)];
    for (setting, next) in [
        (PendingSetting::Held, Next::Wait),
        (PendingSetting::Asked, Next::Wait),
        (PendingSetting::Reopen, Next::Reopen),
        (PendingSetting::ByItself, Next::Set),
    ] {
        let mut s = idle(&queue);
        s.setting = Some(setting);
        assert_eq!(next_step(&s), next, "{setting:?}");
        // A tool that is off opens with the values it was chosen with.
        s.process = ChatProcess::Off;
        assert_eq!(next_step(&s), Next::Open, "{setting:?}");
    }
}

#[test]
fn without_a_candidate_it_waits() {
    assert_eq!(next_step(&idle(&[])), Next::Wait);
    let done = [waiting("r", InstructionState::Refused)];
    assert_eq!(next_step(&idle(&done)), Next::Wait);
    let queue = [waiting("a", InstructionState::Queued)];
    let mut stopped = idle(&queue);
    stopped.paused = Some(PauseReason::User);
    assert_eq!(next_step(&stopped), Next::Wait);
    let mut unconfirmed = idle(&queue);
    unconfirmed.unknown = true;
    assert_eq!(next_step(&unconfirmed), Next::Wait);
}

#[test]
fn a_tool_that_is_off_is_opened_for_a_candidate() {
    let queue = [waiting("a", InstructionState::Queued)];
    let mut s = idle(&queue);
    s.process = ChatProcess::Off;
    assert_eq!(next_step(&s), Next::Open);
}

#[test]
fn a_typed_instruction_passes_a_stop_and_an_unconfirmed_one() {
    let queue = [
        waiting("a", InstructionState::Queued),
        waiting("typed", InstructionState::Queued),
    ];
    let mut s = idle(&queue);
    s.direct = Some("typed");
    s.paused = Some(PauseReason::Interrupted);
    s.unknown = true;
    assert_eq!(next_step(&s), Next::Send("typed"));
}
