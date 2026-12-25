//! Pi and omp, and where they do another thing for a word than the other tools do.

use super::{Live, PATIENCE, Place};
use crate::{common, position, running, spawned, transcript};
use devbox_harness::adapter::{ChatCommand, ChatContent, Command, Event, Family};
use devbox_harness::model::SettingKey;
use serde_json::json;
use std::time::{Duration, Instant};

const TOOLS: [Family; 2] = [Family::Pi, Family::Omp];

/// What the synthetic tool does for a word, in the way of this one.
fn as_done_by(family: Family, word: &str, synthetic: &[String]) -> Vec<String> {
    let mut wanted = synthetic.to_vec();
    if family == Family::Omp {
        match word {
            // Refusing it ends the turn, and is offered as that.
            "ask" => wanted[0] = wanted[0].replace("refuse=true", "refuse=false"),
            // Behind the output omp says the code: `omp:exit_codes`.
            "run: echo no; exit 3" => wanted[0].push_str("\n\n[exit code 3]"),
            _ => {}
        }
        return wanted;
    }
    if word == "ask" {
        // One dialog of an extension: `pi:dialogs:5`.
        let options = r#"["빨강", "파랑"], false, false"#;
        wanted[0] = format!(
            r#"request Question [("value", "고르기", One, {options})] allowOnce=false refuse=true"#
        );
    }
    for line in &mut wanted {
        // Pi asks for no approval. Its extension does, and what it stops has failed with the
        // extension's words: `pi:dialogs:40,43`. Changed files have no place for those.
        *line = line
            .replace("Command allowOnce=true", "Question [] allowOnce=false")
            .replace("Files allowOnce=true", "Question [] allowOnce=false")
            .replace(
                "command Some(Refused) None ",
                "command Some(Failed) None blocked by extension",
            )
            .replace("files Some(Refused)", "tool None");
    }
    wanted
}

#[test]
fn pi_and_omp_do_the_same_for_a_word() {
    let synthetic = transcript(Family::Synthetic);
    for family in TOOLS {
        for ((word, one), (_, other)) in synthetic.iter().zip(&transcript(family)) {
            assert_eq!(*other, as_done_by(family, word, one), "{family:?} {word}");
        }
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
        let at = position(&events, |event| matches!(event, Event::TurnStarted { .. }));
        let Event::TurnStarted { turn, .. } = &events[at] else {
            unreachable!()
        };
        live.command(Command::Steer {
            id: "s-1".into(),
            turn: turn.clone(),
            content: ChatContent::Text {
                text: "더".into(),
                images: vec![],
            },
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
        let folder = json!(place.folder());
        assert!(place.record().iter().all(|line| line["folder"] == folder));
    }
}

#[test]
fn pi_tells_of_no_command_that_stays() {
    let place = Place::new(Family::Pi);
    let mut live = Live::open(&place, "f-1", None);
    live.opened();
    live.say("stay: 60");
    let events = live.turn();
    assert!(!events.iter().any(|event| matches!(event, Event::Work(_))));
    let said = common(&events);
    assert_eq!(
        said[said.len() - 2..],
        ["answer echo: stay: 60", "Completed"]
    );
    let pid = spawned(&place).expect("the sleep");
    assert!(running(pid));
    drop(live);
    let started = Instant::now();
    while running(pid) {
        assert!(started.elapsed() < PATIENCE, "the sleep outlives the tool");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// As `app/e2e/chatTools.ts` picks them.
#[test]
fn the_tool_offers_what_the_screen_tests_pick() {
    for family in TOOLS {
        let place = Place::new(family);
        // omp ends its background work with `jobs`, so that one is there.
        let names = match family {
            Family::Pi => ["review", "rename"],
            _ => ["jobs", "rename"],
        };
        let about = ["바뀐 코드를 살펴본다", "이름을 바꾼다"];
        let commands: Vec<_> = names
            .iter()
            .zip(about)
            .map(|(name, about)| json!({"name": name, "description": about}))
            .collect();
        place.set_up(json!({"commands": commands}));
        let mut live = Live::open(&place, "f-1", None);
        let events = live.until("Commands", |event| matches!(event, Event::Commands(_)));
        let offered = names.iter().zip(about).map(|(name, about)| ChatCommand {
            name: (*name).into(),
            description: about.into(),
        });
        assert_eq!(events.last(), Some(&Event::Commands(offered.collect())));
        if !events
            .iter()
            .any(|event| matches!(event, Event::Opened { .. }))
        {
            live.opened();
        }

        live.command(Command::Set {
            key: SettingKey::Model,
            value: Some("mock/refused".into()),
        });
        let events = live.until("SettingRefused", |event| {
            matches!(event, Event::SettingRefused { .. })
        });
        assert!(
            matches!(events.last(), Some(Event::SettingRefused { key: SettingKey::Model, message })
                if message == "이 모델을 쓸 수 없습니다"),
            "{family:?}: {events:?}"
        );
        live.command(Command::Set {
            key: SettingKey::Model,
            value: Some("mock/mock-b".into()),
        });
        live.until("the other model", |event| {
            matches!(event, Event::Reported(settings) if settings.model.as_deref() == Some("mock/mock-b"))
        });
        live.say("hello");
        live.until("the context", |event| {
            matches!(
                event,
                Event::Context {
                    used: Some(120_000),
                    size: Some(258_000)
                }
            )
        });
    }
}
