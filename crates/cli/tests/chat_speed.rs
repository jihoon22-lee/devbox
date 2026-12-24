//! How long a piece of an answer takes from the tool to a client. It measures and does not judge;
//! what the window adds until it is drawn is measured where the list is.

mod support;

use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use support::chat::*;

const PIECES: usize = 200;
/// The most notices of added text in one second.
const MOST: usize = 21;

fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.expect("after 1970").as_secs_f64() * 1000.0
}

#[tokio::test]
async fn a_piece_of_an_answer_reaches_the_client_soon() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let body = json!({"kind":"answer","text":"","questions":[]});
    let mut actions = held_turn(&gate);
    actions.insert(
        2,
        event(
            "item",
            json!({"key":"a","turn":"$turn","open":true,"body":body}),
        ),
    );
    for _ in 0..PIECES {
        actions.push(event("append", json!({"key":"a","text":"$now "})));
        actions.push(json!({"sleep":20}));
    }
    // The end stores what waits without telling its text.
    actions.push(json!({"sleep":1000}));
    actions.push(event("closed", json!({"key":"a","status":"done"})));
    actions.push(turn_ended());
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let mut notices = client
        .subscribe("agents.timeline_changed")
        .await
        .expect("subscribe");
    let id = chat.start(&client, "go").await;
    // Only the text of a stored row is told.
    items_when(&client, &id, |items| !of_kind(items, "answer").is_empty()).await;
    std::fs::write(&gate, "").expect("gate");

    let mut samples = Vec::new();
    // When the newest piece of each notice was written, and when the notice came.
    let mut told: Vec<(f64, f64)> = Vec::new();
    while samples.len() < PIECES {
        let notice = tokio::time::timeout(PATIENCE, notices.next_event())
            .await
            .expect("a notice in time")
            .expect("event");
        let came = now();
        let notice: Value = serde_json::from_str(&notice.payload).expect("JSON");
        let live = notice["live"].as_array().expect("live");
        let words = live.iter().filter_map(|live| live["text"].as_str());
        let written: Vec<f64> = words
            .flat_map(str::split_whitespace)
            .map(|word| word.parse().expect("a time"))
            .collect();
        samples.extend(written.iter().map(|at| (came - at).max(0.0)));
        told.extend(written.last().map(|newest| (*newest, came)));
    }
    state(&client, &id, "idle").await;

    assert_eq!(samples.len(), PIECES);
    let slowest = samples.iter().copied().fold(0.0, f64::max);
    assert!(slowest < 1000.0, "a piece took {slowest:.0} ms");
    // A notice left after its newest piece was written and before it came. A loaded machine hands
    // over several at once, so not when they came is counted but how far apart they can have left.
    for run in told.windows(MOST + 1) {
        let apart = run[MOST].1 - run[0].0;
        assert!(apart >= 1000.0, "{} notices in {apart:.0} ms", run.len());
    }

    eprintln!("devbox-metric {}", json!({"chatEvent": samples}));
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "chatEvent (tool to client, without the window; pieces wait up to 50 ms for each other): n={} p50={:.1}ms p95={:.1}ms",
        samples.len(),
        samples[PIECES / 2 - 1],
        samples[PIECES * 95 / 100 - 1]
    );
}
