//! Check the emitted model, including a save and reload between updates.

use super::*;

fn view(talk: &mut super::super::open_tests::Talk, line: Value) -> Value {
    serde_json::to_value(body(&update(talk, line))).expect("serialize")
}

#[test]
fn explicit_progress_is_preserved_in_order_and_replaced_as_a_whole() {
    let mut talk = asked(&Plain);
    let entries = json!([
        {"content":"one", "status":"completed"},
        {"content":"two", "status":"in_progress"},
        {"content":"one", "status":"pending"},
    ]);
    let plan = json!({"sessionUpdate":"plan", "entries":entries});
    assert_eq!(
        view(&mut talk, plan),
        json!({
            "kind":"plan", "text":"[x] one\n[~] two\n[ ] one",
            "steps":[
                {"text":"one","status":"completed"},
                {"text":"two","status":"inProgress"},
                {"text":"one","status":"pending"}
            ]
        })
    );
    let update =
        json!({"sessionUpdate":"plan", "entries":[{"content":"one","status":"completed"}]});
    assert_eq!(
        view(&mut talk, update)["steps"],
        json!([{"text":"one","status":"completed"}])
    );
}

#[test]
fn an_explicit_empty_plan_clears_progress_but_losing_all_entries_does_not() {
    let mut talk = asked(&Plain);
    let valid = json!({"sessionUpdate":"plan","entries":[{"content":"a","status":"pending"}]});
    assert!(view(&mut talk, valid).get("steps").is_some());
    let lost = json!({"sessionUpdate":"plan","entries":[{"status":"completed"}]});
    assert_eq!(view(&mut talk, lost), json!({"kind":"plan","text":""}));
    let cleared = json!({"sessionUpdate":"plan","entries":[]});
    assert_eq!(
        view(&mut talk, cleared),
        json!({"kind":"plan","text":"","steps":[]})
    );
    let mut talk = asked(&Antigravity);
    let proposed = call("1", "update_steps", json!({"steps":[]}));
    assert_eq!(view(&mut talk, proposed), json!({"kind":"plan","text":""}));
    assert_eq!(
        view(&mut talk, then("1", "completed", json!({}))),
        json!({"kind":"plan","text":"","steps":[]})
    );
}

#[test]
fn a_tool_call_only_confirms_steps_when_it_succeeds() {
    let cases: [(&dyn Part, &str, Value); 2] = [
        (
            &OpenCode,
            "todowrite",
            json!({"todos":[{"content":"one","status":"in_progress"}]}),
        ),
        (
            &Antigravity,
            "update_steps",
            json!({"steps":[{"title":"one","status":"in_progress"}]}),
        ),
    ];
    for (part, name, input) in cases {
        let mut talk = asked(part);
        let proposed = view(&mut talk, call("1", name, input.clone()));
        assert_eq!(proposed, json!({"kind":"plan","text":"[~] one"}));
        let accepted = view(&mut talk, then("1", "completed", json!({})));
        assert_eq!(
            accepted["steps"],
            json!([{"text":"one","status":"inProgress"}])
        );
        view(&mut talk, call("2", name, input));
        assert_eq!(
            view(&mut talk, then("2", "failed", json!({})))["kind"],
            "tool"
        );
    }
}

#[test]
fn the_parent_keeps_its_own_plan_when_a_child_reports_progress() {
    let mut talk = asked(&OpenCode);
    update(
        &mut talk,
        json!({
            "sessionUpdate":"subagent_update","sessionId":"child","title":"Worker",
            "state":{"state":"running"}
        }),
    );
    let mut child = call(
        "1",
        "todowrite",
        json!({"todos":[{"content":"one","status":"completed"}]}),
    );
    child["status"] = json!("completed");
    let step = talk.line(&json!({
        "method":"session/update","params":{"sessionId":"child","update":child}
    }));
    assert_eq!(body(&step.events), plan("[x] one"));
}

#[test]
fn explicit_failure_and_skip_use_the_original_labels_even_when_multiline() {
    let mut talk = asked(&Plain);
    let plan = json!({"sessionUpdate":"plan", "entries":[
        {"content":"step\n\tone", "status":"failed"},
        {"content":"step two", "status":"skipped"}
    ]});
    assert_eq!(
        view(&mut talk, plan),
        json!({
            "kind":"plan","text":"[ ] step\n\tone\n[ ] step two",
            "steps":[{"text":"step\n\tone","status":"failed"},{"text":"step two","status":"skipped"}]
        })
    );
}

#[test]
fn a_partial_or_ambiguous_plan_is_only_text() {
    for bad in [
        json!({"content":"z","status":"unspecified"}),
        json!({"content":"z"}),
        json!({"status":"pending"}),
        json!({"content":" ","status":"completed"}),
        json!({"content":"a".repeat(1025),"status":"completed"}),
        json!({"content":"글".repeat(342),"status":"completed"}),
        json!({"content":"\u{1b}]hidden","status":"completed"}),
    ] {
        let mut talk = asked(&Plain);
        let plan = json!({"sessionUpdate":"plan","entries":[
            {"content":"one","status":"completed"},bad,{"content":"two","status":"pending"}
        ]});
        let shown = view(&mut talk, plan);
        assert!(shown["text"].as_str().expect("text").starts_with("[x] one"));
        assert!(!shown.to_string().contains("hidden"));
        assert!(shown.get("steps").is_none(), "{shown}");
    }
}

#[test]
fn progress_bounds_keep_the_previous_text_format() {
    for (n, bytes, structured) in [
        (64, 512, true),
        (64, 513, false),
        (65, 1, false),
        (1, 1024, true),
    ] {
        let mut talk = asked(&Plain);
        let entry = json!({"content":"a".repeat(bytes),"status":"pending"});
        let plan = json!({"sessionUpdate":"plan","entries":vec![entry;n]});
        let shown = view(&mut talk, plan);
        assert_eq!(shown.get("steps").is_some(), structured, "{n} {bytes}");
        assert_eq!(
            shown["text"],
            vec![format!("[ ] {}", "a".repeat(bytes)); n].join("\n")
        );
    }
}
