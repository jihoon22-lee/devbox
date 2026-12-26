//! What a turn is told beside its texts. All lines are made up.

use super::*;

#[test]
fn tokens_are_added_up() {
    let open = Open {
        generation: 1,
        folder: "/w".into(),
        tokens: Some(TokenCount {
            input: 10,
            output: 1,
            cache_read: 0,
            cache_write: 0,
        }),
        ..Open::default()
    };
    let mut talk = open_with(&Plain, open);
    let mut turn = |id: &str, usage: Value| {
        talk.feed(instruct(id, say("hi")));
        let reply = json!({"stopReason": "end_turn", "usage": usage});
        let events = talk.reply(reply).events;
        let told = events.into_iter();
        let mut told = told.filter(|event| matches!(event, Event::Tokens(_)));
        told.next().expect("tokens")
    };
    let usage = json!({
        "inputTokens": 601,
        "outputTokens": 20,
        "cachedReadTokens": 400,
        "totalTokens": 1021,
    });
    assert_eq!(turn("i1", usage), tokens(1011, 21, 400, 0));
    // Without a total, the output is what was answered and thought.
    let usage = json!({
        "inputTokens": 1,
        "outputTokens": 2,
        "thoughtTokens": 3,
        "cachedWriteTokens": 4,
    });
    assert_eq!(turn("i2", usage), tokens(1016, 26, 400, 4));
    // A total below the input takes nothing away.
    let usage = json!({"inputTokens": 5, "totalTokens": 1});
    assert_eq!(turn("i3", usage), tokens(1021, 26, 400, 4));
}

#[test]
fn the_wait_for_another_try_is_one_notice() {
    let retry = |told: Value| json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/retry": told}});
    let wait = |text| {
        notice(
            "g1-t1/retry",
            true,
            NoticeLevel::Info,
            NoticeCode::Retrying,
            text,
        )
    };
    let mut talk = asked(&OpenCode);
    let one = retry(json!({"error": {"message": "one"}}));
    assert_eq!(update(&mut talk, one), [accepted("i1"), wait("one")]);
    let two = retry(json!({"error": {"message": "two"}}));
    assert_eq!(update(&mut talk, two.clone()), [wait("two")]);
    // A title says nothing of a try.
    let title = json!({"sessionUpdate": "session_info_update", "title": "t"});
    assert_eq!(update(&mut talk, title), []);
    assert_eq!(
        update(&mut talk, retry(json!(null))),
        [closed("g1-t1/retry")]
    );
    assert_eq!(update(&mut talk, retry(json!(null))), []);
    // Still open at the end.
    update(&mut talk, two.clone());
    assert_eq!(
        talk.reply(json!({"stopReason": "end_turn"})).events,
        [closed("g1-t1/retry"), ended("g1-t1", TurnEnd::Completed)]
    );
    // Only OpenCode says it so.
    let mut talk = asked(&Antigravity);
    assert_eq!(update(&mut talk, two), []);
}

#[test]
fn a_compaction_inside_a_turn() {
    let compaction = |status: &str, error: Value| json!({"sessionUpdate": "compaction_update", "status": status, "error": error});
    let body = |status| ChatItemBody::Compaction { status };
    let running = |key| item(key, true, body(ItemStatus::Running));
    let over = |status| item("g1-t1/1", false, body(status));
    let unknown = Event::Context {
        used: None,
        size: None,
    };
    let warning = notice(
        "g1-t1/2",
        false,
        NoticeLevel::Warning,
        NoticeCode::Tool,
        "refused",
    );
    let rows = [
        (
            "completed",
            json!(null),
            vec![over(ItemStatus::Done), unknown],
        ),
        (
            "failed",
            json!("refused"),
            vec![over(ItemStatus::Failed), warning.clone()],
        ),
        (
            "cancelled",
            json!({"message": "refused"}),
            vec![over(ItemStatus::Stopped), warning],
        ),
    ];
    for (status, error, expected) in rows {
        let mut talk = asked(&Plain);
        let started = update(&mut talk, compaction("in_progress", json!(null)));
        assert_eq!(started, [accepted("i1"), running("g1-t1/1")]);
        assert_eq!(
            update(&mut talk, compaction("in_progress", json!(null))),
            []
        );
        assert_eq!(update(&mut talk, compaction(status, error)), expected);
    }
    // Still open at the end of the turn.
    for (reply, status) in [
        (
            json!({"result": {"stopReason": "end_turn"}}),
            ItemStatus::Done,
        ),
        (
            json!({"result": {"stopReason": "cancelled"}}),
            ItemStatus::Stopped,
        ),
        (
            json!({"error": {"code": -32603, "message": "no"}}),
            ItemStatus::Failed,
        ),
    ] {
        let mut talk = asked(&Plain);
        update(&mut talk, compaction("in_progress", json!(null)));
        let mut reply = reply;
        reply["id"] = talk.request()["id"].clone();
        let events = talk.line(&reply).events;
        let left = Event::Closed {
            key: "g1-t1/1".into(),
            status,
        };
        assert_eq!(events[0], left, "{reply}");
    }
}

#[test]
fn the_list_of_commands_decides_about_compacting() {
    let list = |names: &[&str]| {
        let commands: Vec<Value> = names
            .iter()
            .map(|name| json!({"name": name, "description": "d\u{1b}[8m"}))
            .collect();
        json!({"sessionUpdate": "available_commands_update", "availableCommands": commands})
    };
    let commands = |names: &[&str]| {
        let commands = names.iter().map(|name| ChatCommand {
            name: (*name).into(),
            description: "d".into(),
        });
        Event::Commands(commands.collect())
    };
    // `steers` is what the tool says of steering and of its background work.
    let features = |steers, compact| {
        Event::Features(ChatFeatures {
            steer: steers,
            compact,
            slash_text: true,
            stops_subagents: false,
            work: steers,
            images: true,
        })
    };
    let long = "a".repeat(257);
    let mut talk = opened(&Plain);
    assert_eq!(
        update(&mut talk, list(&["review", "a\rb", &long])),
        [commands(&["review"]), features(false, false)]
    );
    assert_eq!(update(&mut talk, list(&[])), [commands(&[])]);
    assert_eq!(
        update(&mut talk, list(&["compact", "review"])),
        [commands(&["review"]), features(false, true)]
    );
    // OpenCode shows what comes after `compact` and nothing without it.
    for (names, shown, compact) in [
        (
            &["init", "compact", "opencode"][..],
            &["opencode"][..],
            true,
        ),
        (&["init", "review"][..], &[][..], false),
    ] {
        let mut talk = opened(&OpenCode);
        let events = update(&mut talk, list(names));
        assert_eq!(events[0], commands(shown), "{names:?}");
        assert_eq!(events.contains(&features(true, false)), !compact);
    }
}
