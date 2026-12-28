//! One clock, from taking the synthetic host's record through sending the event frame.
use super::{
    super::{model::TimelineChanged, test_fixture::Fixture},
    idle_tests::{conversation, hosted},
    until,
};
use devbox_core::HubMessage;
use devbox_protocol::{
    frame::FrameCodec,
    message::{ServerMessage, json_frame},
};
use futures::{FutureExt, SinkExt, StreamExt};
use serde_json::value::RawValue;
use tokio::{
    net::UnixStream,
    time::{Duration, Instant, timeout},
};
use tokio_util::codec::Framed;

#[tokio::test]
#[ignore = "local performance measurement"]
async fn measure_record_to_frame() {
    timeout(Duration::from_secs(30), measure())
        .await
        .expect("record to frame");
}

async fn measure() {
    let f = Fixture::new();
    let (mut actor, _sender, _task) = conversation(&f, |_| {}).await;
    let host = hosted(&f, &mut actor, true, false).await;
    for (seq, kind, value) in [
        (
            1,
            "turnStarted",
            r#"{"turn":"t","by":"tool","quiet":false}"#,
        ),
        (
            2,
            "item",
            r#"{"key":"a","turn":"t","open":true,"body":{"kind":"answer","text":"","questions":[]}}"#,
        ),
    ] {
        host.say(seq, kind, value);
        let entry = actor.link.as_mut().expect("attached").client.next().await;
        actor.records(entry).await;
    }
    let mut events = f.svc.hub.subscribe("agents.timeline_changed");
    let (a, b) = UnixStream::pair().expect("owned socket");
    let mut writer = Framed::new(a, FrameCodec::default());
    let mut reader = Framed::new(b, FrameCodec::default());
    let mut samples = Vec::new();
    for index in 0..33 {
        let mark = format!("piece-{index}");
        host.say(
            index + 3,
            "append",
            &format!(r#"{{"key":"a","text":"{mark}"}}"#),
        );
        let entry = actor.link.as_mut().expect("attached").client.next().await;
        let start = Instant::now();
        actor.records(entry).await;
        // Respect the actor's own publish and save timers.
        let (rev, payload) = loop {
            let deadline = actor.link.as_ref().expect("attached").deadline();
            tokio::select! {
                event = events.recv() => {
                    let Some(HubMessage::Event { rev, payload }) = event else { panic!("missing event") };
                    if payload.contains(&mark) { break (rev, payload); }
                }
                () = until(deadline) => actor.due().await,
            }
        };
        let message = ServerMessage::Event {
            sub_id: 1,
            rev: rev.to_string(),
            payload: RawValue::from_string(payload.to_string()).expect("event"),
        };
        writer.send(json_frame(1, &message)).await.expect("sent");
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let frame = reader.next().await.expect("received").expect("valid");
        assert_eq!(frame, json_frame(1, &message));
        let change: TimelineChanged = serde_json::from_str(&payload).expect("timeline");
        assert_eq!(change.live[0].text, mark);
        if index >= 3 {
            samples.push(serde_json::json!({"index": index-3,"ms":elapsed}));
        }
    }
    let revision = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git");
    assert!(revision.status.success());
    let sha = std::str::from_utf8(&revision.stdout)
        .expect("revision")
        .trim();
    let set = serde_json::json!({"set": 0, "samples": samples});
    let result = serde_json::json!({"sha": sha, "rows": {"daemon-output": {"sets": [set]}}});
    println!("{result}");
}

async fn queued(actor: &mut super::Actor, count: usize) {
    let link = actor.link.as_mut().expect("attached");
    timeout(Duration::from_secs(5), async {
        while link.client.queued() != Some(count) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("queued");
}

/// Queue the entire burst before polling the actor. Neither waiting for the
/// host nor a database write should count as yielding during decoding.
async fn ready_megabyte() -> Vec<Duration> {
    let f = Fixture::new();
    let (mut actor, _sender, _task) = conversation(&f, |_| {}).await;
    let host = hosted(&f, &mut actor, true, false).await;
    let mut expected = String::new();
    let payload = "x".repeat(16 * 1024 - 4);
    for seq in 1..=64 {
        let text = format!("{seq:04}{payload}");
        host.say(seq, "append", &format!(r#"{{"key":"a","text":"{text}"}}"#));
        expected.push_str(&text);
    }
    host.say(65, "append", r#"{"key":"a","text":"next"}"#);
    queued(&mut actor, 65).await;
    let link = actor.link.as_mut().expect("attached");
    let save_at = Instant::now() + super::SAVE;
    link.save_at = Some(save_at);
    let first = link.client.next().await;
    tokio::task::yield_now().await;
    let mut polls = Vec::new();
    {
        let mut records = std::pin::pin!(actor.records(first));
        std::future::poll_fn(|cx| {
            let start = std::time::Instant::now();
            let result = records.as_mut().poll(cx);
            polls.push(start.elapsed());
            result
        })
        .await;
    }
    let link = actor.link.as_ref().expect("attached");
    assert_eq!(link.reached.seq, 64);
    assert_eq!(link.client.queued(), Some(1));
    assert_eq!(link.save_at, Some(save_at));
    assert!(link.unsent == [("a".to_owned(), expected)]);
    polls
}

#[tokio::test]
async fn a_ready_megabyte_leaves_time_for_other_requests() {
    let polls = ready_megabyte().await;
    assert!(
        polls.len() > 1,
        "one poll decoded the whole burst in {polls:?}"
    );
}

#[tokio::test]
async fn cancelling_a_yield_leaves_the_next_record_queued() {
    let f = Fixture::new();
    let (mut actor, _sender, _task) = conversation(&f, |_| {}).await;
    let host = hosted(&f, &mut actor, true, false).await;
    let text = "x".repeat(128 * 1024);
    host.say(1, "append", &format!(r#"{{"key":"a","text":"{text}"}}"#));
    host.say(2, "append", r#"{"key":"a","text":"b"}"#);
    host.say(3, "append", r#"{"key":"a","text":"c"}"#);
    queued(&mut actor, 3).await;
    let first = actor.link.as_mut().expect("attached").client.next().await;
    assert!(actor.records(first).now_or_never().is_none());
    let link = actor.link.as_mut().expect("attached");
    assert_eq!(link.reached.seq, 1);
    assert_eq!(link.client.queued(), Some(2));
    // A request draining one earlier record must leave the later one in place.
    let second = link.client.next().await.expect("second");
    assert_eq!(actor.batch(second, 1).await, 1);
    let link = actor.link.as_ref().expect("attached");
    assert_eq!(link.client.queued(), Some(1));
    assert_eq!(link.reached.seq, 2);
    assert!(link.unsent == [("a".to_owned(), text + "b")]);
}

#[tokio::test]
#[ignore = "local performance measurement"]
async fn measure_ready_megabyte() {
    for index in 0..33 {
        let polls = ready_megabyte().await;
        if index >= 3 {
            let us: Vec<_> = polls.iter().map(Duration::as_micros).collect();
            println!("{}", serde_json::json!({"index":index - 3,"poll_us":us}));
        }
    }
}
