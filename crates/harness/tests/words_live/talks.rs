//! What past conversations and pictures need of every fake: a file changed without asking,
//! conversations that were there before, the same conversation in the terminal, and one program at
//! a time on it.

use super::programs::{Asked, Left, Terminal, overlaps};
use super::{ALL, Live, Place};
use crate::common;
use devbox_harness::adapter::rpc::Record;
use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The tools that list their conversations and tell what was said in one.
const LISTS: [Family; 3] = [Family::Codex, Family::OpenCode, Family::Antigravity];
const HERE: &str = "01a0c3f2-0000-7000-8000-00000000000a";
const THERE: &str = "01a0c3f2-0000-7000-8000-00000000000b";
const REFUSED: &str = "already has an active writer";
/// The bytes of a picture, the same in base64, and what a tool tells of it.
const PICTURES: [(&[u8], &str, &str); 2] = [
    (b"one", "b25l", "그림 1: 3 7692c3ad3540"),
    (b"second", "c2Vjb25k", "그림 2: 6 16367aacb67a"),
];

/// Puts the pictures into the line of an instruction, in the form the tool takes them in.
fn illustrate(family: Family, home: &Path, line: &mut Value) {
    let add = |list: &mut Value, block: &dyn Fn(usize, &str) -> Value| {
        let list = list.as_array_mut().expect("a list");
        list.extend((0..).zip(PICTURES).map(|(at, one)| block(at, one.1)));
    };
    let plain =
        |_: usize, data: &str| json!({"type": "image", "mimeType": "image/png", "data": data});
    match family {
        Family::Codex if line["method"] == "turn/start" => {
            add(&mut line["params"]["input"], &|at, _| {
                let path = home.join(format!("{at}.png"));
                std::fs::write(&path, PICTURES[at].0).expect("a picture");
                json!({"type": "localImage", "path": path})
            });
        }
        Family::Claude if line["type"] == "user" => {
            add(&mut line["message"]["content"], &|_, data| {
                let source = json!({"type": "base64", "media_type": "image/png", "data": data});
                json!({"type": "image", "source": source})
            });
        }
        Family::OpenCode | Family::Antigravity if line["method"] == "session/prompt" => {
            add(&mut line["params"]["prompt"], &plain);
        }
        Family::Pi | Family::Omp if line["type"] == "prompt" => {
            line["images"] = json!([]);
            add(&mut line["images"], &plain);
        }
        _ => {}
    }
}

/// The only file among the changed ones.
fn changed(events: &[Event]) -> ChatFile {
    let files = events.iter().rev().find_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Files { files, .. } => Some(files.clone()),
            _ => None,
        },
        _ => None,
    });
    let [file] = <[ChatFile; 1]>::try_from(files.expect("files")).expect("one file");
    file
}

#[test]
fn every_tool_answers_images_and_edit_alike() {
    for family in ALL {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        let answered = |live: &mut Live| {
            live.say("images");
            let said = common(&live.turn());
            assert_eq!(
                said[1..],
                ["answer echo: images", "Completed"],
                "{family:?}"
            );
            said[0].clone()
        };
        assert_eq!(answered(&mut live), "answer 그림 없음", "{family:?}");
        let home = place.home.path().to_path_buf();
        live.change = Some(Box::new(move |line| illustrate(family, &home, line)));
        let told = match family {
            // It takes none.
            Family::Synthetic => "그림 없음".into(),
            _ => PICTURES.map(|(_, _, told)| told).join("\n"),
        };
        assert_eq!(answered(&mut live), format!("answer {told}"), "{family:?}");
        live.change = None;

        let folder = place.folder();
        std::fs::create_dir(folder.join("sub")).expect("a folder");
        for (name, before, after) in [
            ("a.txt", Some("one\ntwo\n"), "one\ntwo\nedited\n"),
            ("b.txt", Some("one\ntwo"), "one\ntwo\nedited\n"),
            ("sub/c.txt", None, "edited\n"),
        ] {
            let path = folder.join(name);
            if let Some(before) = before {
                std::fs::write(&path, before).expect("a file");
            }
            live.say(&format!("edit: {name}"));
            let events = live.turn();
            let echo = format!("answer echo: edit: {name}");
            // Nobody is asked.
            let wanted = ["files Some(Done)", &echo, "Completed"];
            assert_eq!(common(&events), wanted, "{family:?}");
            assert_eq!(std::fs::read_to_string(&path).expect("the file"), after);
            let file = changed(&events);
            assert_eq!(folder.join(&file.path), path, "{family:?}");
            assert!(
                file.diff.lines().any(|line| line == "+edited"),
                "{family:?} {name}: {file:?}"
            );
            let change = match before {
                Some(_) => ChatFileChange::Edit,
                // Its call does not tell whether the file was there.
                None if family == Family::Pi => ChatFileChange::Write,
                None => ChatFileChange::Add,
            };
            assert_eq!(file.change, change, "{family:?} {name}");
        }
    }
}

/// What Devbox keeps of a conversation that it goes on with.
fn conversation(place: &Place, id: &str) -> Conversation {
    let folder = place.folder();
    let name = match place.family {
        Family::Pi => format!("{id}.jsonl"),
        _ => {
            let folder = folder.to_string_lossy().replace('/', "-");
            format!("{folder}/1_{id}.jsonl")
        }
    };
    let id = match place.family {
        Family::Pi | Family::Omp => serde_json::to_string(&Record {
            id: id.into(),
            file: place.home.path().join("sessions").join(name),
            folder,
        })
        .expect("a record"),
        _ => id.into(),
    };
    Conversation { id, used: true }
}

/// The file with what was said in a conversation. The synthetic tool keeps none.
fn history(place: &Place, id: &str) -> PathBuf {
    let home = place.home.path();
    match place.family {
        Family::Codex => home.join(format!("fake-threads/{id}.json")),
        Family::Claude => {
            let folder = place.folder().to_string_lossy().into_owned();
            let folder = folder.replace(|of: char| !of.is_ascii_alphanumeric(), "-");
            home.join(format!("projects/{folder}/{id}.jsonl"))
        }
        Family::OpenCode | Family::Antigravity => home.join("conversations.json"),
        Family::Pi | Family::Omp => {
            let record = conversation(place, id).id;
            serde_json::from_str::<Record>(&record)
                .expect("a record")
                .file
        }
        _ => unreachable!("it has no history"),
    }
}

fn kept(place: &Place, id: &str) -> String {
    std::fs::read_to_string(history(place, id)).expect("the history")
}

/// The ID the tool itself knows it by.
fn own_id(family: Family, conversation: &str) -> String {
    match family {
        Family::Pi | Family::Omp => {
            serde_json::from_str::<Record>(conversation)
                .expect("a record")
                .id
        }
        _ => conversation.into(),
    }
}

#[test]
fn a_past_talk_is_listed_only_for_its_folder() {
    for family in ALL {
        let place = Place::new(family);
        let other = tempfile::tempdir().expect("another folder");
        let other = other.path().canonicalize().expect("another folder");
        let past = |id: &str, folder: &Path| {
            json!({"id": id, "folder": folder, "title": "The same",
                "items": [{"user": "before"}, {"answer": "yes"}]})
        };
        let folder = place.folder();
        place.set_up(json!({"past": [past(HERE, &folder), past(THERE, &other)]}));
        let lists = LISTS.contains(&family);
        if lists {
            let mut asked = Asked::open(&place);
            for (folder, id) in [(&folder, HERE), (&other, THERE)] {
                let listed = asked.listed(folder);
                assert_eq!(listed, [(id.into(), "The same".into())], "{family:?}");
                assert_eq!(asked.said(id, folder), ["before", "yes"], "{family:?}");
            }
        }
        if family != Family::Synthetic {
            // Neither the list nor the reading has made it one of the tool's own.
            assert!(!history(&place, HERE).exists(), "{family:?}");
        }

        let mut live = Live::open(&place, "f-1", Some(conversation(&place, HERE)));
        let (id, replaced) = live.opened();
        let opened = (&*own_id(family, &id), replaced);
        assert_eq!(opened, (HERE, false), "{family:?}");
        live.say("and now");
        let said = common(&live.turn());
        assert_eq!(said[0], "answer echo: and now", "{family:?}");
        drop(live);
        let all = ["before", "yes", "and now", "echo: and now"];
        if lists {
            let said = Asked::open(&place).said(HERE, &folder);
            assert_eq!(said, all, "{family:?}");
        } else if family != Family::Synthetic {
            let kept = kept(&place, HERE);
            let said = |text: &str| kept.contains(&format!(r#""text": "{text}""#));
            assert!(all.iter().all(|text| said(text)), "{family:?}: {kept}");
        }

        // Without a list it is there for whoever knows its ID, in its own folder.
        if matches!(family, Family::Claude | Family::Omp | Family::Synthetic) {
            let mut terminal = Terminal::open(&place, THERE);
            assert_eq!(terminal.say("hello"), None, "{family:?}");
            let (well, said) = terminal.end("");
            assert!(!well && said.contains(THERE), "{family:?}: {said}");
        }
    }
}

#[test]
fn two_programs_on_one_talk_are_seen() {
    for family in ALL {
        let place = Place::new(family);
        let say = |live: &mut Live, text: &str| {
            live.say(text);
            assert_eq!(
                common(&live.turn())[0],
                format!("answer echo: {text}"),
                "{family:?}"
            );
        };
        let mut live = Live::open(&place, "f-1", None);
        let talk = Conversation {
            id: live.opened().0,
            used: true,
        };
        let id = own_id(family, &talk.id);
        say(&mut live, "first");
        drop(live);

        // One after the other.
        for (line, how) in [("second", "exit\n"), ("third", "")] {
            let mut terminal = Terminal::open(&place, &id);
            assert_eq!(
                terminal.say(line),
                Some(format!("echo: {line}")),
                "{family:?}"
            );
            assert_eq!(terminal.end(how), (true, String::new()), "{family:?}");
            let record = place.record();
            let given = record
                .iter()
                .rev()
                .find_map(|line| line["terminal"].as_array());
            let given = given.expect("what it was started with");
            assert_eq!(given.last(), Some(&json!(id)), "{family:?}");
        }
        let mut live = Live::open(&place, "f-2", Some(talk.clone()));
        assert_eq!(live.opened(), (talk.id.clone(), false), "{family:?}");
        say(&mut live, "fourth");
        assert_eq!(overlaps(&place, &id), 0, "{family:?}");

        // The terminal beside the conversation.
        let mut terminal = Terminal::open(&place, &id);
        let answer = terminal.say("beside");
        if family == Family::Codex {
            assert_eq!(answer, None);
            let (well, said) = terminal.end("");
            assert!(!well && said.contains(REFUSED), "{said}");
            // Who only sees its screen finds it in the record.
            let record = place.record();
            let refused = record.iter().filter_map(|line| line["refused"].as_str());
            assert_eq!(refused.count(), 1);
        } else {
            assert_eq!(answer.as_deref(), Some("echo: beside"), "{family:?}");
            assert!(terminal.end("exit\n").0, "{family:?}");
        }
        let seen = usize::from(family != Family::Codex);
        assert_eq!(overlaps(&place, &id), seen, "{family:?}");
        say(&mut live, "fifth");
        drop(live);

        // The conversation beside the terminal.
        let mut terminal = Terminal::open(&place, &id);
        assert!(terminal.say("alone").is_some(), "{family:?}");
        assert_eq!(overlaps(&place, &id), seen, "{family:?}");
        let mut live = Live::open(&place, "f-3", Some(talk));
        let opened = live.until("an opening", |event| {
            matches!(event, Event::Opened { .. } | Event::OpenFailed(_))
        });
        let refused = matches!(opened.last(), Some(Event::OpenFailed(OpenFailure::InUse)));
        // omp goes on in another conversation, which is not the one that was asked for.
        let alone = matches!(family, Family::Codex | Family::Omp);
        assert_eq!(refused, alone, "{family:?}: {opened:?}");
        assert_eq!(overlaps(&place, &id), 2 * seen, "{family:?}");
    }
}

/// Three programs one after the other, and a fourth that reads what all of them have written.
#[test]
fn what_was_said_in_the_terminal_is_read_with_the_rest() {
    for family in LISTS {
        let place = Place::new(family);
        let mut talk = None;
        for word in ["run: echo one", "run: echo two"] {
            let mut live = Live::open(&place, "f-1", talk);
            let id = live.opened().0;
            talk = Some(Conversation { id, used: true });
            live.say(word);
            let request = live.card().1;
            allow(&mut live, request);
            live.turn();
        }
        let id = talk.expect("a conversation").id;
        let mut terminal = Terminal::open(&place, &id);
        terminal.say("three");
        terminal.end("exit\n");
        let before = kept(&place, &id);
        let mut asked = Asked::open(&place);
        let mut said = asked.said(&id, &place.folder());
        said.retain(|text| !text.is_empty());
        let wanted = [
            "run: echo one",
            "echo: run: echo one",
            "run: echo two",
            "echo: run: echo two",
            "three",
            "echo: three",
        ];
        assert_eq!(said, wanted, "{family:?}");
        if family != Family::Codex {
            let load = json!({"sessionId": id, "cwd": place.folder(), "mcpServers": []});
            let updates = asked.ask("session/load", &load).1;
            let updates = updates.iter().map(|line| &line["params"]["update"]);
            let calls = updates.filter(|update| update["sessionUpdate"] == "tool_call");
            let calls: Vec<_> = calls.map(|call| call["toolCallId"].to_string()).collect();
            assert!(calls.len() == 2 && calls[0] != calls[1], "{calls:?}");
        }
        // Reading changes nothing.
        assert_eq!(kept(&place, &id), before, "{family:?}");
    }
}

fn allow(live: &mut Live, request: String) {
    let choice = ChatChoice::AllowOnce;
    let answer = ChatAnswer::Choice { choice };
    live.command(Command::Answer { request, answer });
}

#[test]
fn only_antigravity_stops_a_turn_that_another_process_reads() {
    for family in [Family::OpenCode, Family::Antigravity] {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        let (id, _) = live.opened();
        live.say("run: echo hi");
        let (_, request) = live.card();
        let before = kept(&place, &id);
        let load = json!({"sessionId": id, "cwd": place.folder(), "mcpServers": []});
        let (_, replay) = Asked::open(&place).ask("session/load", &load);
        let states: Vec<_> = replay
            .iter()
            .filter_map(|line| line["params"]["update"]["status"].as_str())
            .collect();
        if family == Family::OpenCode {
            assert_eq!(states, ["pending", "in_progress"]);
            assert_eq!(kept(&place, &id), before);
        } else {
            assert_eq!(states, ["failed"]);
            assert_ne!(kept(&place, &id), before);
        }
        // The turn goes on, and what it writes puts it back.
        allow(&mut live, request);
        let end = common(&live.turn());
        assert_eq!(
            end.last().map(String::as_str),
            Some("Completed"),
            "{family:?}"
        );
        let mut reader = Asked::open(&place);
        let (_, replay) = reader.ask("session/load", &load);
        let last = replay
            .iter()
            .rev()
            .find_map(|line| line["params"]["update"]["status"].as_str());
        assert_eq!(last, Some("completed"), "{family:?}");
        // Whoever only reads does not have it. That changes with the first instruction.
        assert_eq!(overlaps(&place, &id), 0, "{family:?}");
        let text = json!([{"type": "text", "text": "hello"}]);
        reader.ask("session/prompt", &json!({"sessionId": id, "prompt": text}));
        assert_eq!(overlaps(&place, &id), 1, "{family:?}");
    }
}

#[test]
fn codex_leaves_its_daemon_behind_the_terminal() {
    let place = Place::new(Family::Codex);
    place.set_up(json!({"linger": true}));
    let mut live = Live::open(&place, "f-1", None);
    let talk = Conversation {
        id: live.opened().0,
        used: true,
    };
    live.say("first");
    live.turn();
    drop(live);
    let mut terminal = Terminal::open(&place, &talk.id);
    terminal.say("second");
    assert!(terminal.end("exit\n").0);
    let record = place.record();
    let left = record.iter().find_map(|line| line["left"].as_array());
    let left = left.expect("the two processes").iter();
    let mut left = Left(left.filter_map(Value::as_u64).collect());
    let commands = left.0.iter().map(|pid| {
        let words = std::fs::read(format!("/proc/{pid}/cmdline")).expect("a process");
        String::from_utf8(words).expect("text").replace('\0', " ")
    });
    assert_eq!(
        commands.collect::<Vec<_>>(),
        [
            "codex app-server --listen unix ",
            "codex app-server daemon pid-up "
        ]
    );
    // The first of them still writes the conversation.
    let mut live = Live::open(&place, "f-2", Some(talk.clone()));
    let refused = |event: &Event| matches!(event, Event::OpenFailed(OpenFailure::InUse));
    live.until("InUse", refused);
    drop(live);
    left.end();
    let mut live = Live::open(&place, "f-3", Some(talk.clone()));
    assert_eq!(live.opened(), (talk.id, false));
}
