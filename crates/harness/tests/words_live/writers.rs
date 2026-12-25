//! Two programs that have one conversation open: every fake has to see the second one, however the
//! two were started and before either of them speaks.

use super::programs::{Asked, Terminal, here, overlaps, until};
use super::talks::{HERE, REFUSED, THERE, allow, conversation};
use super::{ALL, Live, Place};
use devbox_harness::adapter::{Conversation, Family};
use serde_json::{Value, json};

/// A place where these two are past conversations of the work folder.
fn with_past(family: Family) -> Place {
    let place = Place::new(family);
    let past = [HERE, THERE].map(|id| {
        json!({"id": id, "folder": place.folder(), "title": "The same",
            "items": [{"user": "before"}, {"answer": "yes"}]})
    });
    place.set_up(json!({"past": past}));
    place
}

/// What the tool wrote down under this name. Nothing is there before it has started.
fn noted(place: &Place, name: &str) -> Vec<Value> {
    let record = place.record();
    record
        .iter()
        .filter(|line| !line[name].is_null())
        .map(|line| line[name].clone())
        .collect()
}

/// How often a second program was seen: Codex refuses it, the others say so.
fn met(place: &Place, id: &str) -> usize {
    match place.family {
        Family::Codex => noted(place, "refused").len(),
        _ => overlaps(place, id),
    }
}

#[test]
fn two_silent_programs_on_a_past_talk_are_seen() {
    for family in ALL {
        // Devbox and a terminal. The file it names is not called as the terminal would call it.
        let place = with_past(family);
        let talk = conversation(&place, HERE);
        let id = talk.id.replace(&format!("/{HERE}"), &format!("/1_{HERE}"));
        let mut live = Live::open(&place, "f-1", Some(Conversation { id, ..talk }));
        live.opened();
        let beside = Terminal::open(&place, HERE);
        until(&format!("{family:?} beside"), || met(&place, HERE) == 1);
        drop((beside, live));

        // Two terminals.
        let place = with_past(family);
        let both = [THERE, THERE].map(|id| Terminal::open(&place, id));
        until(&format!("{family:?} twice"), || met(&place, THERE) == 1);
        let well = both.map(|terminal| terminal.end("").0);
        let refused = usize::from(family == Family::Codex);
        let ended = well.iter().filter(|well| **well).count();
        assert_eq!(ended, 2 - refused, "{family:?}");
        // Also one that was given nothing says how it was started.
        assert_eq!(noted(&place, "terminal").len(), 2, "{family:?}");
    }
}

#[test]
fn codex_holds_every_thread_it_has_open() {
    let place = with_past(Family::Codex);
    let mut server = Asked::open(&place);
    for id in [HERE, THERE] {
        let answer = server.ask("thread/resume", &json!({"threadId": id})).0;
        assert_eq!(answer["result"]["thread"]["id"], id, "{answer}");
    }
    for id in [HERE, THERE] {
        let (well, said) = Terminal::open(&place, id).end("");
        assert!(!well && said.contains(REFUSED), "{id}: {said}");
    }
}

#[test]
fn a_talk_that_was_only_read_can_be_closed() {
    let place = with_past(Family::OpenCode);
    let mut asked = Asked::open(&place);
    let load = json!({"sessionId": HERE, "cwd": place.folder(), "mcpServers": []});
    let close = json!({"sessionId": HERE});
    asked.ask("session/load", &load);
    let answer = asked.ask("session/close", &close).0;
    assert_eq!(answer["result"], json!({}), "{answer}");
    // It goes on, and lets go of what it has written to.
    asked.ask("session/load", &load);
    let text = json!([{"type": "text", "text": "hello"}]);
    asked.ask(
        "session/prompt",
        &json!({"sessionId": HERE, "prompt": text}),
    );
    asked.ask("session/close", &close);
    let mut terminal = Terminal::open(&place, HERE);
    assert_eq!(terminal.say("alone").as_deref(), Some("echo: alone"));
    assert_eq!(overlaps(&place, HERE), 0);
}

#[test]
fn opencode_keeps_what_both_write_and_antigravity_one_side() {
    for family in [Family::OpenCode, Family::Antigravity] {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        let id = live.opened().0;
        live.say("run: echo hi");
        let request = live.card().1;
        // Into the turn, and between two.
        let mut terminal = Terminal::open(&place, &id);
        terminal.say("one");
        allow(&mut live, request);
        live.turn();
        terminal.say("two");
        live.say("after");
        live.turn();
        let mut said = Asked::open(&place).said(&id, &place.folder());
        said.retain(|text| !text.is_empty());
        let mut wanted = vec!["run: echo hi", "echo: run: echo hi"];
        if family == Family::OpenCode {
            wanted.extend(["one", "echo: one", "two", "echo: two"]);
        }
        wanted.extend(["after", "echo: after"]);
        assert_eq!(said, wanted, "{family:?}");
    }
}

#[test]
fn nothing_of_a_command_outlives_an_acp_tool() {
    const MANY: usize = 60;
    for family in [Family::OpenCode, Family::Antigravity] {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        live.say(&format!(
            "run: for i in $(seq {MANY}); do sleep 60 & done; wait"
        ));
        let request = live.card().1;
        allow(&mut live, request);
        until("its commands", || here(&place.folder()) > MANY);
        drop(live);
        assert_eq!(here(&place.folder()), 0, "{family:?}");
    }
}

/// Devbox starts it with the same words, so only a screen or the first line tells them apart.
#[test]
fn the_synthetic_tool_knows_a_terminal_at_once() {
    let place = with_past(Family::Synthetic);
    let mut terminal = Terminal::on_a_screen(&place, HERE);
    until("its record", || noted(&place, "terminal").len() == 1);
    // The screen shows what is typed as well.
    assert_eq!(terminal.say("exit").as_deref(), Some("exit"));
    // Without a screen it is known at the end of the input.
    let (well, said) = Terminal::open(&place, "unknown").end("");
    assert!(!well && said.contains("unknown"), "{said}");
}
