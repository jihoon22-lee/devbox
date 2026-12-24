//! `fake-claude.py` run as a process: that it speaks like the recorded tool, and the adapter
//! against it.

mod fields;
mod run;

use crate::adapter::*;
use crate::model::*;
use run::{Folders, Launch, Run};
use serde_json::json;
use std::time::Duration;

#[test]
fn a_conversation_is_stopped_and_opened_again() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say("run: echo x >> marker");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    run.ended();
    assert_eq!(folders.marker("marker").as_deref(), Some("x\n"));

    run.say("ask");
    let (card, _, _) = run.request();
    let field = |name: &str, values: &[&str]| FieldAnswer {
        name: name.into(),
        values: values.iter().map(|value| (*value).to_owned()).collect(),
    };
    let fields = vec![field("q1", &["SQLite"]), field("q2", &["Auth", "Logs"])];
    run.answer(&card, ChatAnswer::Fields { fields });
    assert_eq!(
        run.answer_text(),
        "{\"Which database should we use?\": \"SQLite\", \
         \"Which features do you want?\": \"Auth, Logs\"}"
    );
    run.ended();

    run.say("slow: 30");
    run.until(|event| matches!(event, Event::Append { .. }));
    run.interrupt("g1-t3");
    assert_eq!(run.ended(), ("g1-t3".into(), TurnEnd::Interrupted));
    // The last result is the interrupted one.
    assert_eq!(run.close(), Some(1));
    assert_eq!(run.process, [ProcessStep::CloseInput]);

    let again = Launch {
        generation: 2,
        conversation: Some(Conversation {
            id: run.fresh.clone(),
            used: false,
        }),
        ..Launch::default()
    };
    let resume = format!("--resume={}", run.fresh);
    let mut run = Run::start(&folders, again);
    assert_eq!(run.args.last(), Some(&resume));
    run.opened();
    run.say("hello");
    assert_eq!(run.answer_text(), "echo: hello");
    assert_eq!(run.ended(), ("g2-t1".into(), TurnEnd::Completed));
    assert_eq!(run.close(), Some(0));
    assert_eq!(folders.got("user").len(), 4);
    assert_eq!(folders.marker("marker").as_deref(), Some("x\n"));
}

#[test]
fn the_fake_does_not_outlive_its_reader() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say("background: sleep 1");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    run.ended();
    // The last line of the turn: after it only the background command makes the fake write.
    run.line(|line| line["state"] == "completed");
    run.stop_listening();
    assert_eq!(run.exit_within(Duration::from_secs(5)), Some(1));
}
