//! OpenCode and Antigravity, which one fake plays, and where they do another thing for a word than
//! the other tools do.

use super::{Live, Place, fixtures};
use crate::{common, position, transcript};
use devbox_harness::adapter::{
    self, ChatContent, ChatWork, Command, Event, Family, Open, Tool, TurnBy,
};
use std::os::unix::fs::symlink;
use std::process::Command as Process;

const TOOLS: [Family; 2] = [Family::OpenCode, Family::Antigravity];

/// The fake through a link with the name of the tool, by which its adapter knows OpenCode. Its
/// home is the folder of the fake, so that nothing falls back to the real one.
pub fn process(place: &Place, tool: &dyn Tool, open: &mut Open) -> Process {
    let (name, words) = match place.family {
        Family::OpenCode => ("opencode", "opencode"),
        _ => ("agy", "antigravity"),
    };
    let home = place.home.path();
    let program = home.join(name);
    if !program.exists() {
        symlink(fixtures().join("acp/fake-acp.py"), &program).expect("a link");
    }
    let words = ["--as", words, "--dir", home.to_str().expect("a path")];
    let command = format!("{} {}", program.display(), words.join(" "));
    let folder = open.folder.clone();
    let var = |name: &str| (name == "HOME").then(|| home.into());
    let place = adapter::Place {
        folder: &folder,
        home,
        var: &var,
        command: &command,
    };
    tool.recall(open, &place).expect("recall");
    let mut process = Process::new(program);
    process
        .args(words)
        .args(tool.arguments(open))
        .env("HOME", home)
        .envs(tool.environment(&place, open).expect("the variables"));
    process
}

/// What the synthetic tool does for a word, in the way of this one.
fn as_done_by(family: Family, word: &str, synthetic: &[String]) -> Vec<String> {
    let opencode = family == Family::OpenCode;
    let mut wanted = synthetic.to_vec();
    match word {
        // A question has something to pick, so there is one.
        "ask" => {
            let both = wanted[0].find(r#", ("q2""#).expect("the second question");
            let last = wanted[0].rfind("] allowOnce").expect("the end");
            wanted[0].replace_range(both..last, "");
            if opencode {
                // `oc:05-question-form:10`: a short name and the question.
                wanted[0] = wanted[0].replace(r#""q1", "색""#, r#""q0", "색: 어느 색입니까?""#);
            }
            // The call that asks is there as well: `oc:05-question-form:8`, `ag:05-question-form:9`.
            wanted.insert(0, "tool None".into());
        }
        // The provider's error in the words of the tool.
        "fail: 망가졌습니다" => {
            let said = if opencode {
                // `oc:15-error-quota:8`
                "Internal error: 망가졌습니다"
            } else {
                // `ag:03-error-401:12`
                "⚠ agent executor error: generating and executing: 망가졌습니다"
            };
            wanted = vec![format!("failed: {said}")];
        }
        // It does not tell that it makes room by itself: `ag:09-compaction:31`.
        "compact" if !opencode => {
            wanted.remove(0);
        }
        _ => {}
    }
    // A refusal is the end of the turn.
    if wanted[0].contains("Some(Refused)") {
        wanted.truncate(2);
        wanted.push("Interrupted".into());
        if opencode && wanted[0].starts_with("command") {
            // `oc:05-permissions:22`
            wanted[0].push_str("The user declined this tool call");
        }
    }
    // So it is offered as that. Only Antigravity goes on without the answer to a question.
    for line in &mut wanted {
        if opencode || !line.starts_with("request Question") {
            *line = line.replace("refuse=true", "refuse=false");
        }
    }
    wanted
}

#[test]
fn opencode_and_antigravity_do_the_same_for_a_word() {
    let synthetic = transcript(Family::Synthetic);
    for family in TOOLS {
        for ((word, one), (_, other)) in synthetic.iter().zip(&transcript(family)) {
            assert_eq!(*other, as_done_by(family, word, one), "{family:?} {word}");
        }
    }
}

fn started(events: &[Event]) -> (String, TurnBy) {
    let at = position(events, |event| matches!(event, Event::TurnStarted { .. }));
    match &events[at] {
        Event::TurnStarted { turn, by, .. } => (turn.clone(), *by),
        _ => unreachable!(),
    }
}

/// They read it once what they are saying is said, and answer it in the same turn.
#[test]
fn what_comes_into_an_answer_is_answered_after_it() {
    for family in TOOLS {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        live.say("slow: 1");
        let mut events = live.piece();
        live.command(Command::Steer {
            id: "s-1".into(),
            turn: started(&events).0,
            content: ChatContent::Text { text: "더".into() },
        });
        events.extend(live.turn());
        let slow = "느림 ".repeat(5);
        let wanted = [
            &format!("answer {slow}"),
            "answer echo: slow: 1",
            "answer echo: 더",
            "Completed",
        ];
        assert_eq!(common(&events), wanted, "{family:?}");
        // Several conversations share a record: each is found by its folder.
        let folder = serde_json::json!(place.folder());
        assert!(place.record().iter().all(|line| line["folder"] == folder));
    }
}

/// A subagent of OpenCode, a schedule of Antigravity: neither is a process of its own.
#[test]
fn what_stays_is_no_command_with_these_two() {
    for family in TOOLS {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        live.say("stay: 1");
        let events = live.turn();
        let said = common(&events);
        assert_eq!(
            said[said.len() - 2..],
            ["answer echo: stay: 1", "Completed"],
            "{family:?}"
        );
        let told = events.iter().rev().find_map(|event| match event {
            Event::Work(work) => work.clone(),
            _ => None,
        });
        let work: Vec<ChatWork> = told.expect("the work");
        assert_eq!(work.len(), 1, "{family:?}: {work:?}");
        assert!(!work[0].process, "{family:?}: {work:?}");
        // When its time is over the tool tells of it in a turn of its own.
        let events = live.until("a turn", |event| matches!(event, Event::TurnStarted { .. }));
        assert_eq!(started(&events).1, TurnBy::Tool, "{family:?}");
    }
}
