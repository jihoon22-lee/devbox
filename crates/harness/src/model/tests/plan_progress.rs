use super::*;

fn bounded(raw: Value) -> ChatItemBody {
    let mut item: ChatItemBody = serde_json::from_value(raw).expect("readable plan");
    item.bound();
    item
}

#[test]
fn the_old_wire_shape_and_plain_text_remain_plain() {
    let legacy = json!({"kind":"plan","text":"[x] one"});
    wire(bounded(legacy.clone()), legacy.clone());
    let mut proposed = legacy.clone();
    proposed["steps"] = json!([{"text":"one", "status":"completed"}]);
    let mut item = bounded(proposed.clone());
    wire(item.clone(), proposed);
    assert!(item.append(" and two"));
    wire(item, json!({"kind":"plan","text":"[x] one and two"}));
}

#[test]
fn only_an_explicit_empty_list_survives_as_a_reset() {
    let original = json!({"kind":"plan","text":""});
    wire(bounded(original.clone()), original);
    let reset = json!({"kind":"plan","text":"","steps":[]});
    wire(bounded(reset.clone()), reset);
    let malformed = json!({"kind":"plan","text":"","steps":[{"text":"a","status":"future"}]});
    wire(bounded(malformed), json!({"kind":"plan","text":""}));
    wire(
        bounded(json!({"kind":"plan","text":"plain","steps":[]})),
        json!({"kind":"plan","text":"plain"}),
    );
}

#[test]
fn failure_or_interruption_removes_progress_but_keeps_the_original_text() {
    for status in [ItemStatus::Failed, ItemStatus::Refused, ItemStatus::Stopped] {
        let mut item = bounded(json!({
            "kind":"plan","text":"[~] one","steps":[{"text":"one","status":"inProgress"}]
        }));
        assert!(item.append(""));
        assert!(
            serde_json::to_value(&item)
                .expect("serialize")
                .get("steps")
                .is_some()
        );
        item.end(status);
        wire(item, json!({"kind":"plan","text":"[~] one"}));
    }
}

#[test]
fn unrecognized_or_lost_progress_preserves_readable_text() {
    let text = "[x] one";
    for steps in [
        json!([{"text":"one", "status":"future"}]),
        json!([{"text":"two", "status":"completed"}]),
        json!([{"text":"one", "status":"pending"}]),
        json!([{"text":"one", "status":"completed"}, null]),
        json!([{"text":"one\rhidden", "status":"completed"}]),
        json!(null),
    ] {
        let item = bounded(json!({"kind":"plan","text":text,"steps":steps}));
        wire(item, json!({"kind":"plan","text":text}));
    }
}
