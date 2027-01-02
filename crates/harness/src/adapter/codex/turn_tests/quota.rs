//! Only typed, thread-matched Codex events may contribute quota evidence.
use super::*;
use crate::adapter::QuotaSignal::{Clear, Reached, Window};

fn quota(primary: Value, secondary: Value) -> Value {
    json!({"method":"account/rateLimits/updated","params":{"rateLimits":{
        "limitId":"codex","limitName":null,"primary":primary,"secondary":secondary,
        "rateLimitReachedType":"rate_limit_reached"
    }}})
}

fn full(at: i64) -> Value {
    json!({"usedPercent":100,"windowDurationMins":300,"resetsAt":at})
}

fn failed_line(info: Value) -> Value {
    notice(
        "turn/completed",
        json!({"turn":{
            "id":"u-1","status":"failed",
            "error":{"codexErrorInfo":info,"message":"usageLimitExceeded 429"}
        }}),
    )
}

#[test]
fn quota_windows_keep_only_the_latest_reset_of_saturated_codex_limits() {
    let mut drive = running();
    let a = 1_900_000_000;
    let b = a + 300;
    let limits = quota(full(b), full(a));
    let step = drive.line(&limits);
    assert!(step.events.is_empty() && step.writes.is_empty());
    assert_eq!(
        step.quota,
        Some(Window {
            turn: "u-1".into(),
            earliest_ms: a * 1000,
            reset_ms: b * 1000
        })
    );
    let mut partial = limits.clone();
    partial["params"]["rateLimits"]["primary"]["usedPercent"] = json!(99);
    partial["params"]["rateLimits"]["rateLimitReachedType"] = Value::Null;
    assert_eq!(
        drive.line(&partial).quota,
        Some(Window {
            turn: "u-1".into(),
            earliest_ms: a * 1000,
            reset_ms: a * 1000
        })
    );
    let step = drive.line(&failed_line(json!("usageLimitExceeded")));
    assert_eq!(step.quota, Some(Reached { turn: "u-1".into() }));
    assert_eq!(failed(&step.events), FailReason::UsageLimit);
    assert!(
        drive.line(&limits).quota.is_some(),
        "the account update may follow the end"
    );
}

#[test]
fn quota_gaps_other_buckets_and_spend_controls_clear_previous_proof() {
    let mut drive = running();
    let ok = quota(full(1_900_000_000), Value::Null);
    for (key, value) in [
        ("limitId", json!("codex_other")),
        ("limitId", Value::Null),
        (
            "rateLimitReachedType",
            json!("workspace_owner_credits_depleted"),
        ),
        (
            "rateLimitReachedType",
            json!("workspace_member_usage_limit_reached"),
        ),
        ("rateLimitReachedType", json!("unrecognized")),
        (
            "credits",
            json!({"hasCredits":false,"unlimited":false,"balance":"0"}),
        ),
        (
            "individualLimit",
            json!({"remainingPercent":0,"resetsAt":1_900_000_000}),
        ),
        ("spendControlReached", json!(true)),
        (
            "primary",
            json!({"usedPercent":99,"resetsAt":1_900_000_000}),
        ),
        (
            "primary",
            json!({"usedPercent":"100","resetsAt":1_900_000_000}),
        ),
        ("primary", full(1_900_000_000_000)),
        ("primary", full(-1)),
        ("primary", Value::Null),
        ("secondary", json!({"usedPercent":100,"resetsAt":null})),
        ("secondary", json!({"usedPercent":100})),
    ] {
        assert!(matches!(drive.line(&ok).quota, Some(Window { .. })));
        let mut bad = ok.clone();
        bad["params"]["rateLimits"][key] = value;
        assert_eq!(drive.line(&bad).quota, Some(Clear), "{key}");
    }
    let mut other = ok.clone();
    other["params"]["threadId"] = json!("another");
    for bad in [
        other,
        json!({"method":"account/updated","params":{}}),
        json!({"method":"account/rateLimits/updated"}),
        json!({"method":"account/rateLimits/updated","params":{}}),
    ] {
        assert_eq!(drive.line(&bad).quota, Some(Clear));
    }
}

#[test]
fn quota_requires_the_named_failure_of_this_turn_and_not_a_429_or_a_budget() {
    for info in [
        json!("rateLimitExceeded"),
        json!("sessionBudgetExceeded"),
        json!("projectSpendLimitExceeded"),
        json!("apiKeySpendLimitExceeded"),
        json!("organizationSpendLimitExceeded"),
        json!("serverOverloaded"),
        json!("unauthorized"),
        json!({"httpConnectionFailed":{"httpStatusCode":429}}),
        json!({"usageLimitExceeded":{}}),
        Value::Null,
    ] {
        assert!(!matches!(
            running().line(&failed_line(info)).quota,
            Some(Reached { .. })
        ));
    }
    let mut old = failed_line(json!("usageLimitExceeded"));
    old["params"]["turn"]["id"] = json!("other");
    assert!(!matches!(running().line(&old).quota, Some(Reached { .. })));
    old["params"]["turn"]["id"] = json!("u-1");
    old["params"]["threadId"] = json!("t-2");
    assert!(!matches!(running().line(&old).quota, Some(Reached { .. })));
}

#[test]
fn recorded_codex_empty_quota_window_is_not_a_reset_even_on_a_usage_limit_failure() {
    let source = super::super::replay::fixture("03-end-states-noretry.jsonl");
    let rows: Vec<Value> = source
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let limits = rows
        .iter()
        .find(|v| v["msg"]["method"] == "account/rateLimits/updated")
        .expect("limits");
    let mut failed = rows
        .iter()
        .find(|v| v["msg"]["params"]["turn"]["error"]["codexErrorInfo"] == "usageLimitExceeded")
        .expect("failure")["msg"]
        .clone();
    failed["params"]["threadId"] = json!("t-1");
    failed["params"]["turn"]["id"] = json!("u-1");
    let mut drive = running();
    assert_eq!(drive.line(&limits["msg"]).quota, Some(Clear));
    assert_eq!(
        drive.line(&failed).quota,
        Some(Reached { turn: "u-1".into() })
    );
}

#[test]
fn only_an_explicit_error_free_terminal_status_is_a_completed_codex_turn() {
    for (fields, expected) in [
        (json!({"status":"completed"}), TurnEnd::Completed),
        (
            json!({"status":"completed","error":null}),
            TurnEnd::Completed,
        ),
        (json!({"status":"interrupted"}), TurnEnd::Interrupted),
        (
            json!({"status":"failed","error":{"message":"login","codexErrorInfo":"unauthorized"}}),
            TurnEnd::Failed {
                reason: FailReason::SignIn,
                message: "login".into(),
            },
        ),
        (json!({}), TurnEnd::Quiet),
        (json!({"status":"future"}), TurnEnd::Quiet),
        (json!({"status":"inProgress"}), TurnEnd::Quiet),
        (json!({"status":"failed","error":null}), TurnEnd::Quiet),
        (json!({"status":"failed"}), TurnEnd::Quiet),
        (json!({"status":"completed","error":{}}), TurnEnd::Quiet),
        (
            json!({"status":"completed","error":{"codexErrorInfo":"usageLimitExceeded"}}),
            TurnEnd::Quiet,
        ),
    ] {
        let mut turn = fields.clone();
        turn["id"] = json!("u-1");
        let observed: super::super::wire::Turn =
            serde_json::from_value(turn.clone()).expect("snapshot");
        let read = if fields["status"] == "inProgress" {
            None
        } else {
            Some(expected.clone())
        };
        assert_eq!(observed.end(), read, "snapshot {fields}");
        let step = running().line(&notice("turn/completed", json!({"turn":turn})));
        assert_eq!(
            step.events,
            [Event::TurnEnded {
                turn: "u-1".into(),
                end: expected
            }],
            "terminal {fields}"
        );
        assert!(!matches!(step.quota, Some(Reached { .. })));
    }
}
