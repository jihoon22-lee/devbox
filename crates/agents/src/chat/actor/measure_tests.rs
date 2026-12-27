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
use futures::{SinkExt, StreamExt};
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
