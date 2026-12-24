//! A call whose list or object omp shortened to fit a line: what is left out is not on the card.

use super::kept::{allowed_call, ran};
use super::*;

const ITEMS: &str = "…[3 items elided for RPC frame]";

#[test]
fn a_card_with_a_shortened_list_or_object_can_only_be_refused() {
    for (tool, args) in [
        ("mcp__x", json!({"names": ["a", ITEMS]})),
        ("mcp__x", json!({"a": 1, "rpcFrameElidedKeys": 4})),
        ("mcp__x", json!({"in": [{"a": 1, "rpcFrameElidedKeys": 4}]})),
        (
            "task",
            json!({"tasks": [{"agent": "a", "task": "x"}, ITEMS]}),
        ),
        (
            "edit",
            json!({"path": "b", "edits": [{"op": "update"}, ITEMS]}),
        ),
        (
            "bash",
            json!({"command": "ls", "env": {"A": "1", "rpcFrameElidedKeys": 2}}),
        ),
    ] {
        let card = card_of(tool, args.clone());
        assert_eq!(
            (card.complete, &card.answers[..]),
            (false, &[Refuse][..]),
            "{args}"
        );
        assert!(shown(&card).3.contains(UNTOLD), "{args}");
    }
    // The model may write about such a line.
    let card = card_of(
        "bash",
        json!({"command": "grep '\"rpcFrameElidedKeys\":' a"}),
    );
    assert_eq!((card.complete, &card.answers[..]), (true, &ALL[..]));
}

#[test]
fn a_request_that_was_shortened_itself_can_only_be_refused() {
    let whole = select("u", "c", "Allow tool: bash", &options("bash"));
    let mut fewer_keys = whole.clone();
    fewer_keys["rpcFrameElidedKeys"] = 2.into();
    let mut fewer_options = whole;
    fewer_options["options"] = json!(["Approve", ITEMS]);
    for line in [fewer_keys, fewer_options] {
        let mut drive = running();
        begin(&mut drive, "c", "bash", json!({"command": "ls"}));
        let step = fed(&mut drive, line.clone());
        let card = request(&step).1;
        assert_eq!(
            (card.complete, &card.answers[..]),
            (false, &[Refuse][..]),
            "{line}"
        );
    }
}

#[test]
fn an_edit_with_a_part_left_out_is_not_taken_for_one_of_files() {
    for (args, said) in [
        (json!({"path": "b", "edits": [{"op": "update"}]}), false),
        (
            json!({"path": "b", "edits": [{"op": "update"}, ITEMS]}),
            true,
        ),
        (
            json!({"path": "b", "edits": [{"op": "update", "rpcFrameElidedKeys": 1}]}),
            true,
        ),
        (
            json!({"path": "b", "edits": [], "rpcFrameElidedKeys": 1}),
            true,
        ),
    ] {
        let mut drive = allowed_call("edit", json!({"input": "@@:open a\n@@:find\nq"}));
        let expected: &[String] = if said { &[unasked("edit")] } else { &[] };
        assert_eq!(ran(&mut drive, "edit", args.clone()), expected, "{args}");
    }
}
