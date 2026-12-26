//! Commands of Antigravity that outlive the turn they were started in.

use super::run::{Folders, Run};
use super::{Family, asked, launch, of_kind, open};
use crate::adapter::{Event, ItemUpdate, TurnEnd};
use crate::model::{ChatChoice, ChatItemBody, ItemStatus};

/// Runs in the background until `let_go`.
const SERVER: &str = "bg: until [ -e go ]; do sleep 0.05; done";

fn let_go(folders: &Folders) {
    std::fs::write(folders.work().join("go"), "").expect("a file");
}

/// The end of the next command, and the turn it is of.
fn over(run: &mut Run) -> (Option<String>, ItemStatus) {
    let of = |event: &Event| match event {
        Event::Item(ItemUpdate {
            open: false,
            turn,
            body: ChatItemBody::Command { status, .. },
            ..
        }) => Some((turn.clone(), *status)),
        _ => None,
    };
    let events = run.until(|event| of(event).is_some());
    events.last().and_then(of).expect("a command")
}

/// The key and the turn of the command that runs on after these events.
fn runs_on(events: &[Event]) -> (String, String) {
    let commands = of_kind(events, "command");
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(commands[0]["status"], "running");
    let shown = events.iter().find_map(|event| match event {
        Event::Item(ItemUpdate {
            key,
            turn: Some(turn),
            body: ChatItemBody::Command { .. },
            ..
        }) => Some((key.clone(), turn.clone())),
        _ => None,
    });
    shown.expect("a command")
}

/// `ag:11-daemon-selfrun-nothing:18`~22 in a turn like that of `ag:11-selfrun-permission:23`.
#[test]
fn a_run_of_the_tool_ends_while_its_command_goes_on() {
    let folders = Folders::new(Family::Antigravity);
    let mut run = Run::start(&folders, launch(Family::Antigravity));
    open(&mut run);
    let instruction = format!("later: 0 {SERVER}");
    let (_, events, ended) = asked(&mut run, &instruction, ChatChoice::AllowOnce);
    assert_eq!(ended, TurnEnd::Completed);
    let (_, turn) = runs_on(&events);
    folders.wait_for("bash");
    let_go(&folders);
    assert_eq!(over(&mut run), (Some(turn), ItemStatus::Done));
    assert_eq!(run.close(), Some(0));
}

/// `ag:05-permissions:60`~64 with a command of an earlier turn that runs.
#[test]
fn a_refusal_stops_no_command_of_an_earlier_turn() {
    let folders = Folders::new(Family::Antigravity);
    let mut run = Run::start(&folders, launch(Family::Antigravity));
    open(&mut run);
    let (_, events, ended) = asked(&mut run, SERVER, ChatChoice::AllowOnce);
    assert_eq!(ended, TurnEnd::Completed);
    let (key, turn) = runs_on(&events);
    let (_, events, ended) = asked(&mut run, "run: echo x", ChatChoice::RefuseAndStop);
    assert_eq!(ended, TurnEnd::Interrupted);
    assert_eq!(of_kind(&events, "command")[0]["status"], "refused");
    let closed = |event: &Event| matches!(event, Event::Closed { key: of, .. } if *of == key);
    assert!(!events.iter().any(closed), "{events:?}");
    let_go(&folders);
    assert_eq!(over(&mut run), (Some(turn), ItemStatus::Done));
    assert_eq!(run.close(), Some(0));
}
