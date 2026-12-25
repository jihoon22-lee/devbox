//! Every prompt is answered once, however it ends, and a stop has the recorded shape.

use super::fields::kind;
use super::pipe::Pipe;
use super::run::{Folders, about};
use super::{BOTH, Family};
use crate::adapter::acp::replay::{ANTIGRAVITY, OPENCODE};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn is_request(line: &Value) -> bool {
    line["method"] == "session/request_permission"
}

fn is_reply(id: u64) -> impl Fn(&Value) -> bool {
    move |line| line["id"] == id && line.get("method").is_none()
}

/// The reply a prompt gets when nothing was counted for it.
fn stopped(family: Family) -> Value {
    match family {
        Family::OpenCode => json!({"stopReason": "cancelled", "_meta": {}}),
        _ => json!({"stopReason": "cancelled"}),
    }
}

/// `ag:06-cancel-at-once:11`~17: the cancel comes before anything was done for the prompt.
#[test]
fn a_cancel_right_behind_a_prompt_is_heard() {
    for family in BOTH {
        let folders = Folders::new(family);
        let mut pipe = Pipe::open(&folders);
        for id in 1..=40 {
            let sent = [pipe.prompt(id, "slow: 30"), pipe.cancel()];
            pipe.send(&sent);
            pipe.until(is_reply(id));
        }
        pipe.reply_to("again");
        for id in 1..=40 {
            assert_eq!(pipe.replies(id), ["cancelled"], "{family:?} {id}");
        }
    }
}

/// `oc:11-selfrun-prompt-then-cancel`: alone, a run of the tool does not hear a cancel. With a
/// prompt behind it both end, and nothing more is heard of the run.
#[test]
fn a_cancel_reaches_the_prompt_behind_a_run_of_the_tool() {
    let folders = Folders::new(Family::OpenCode);
    let mut pipe = Pipe::open(&folders);
    pipe.reply_to("later: 0 slow: 30");
    pipe.until_text("tick0 ");
    pipe.send(&[pipe.cancel()]);
    pipe.until_text("tick2 ");
    pipe.send(&[pipe.prompt(1, "mine")]);
    // Not recorded: whom a steering reaches that comes while the prompt waits.
    let steered = pipe.ask(
        "_session/steering",
        json!({"prompt": [{"type": "text", "text": "S"}]}),
    );
    assert_eq!(steered["result"]["outcome"], "promptRequired");
    pipe.send(&[pipe.cancel()]);
    let ended = pipe.until(is_reply(1));
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0]["result"], stopped(Family::OpenCode));
    let from = pipe.out.len();
    pipe.reply_to("again");
    let told = pipe.out[from..].iter();
    let texts: Vec<&Value> = told
        .map(|line| &line["params"]["update"]["content"]["text"])
        .filter(|text| text.is_string())
        .collect();
    assert_eq!(texts, ["echo: again"]);
    assert_eq!(pipe.replies(1), ["cancelled"]);
}

/// Not recorded. A prompt that is never answered would leave its turn open.
#[test]
fn closing_answers_the_prompt_behind_a_run_of_the_tool() {
    let folders = Folders::new(Family::OpenCode);
    let mut pipe = Pipe::open(&folders);
    pipe.reply_to("later: 0 slow: 30");
    pipe.until_text("tick0 ");
    pipe.send(&[pipe.prompt(1, "mine")]);
    let closed = pipe.ask("session/close", json!({}));
    assert_eq!(closed["result"], json!({}));
    assert_eq!(pipe.replies(1), ["cancelled"]);
}

/// `ag:06-cancel:52`~67 with one prompt more: each is answered when the next comes, the last by
/// what ends the turn.
#[test]
fn each_of_several_prompts_is_answered_once() {
    type End = fn(&mut Pipe);
    let ends: [(End, &str); 3] = [
        (|pipe| pipe.send(&[pipe.cancel()]), "cancelled"),
        (|pipe| drop(pipe.close_input()), "error"),
        (|pipe| drop(pipe.terminate()), "error"),
    ];
    for first in ["slow: 30", "later: 0 slow: 30"] {
        for (stop, end) in ends {
            let folders = Folders::new(Family::Antigravity);
            let mut pipe = Pipe::open(&folders);
            // In a turn of the user, and in one that the tool started by itself.
            pipe.send(&[pipe.prompt(1, first)]);
            pipe.until(|line| {
                let text = line["params"]["update"]["content"]["text"].as_str();
                text.is_some_and(|text| text.trim() == "tick0")
            });
            pipe.send(&[pipe.prompt(2, "two"), pipe.prompt(3, "three")]);
            pipe.until(is_reply(2));
            stop(&mut pipe);
            if end == "cancelled" {
                pipe.until(is_reply(3));
                pipe.reply_to("again");
            }
            let replies = [1, 2, 3].map(|id| pipe.replies(id));
            assert_eq!(replies, [["end_turn"], ["end_turn"], [end]], "{first}");
        }
    }
}

/// `ag:11-daemon-selfrun-prompt:28` with one prompt more, and nothing that stops it.
#[test]
fn prompts_in_a_run_of_the_tool_are_answered_once() {
    let folders = Folders::new(Family::Antigravity);
    let mut pipe = Pipe::open(&folders);
    pipe.reply_to("later: 0 slow: 0.5");
    pipe.until_text("\n\ntick0 ");
    pipe.send(&[pipe.prompt(1, "one"), pipe.prompt(2, "two")]);
    let last = pipe.until(is_reply(2));
    assert_eq!(pipe.replies(1), ["end_turn"]);
    assert_eq!(pipe.replies(2), ["end_turn"]);
    let texts = last
        .iter()
        .filter_map(|line| line["params"]["update"]["content"]["text"].as_str());
    let said = texts.collect::<String>();
    assert!(said.ends_with("echo: one\n\necho: two"), "{said}");
}

/// What the tool answered a cancel with in the trace, up to the reply to the prompt.
fn recorded_stop(family: Family, cancel: usize) -> Vec<String> {
    let traced = match family {
        Family::OpenCode => &OPENCODE,
        _ => &ANTIGRAVITY,
    };
    let lines = traced.lines("06-cancel");
    let of = |dir: &'static str| lines.iter().filter(move |line| line["dir"] == dir);
    let asked: Vec<Value> = of("out").map(|line| line["msg"].clone()).collect();
    let is_cancel = |line: &Value| line["msg"]["method"] == "session/cancel";
    let cancels = lines.iter().enumerate().filter(|(_, line)| is_cancel(line));
    let (at, _) = cancels.into_iter().nth(cancel).expect("a cancel");
    let mut kinds = Vec::new();
    for line in &lines[at + 1..] {
        kinds.push(kind(&about(&line["msg"], &asked), &line["msg"]));
        if line["msg"]["result"]["stopReason"].is_string() {
            break;
        }
    }
    kinds
}

/// The cancels of `06-cancel` for both tools: during output, during a command and at a request.
#[test]
fn a_cancel_has_the_recorded_order() {
    for family in BOTH {
        let folders = Folders::new(family);
        let mut pipe = Pipe::open(&folders);
        let stop = |pipe: &mut Pipe, id: u64| {
            pipe.send(&[pipe.cancel()]);
            let told = pipe.until(is_reply(id));
            pipe.kinds(&told)
        };

        pipe.send(&[pipe.prompt(1, "slow: 30")]);
        pipe.until_text("tick0 ");
        assert_eq!(stop(&mut pipe, 1), recorded_stop(family, 0));

        pipe.send(&[pipe.prompt(2, "run: sleep 60")]);
        let request = pipe.until(is_request).pop().expect("a request");
        let choice = match family {
            Family::OpenCode => "once",
            _ => "allow",
        };
        let choice = json!({"outcome": {"outcome": "selected", "optionId": choice}});
        pipe.send(&[json!({"jsonrpc": "2.0", "id": request["id"], "result": choice})]);
        folders.wait_for("sleep");
        pipe.until(|line| line["params"]["update"]["status"] == "in_progress");
        assert_eq!(stop(&mut pipe, 2), recorded_stop(family, 1));

        pipe.send(&[pipe.prompt(3, "run: sleep 60")]);
        pipe.until(is_request);
        assert_eq!(stop(&mut pipe, 3), recorded_stop(family, 2));
        assert_eq!(folders.processes_left(1).len(), 1, "only the fake");
    }
}

/// `oc:09-compaction-busy:17`~19 and `ag:09-compaction:35`~37.
#[test]
fn a_compaction_can_be_cancelled() {
    for family in BOTH {
        let folders = Folders::new(family);
        let mut pipe = Pipe::open(&folders);
        pipe.send(&[pipe.prompt(1, "/compact")]);
        let limit = Instant::now() + Duration::from_secs(10);
        while !folders.texts().contains(&"/compact".to_owned()) {
            assert!(Instant::now() < limit, "nothing began");
            std::thread::sleep(Duration::from_millis(5));
        }
        pipe.send(&[pipe.cancel()]);
        let ended = pipe.until(is_reply(1)).pop().expect("a reply");
        assert_eq!(ended["result"], stopped(family));
    }
}

/// `oc:11-sigterm-during-command:11`~12, and the same during output. The end of the input is not
/// answered.
#[test]
fn opencode_answers_a_prompt_that_sigterm_meets() {
    let folders = Folders::new(Family::OpenCode);
    let mut pipe = Pipe::open(&folders);
    pipe.send(&[pipe.prompt(1, "slow: 30")]);
    pipe.until_text("tick0 ");
    let (told, code) = pipe.terminate();
    assert_eq!(
        told.last().expect("a reply")["result"],
        stopped(Family::OpenCode)
    );
    assert_eq!(code, Some(143));

    let mut pipe = Pipe::open(&folders);
    pipe.send(&[pipe.prompt(1, "slow: 30")]);
    pipe.until_text("tick0 ");
    let (_, code) = pipe.close_input();
    assert_eq!(pipe.replies(1), [""; 0]);
    assert_eq!(code, Some(0));
}
