use super::*;
use serde_json::{Value, json};
mod remote;

fn card(endpoint: &str, binding: &str) -> Value {
    json!({
      "name":"Fixture","description":"Test service","version":"1",
      "supportedInterfaces":[{"url":endpoint,"protocolBinding":binding,"protocolVersion":"1.0"}],
      "defaultInputModes":["text/plain"],"defaultOutputModes":["text/plain","application/json"],
      "capabilities":{"streaming":true},
      "skills":[{"id":"writer","name":"Writer","description":"Text generation","tags":["write"]}]
    })
}

fn ez_card(endpoint: &str) -> Value {
    let mut card = card(endpoint, "JSONRPC");
    card["name"] = json!("ez-code · demo");
    card["description"] = json!("Project sessions");
    card["capabilities"] =
        json!({"streaming":false,"pushNotifications":false,"extendedAgentCard":false});
    card["skills"] = json!([{"id":"session-status","name":"Session status","description":"Status","tags":["sessions","status","read-only"]}]);
    card["defaultInputModes"] = json!(["application/json"]);
    card["defaultOutputModes"] = json!(["application/json"]);
    card
}

fn task(state: &str) -> Value {
    json!({"id":"t1","contextId":"c1","status":{"state":state},
        "metadata":{"title":"Example","provider":"fixture"}})
}

fn assistant(text: &str) -> Value {
    json!({"messageId":"answer-1","role":"ROLE_AGENT","parts":[{"text":text}]})
}

fn input() -> ExternalInput {
    ExternalInput {
        message: "user input".into(),
        answers: vec![],
    }
}

#[test]
fn card_requires_the_registered_interface_and_version_and_never_upgrades_read_only_skills() {
    let url = "https://example.invalid/a2a/one";
    let pinned = url::Url::parse(url).expect("endpoint");
    let mut ez = ez_card(url);
    ez["defaultInputModes"] = json!(["text/plain"]);
    let info = inspect(&pinned, &ez).expect("read-only");
    assert!(!info.can_send && !info.can_cancel);
    let info = inspect(&pinned, &card(url, "HTTP+JSON")).expect("binding");
    assert_eq!(info.binding, AgentBinding::HttpJson);
    assert!(info.can_send && info.can_cancel);
    for other in [
        "https://example.invalid/a2a/two",
        "https://example.invalid/a2a/one?a=1",
        "https://another.invalid/a2a/one",
    ] {
        assert!(inspect(&pinned, &card(other, "JSONRPC")).is_err());
    }
    let mut legacy = card(url, "JSONRPC");
    legacy["supportedInterfaces"][0]["protocolVersion"] = json!("0.3");
    assert!(inspect(&pinned, &legacy).is_err());
    let mut unsupported = card(url, "JSONRPC");
    unsupported["skills"][0]["inputModes"] = json!(["image/png"]);
    assert!(!inspect(&pinned, &unsupported).expect("query only").can_send);
}

#[test]
fn input_required_continues_only_its_own_task_without_copying_prior_events() {
    let mut pending = task("TASK_STATE_INPUT_REQUIRED");
    pending["status"]["message"] = assistant("clarify");
    let prior = decode::task(&pending, Some("t1")).expect("question");
    assert_eq!(prior.events[0].text, "clarify");
    assert_eq!(prior.state, ExternalState::InputRequired);
    let outgoing = message(&input(), Some(&prior), "m2").expect("continue");
    assert_eq!(
        outgoing,
        json!({"message":{"role":"ROLE_USER","parts":[{"text":"user input"}],
        "messageId":"m2","taskId":"t1","contextId":"c1"},"configuration":{"returnImmediately":true}})
    );
    let mut wrong = task("TASK_STATE_COMPLETED");
    wrong["contextId"] = json!("elsewhere");
    assert!(decode::sent(&json!({"task":wrong}), Some(&prior)).is_err());
    let done = decode::task(&task("TASK_STATE_COMPLETED"), None).expect("complete");
    assert!(message(&input(), Some(&done), "m3").is_err());
    assert!(decode::sent(&json!({"message":assistant("done"),"task":wrong}), None).is_err());
}

#[test]
fn artifacts_preserve_data_and_text_and_never_follow_urls_or_return_binary_payloads() {
    let mut source = task("TASK_STATE_COMPLETED");
    source["artifacts"] = json!([{"artifactId":"a1","name":"report","parts":[
        {"text":"result\n","mediaType":"text/markdown"},
        {"data":{"messages":[{"version":"1.0"}]},"mediaType":"application/a2ui+json"},
        {"url":"https://example.invalid/private","filename":"remote"},
        {"raw":"cHJpdmF0ZQ==","mediaType":"application/octet-stream"}
    ]}]);
    let got = decode::task(&source, None).expect("artifacts");
    assert_eq!(got.artifacts[0].text, "result\n");
    assert_eq!(got.artifacts[1].mime, "application/a2ui+json");
    assert_eq!(
        serde_json::from_str::<Value>(&got.artifacts[1].text).expect("data"),
        json!({"messages":[{"version":"1.0"}]})
    );
    assert_eq!(got.artifacts[2].text, "https://example.invalid/private");
    assert!(
        !serde_json::to_string(&got)
            .expect("fixture")
            .contains("cHJpdmF0ZQ")
    );
    source["artifacts"][0]["parts"][0]["data"] = json!({});
    assert!(decode::task(&source, None).is_err());
}

#[test]
fn only_an_exact_correlated_rpc_refusal_is_definitive() {
    for (code, expected) in [
        (-32602, ExternalFault::Rejected),
        (-32001, ExternalFault::NotFound),
        (-32603, ExternalFault::Disconnected),
        (-32006, ExternalFault::Disconnected),
        (-32099, ExternalFault::Disconnected),
    ] {
        let mut reply = json!({"jsonrpc":"2.0","id":"1","error":{"code":code,"message":"fixture"}});
        assert_eq!(rpc_result(reply.clone(), "1").err(), Some(expected));
        reply["id"] = json!(1);
        assert_eq!(rpc_result(reply, "1").err(), Some(ExternalFault::Protocol));
    }
    assert!(
        rpc_result(
            json!({"jsonrpc":"2.0","id":"one","result":{},"error":null}),
            "one"
        )
        .is_err()
    );
}

#[test]
fn user_history_is_a_receipt_only_and_foreign_receipts_are_not_evidence() {
    let mut item = task("TASK_STATE_WORKING");
    let user = json!({"messageId":"sent","taskId":"t1","contextId":"c1","role":"ROLE_USER","parts":[
        {"text":"private input"},{"data":{"private":true}}
    ]});
    item["history"] = json!([user]);
    let receipt = decode::task(&item, Some("t1")).expect("history");
    assert_eq!(
        receipt.events,
        vec![ExternalEvent {
            kind: ExternalEventKind::User,
            id: Some("sent".into()),
            name: None,
            text: String::new()
        }]
    );
    assert!(receipt.artifacts.is_empty());
    item["history"][0]["taskId"] = json!("other");
    assert_eq!(
        decode::task(&item, Some("t1")).err(),
        Some(ExternalFault::Protocol)
    );
}

#[test]
fn bounded_multipart_results_never_turn_truncation_into_success() {
    let huge = assistant(&"x".repeat(MAX_SNAPSHOT));
    assert_eq!(
        decode::sent(&json!({"message":huge}), None).err(),
        Some(ExternalFault::TooLarge)
    );
    let mut too_many = task("TASK_STATE_COMPLETED");
    too_many["artifacts"] = json!([{"artifactId":"a","parts":vec![json!({"text":"x"});65]}]);
    assert_eq!(
        decode::task(&too_many, None).err(),
        Some(ExternalFault::TooLarge)
    );
    let mut missing = task("TASK_STATE_COMPLETED");
    missing["status"]["state"] = json!("complete");
    assert!(decode::task(&missing, None).is_err());
    let doubled = task("TASK_STATE_SUBMITTED");
    let mut page =
        json!({"tasks":[doubled,doubled],"pageSize":50,"totalSize":2,"nextPageToken":""});
    assert!(decode::page(&page, None).is_err());
    page["tasks"] = json!([]);
    page["nextPageToken"] = json!("opaque");
    assert!(decode::page(&page, Some("opaque")).is_err());
}

#[test]
fn unspecified_task_state_cannot_be_treated_as_a_success() {
    assert_eq!(
        decode::task(&task("TASK_STATE_UNSPECIFIED"), None)
            .expect("known unspecified value")
            .state,
        ExternalState::Unknown
    );
}
