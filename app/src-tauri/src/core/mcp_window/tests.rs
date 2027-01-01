use super::*;
use serde_json::json;

const KEY: &str = "d94f52b3-8d83-4022-806c-a34e69e5794f";

#[test]
fn only_the_original_main_window_and_session_can_control_the_host() {
    assert!(allowed("main", 123, 123, KEY, KEY));
    assert!(!allowed("popout", 123, 123, KEY, KEY));
    assert!(!allowed("main", 123, 124, KEY, KEY));
    assert!(!allowed("main", 0, 0, KEY, KEY));
    assert!(!allowed(
        "main",
        123,
        123,
        KEY,
        "5ec35236-77d2-46f1-9157-79179ecf111e"
    ));
    assert!(!allowed("main", 123, 123, "key", "key"));
}

#[test]
fn the_channel_carries_only_closed_action_shapes_and_bounded_json_objects() {
    for action in [
        json!({"type":"eval","code":"alert()"}),
        json!({"type":"close","url":HOST_URL}),
        json!({"type":"send","json":"{}","url":HOST_URL}),
        json!({"type":"resize","width":-1,"height":500}),
        json!({"type":"visible","show":"true"}),
    ] {
        assert!(serde_json::from_value::<WindowAction>(action).is_err());
    }
    assert!(WindowAction::Close {}.valid());
    let hidden = serde_json::from_value::<WindowAction>(json!({"type":"visible","show":false}))
        .expect("hide");
    assert!(hidden.valid());
    assert!(matches!(hidden, WindowAction::Visible { show: false }));
    assert!(
        WindowAction::Resize {
            width: 600,
            height: 400
        }
        .valid()
    );
    assert!(
        !WindowAction::Resize {
            width: u32::MAX,
            height: 400
        }
        .valid()
    );
    assert!(
        !WindowAction::Resize {
            width: 0,
            height: 400
        }
        .valid()
    );
    assert!(!WindowAction::Send { json: "[]".into() }.valid());
    assert!(
        WindowAction::Send {
            json: r#"{"jsonrpc":"2.0","method":"ui/initialize","id":1}"#.into()
        }
        .valid()
    );
    assert!(
        !WindowAction::Send {
            json: json!({"jsonrpc":"2.0","id":1,"result":"a".repeat(1_048_576)}).to_string()
        }
        .valid()
    );
}

#[test]
fn documents_require_one_approved_navigation_per_origin_and_a_single_srcdoc() {
    let mut gate = Policy::default();
    assert!(!gate.resource(HOST_URL, "GET", true));
    assert!(!gate.navigate(false, SANDBOX_URL));
    for url in [
        SANDBOX_URL,
        "about:blank",
        "file:///tmp/work",
        "https://host.devbox.invalid/#x",
        "https://host.devbox.invalid.other/",
        "https://host.devbox.invalid/?x=1",
    ] {
        assert!(!gate.navigate(true, url));
    }
    assert!(gate.navigate(true, HOST_URL));
    assert!(!gate.navigate(true, HOST_URL));
    assert!(!gate.resource(HOST_URL, "POST", true));
    assert!(!gate.resource(HOST_URL, "GET", false));
    assert!(gate.resource(HOST_URL, "GET", true));
    assert!(!gate.resource(HOST_URL, "GET", true));
    assert!(!gate.channel(HOST_URL, HOST_URL));
    assert!(!gate.navigate(false, "about:srcdoc"));
    assert!(gate.navigate(false, SANDBOX_URL));
    assert!(!gate.navigate(false, SANDBOX_URL));
    assert!(gate.resource(SANDBOX_URL, "GET", true));
    assert!(!gate.resource("https://unrelated.invalid/", "GET", true));
    assert!(!gate.resource(SANDBOX_URL, "GET", true));
    assert!(gate.channel(HOST_URL, HOST_URL));
    assert!(!gate.channel(SANDBOX_URL, HOST_URL));
    assert!(!gate.channel(HOST_URL, SANDBOX_URL));
    assert!(!gate.channel("https://host.devbox.invalid/extra", HOST_URL));
    assert!(gate.navigate(false, "about:srcdoc"));
    assert!(!gate.navigate(false, "about:srcdoc"));
    assert!(!gate.navigate(false, HOST_URL));
}

#[test]
fn each_frame_must_be_immediately_nested_in_its_designated_parent() {
    let mut gate = Policy::default();
    assert!(!gate.created(2));
    assert!(gate.created(1));
    assert!(!gate.created(1));
    assert!(gate.created(2));
    assert!(!gate.created(2));
    assert!(!gate.created(3));
    assert!(frame_uri(1, SANDBOX_URL));
    assert!(frame_uri(2, "about:srcdoc"));
    assert!(!frame_uri(1, "about:srcdoc"));
    assert!(!frame_uri(2, SANDBOX_URL));
    assert!(!frame_uri(3, "about:srcdoc"));
}

#[test]
fn a_stalled_renderer_has_a_hard_outstanding_limit_and_a_deadline() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut queue = Delivery::default();
    assert_eq!(queue.push(start, 1048576), Some(1));
    assert_eq!(queue.push(start, 1048576), Some(2));
    assert_eq!(queue.push(start, 10), None);
    assert!(!queue.ack(3));
    assert!(!queue.ack(0));
    assert!(queue.ack(1));
    assert!(!queue.ack(1));
    assert_eq!(queue.push(start, 1), Some(3));
    assert!(queue.expired(start + Duration::from_secs(13)));
    assert!(queue.ack(3));
    assert!(!queue.expired(start + Duration::from_secs(13)));
    for _ in 0..64 {
        assert!(queue.push(start, 1).is_some());
    }
    assert!(queue.push(start, 1).is_none());
    assert!(queue.ack(67));
    assert!(queue.push(start, 64).is_some());
    let action: WindowAction = serde_json::from_str(r#"{"type":"ack","sequence":8}"#).expect("ack");
    assert!(action.valid());
    let invalid: WindowAction =
        serde_json::from_str(r#"{"type":"ack","sequence":0}"#).expect("ack");
    assert!(!invalid.valid());
}
