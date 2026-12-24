//! What a lost line or a lost write may not take away.

use super::*;

#[test]
fn a_report_is_not_cut_to_the_length_of_a_command() {
    let english = "report line\n".repeat(1000);
    let korean = "보고서의 한 줄입니다\n".repeat(400);
    for report in [english, korean] {
        assert!(report.len() > 4 * 1024);
        let mut drive = working();
        drive.line(&agent(None, "a"));
        drive.line(&listed(&["ta"]));
        drive.line(&linked("ta", "a"));
        let step = drive.line(&over("ta", "a", "completed", &report));
        assert_eq!(step.events[0], append("g1-t1/a", &report));
    }
}

/// `task_started` and `task_notification` are both lost: the result names the task.
#[test]
fn a_result_links_the_task_it_names_to_its_call() {
    let mut drive = working();
    drive.line(&bash(None, "c1"));
    drive.line(&listed(&["t1"]));
    let step = drive.line(&returns(
        "c1",
        json!({"backgroundTaskId": "t1", "stdout": ""}),
    ));
    assert_eq!(items(&step), no_turn(&["g1-t1/c1"]));
    let wanted = work("t1", "run c1", Some("g1-t1"), true);
    assert_eq!(works(&step.events), [Some(vec![wanted])]);
    let step = drive.line(&listed(&[]));
    assert_eq!(
        step.events,
        [
            closed("g1-t1/c1", ItemStatus::Stopped),
            Event::Work(Some(Vec::new())),
        ]
    );
}

/// A subagent's command asks, the answer is written, and only then its subagent leaves the turn.
fn answered_while_leaving() -> (Drive, u64) {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&bash(Some("a"), "c"));
    drive.line(&asks("r1", "c"));
    let allow = answer("g1-r1", ChatChoice::AllowOnce);
    let write = drive.unconfirmed(Input::Do(allow)).writes[0].id;
    drive.line(&listed(&["ta"]));
    drive.line(&linked("ta", "a"));
    (drive, write)
}

/// The card is open without a turn and an allow on it goes to the request.
fn allows_that_call(drive: &mut Drive, step: &Step) {
    let card = step.events.iter().find_map(|event| match event {
        Event::Item(update) if update.key == "g1-r1" => Some(update.clone()),
        _ => None,
    });
    let card = card.unwrap_or_else(|| panic!("no card in {:?}", step.events));
    assert_eq!((card.turn, card.open), (None, true));
    let step = drive.command(answer("g1-r1", ChatChoice::AllowOnce));
    let wrote = sent(&step);
    assert_eq!(wrote[0]["response"]["request_id"], "r1");
    assert_eq!(
        wrote[0]["response"]["response"],
        json!({"behavior": "allow"})
    );
}

#[test]
fn a_lost_answer_after_the_turn_brings_the_card_back() {
    let (mut drive, write) = answered_while_leaving();
    let ended = drive.line(&result());
    let request = "g1-r1".into();
    assert!(ended.events.contains(&Event::RequestClosed { request }));
    let step = drive.input(Input::NotWritten(write));
    assert_eq!(asked_for(&step), ["initialize"]);
    // The tool still waits for it.
    let waiting = asks("r1", "c");
    let id = sent(&step)[0]["request_id"].clone();
    let step = drive.line(&json!({"type": "control_response", "response": {
        "subtype": "success", "request_id": id, "response": {"session_state": "running",
            "work_in_flight": {"background_tasks": 1, "session_cron_list": []}},
        "pending_permission_requests": [waiting]}}));
    allows_that_call(&mut drive, &step);
}

#[test]
fn a_lost_answer_before_the_turn_ends_leaves_a_card_without_a_turn() {
    let (mut drive, write) = answered_while_leaving();
    let step = drive.input(Input::NotWritten(write));
    assert!(asked_for(&step).is_empty(), "{:?}", step.writes);
    let request = "g1-r1".into();
    assert_eq!(step.events[0], Event::AnswerFailed { request });
    let ended = drive.line(&result());
    let closes = |e: &Event| matches!(e, Event::RequestClosed { .. });
    assert!(!ended.events.iter().any(closes), "{:?}", ended.events);
    allows_that_call(&mut drive, &step);
}

#[test]
fn a_lost_answer_of_a_closed_card_asks_nothing_when_nothing_runs_on() {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&bash(Some("a"), "c"));
    drive.line(&asks("r1", "c"));
    let allow = answer("g1-r1", ChatChoice::AllowOnce);
    let write = drive.unconfirmed(Input::Do(allow)).writes[0].id;
    drive.line(&result());
    let step = drive.input(Input::NotWritten(write));
    assert!(
        step.events.is_empty() && step.writes.is_empty(),
        "{:?}",
        step.events
    );
}
