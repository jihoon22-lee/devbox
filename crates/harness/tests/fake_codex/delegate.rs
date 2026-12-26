use super::*;
use devbox_harness::delegate::Delegate;

#[test]
fn never_still_calls_ours() {
    let place = Place::new();
    let script = fixtures().join("../../tests/words_live/ping.py");
    let log = place.home.path().join("ping.jsonl");
    let mut open = Open {
        delegate: Some(Delegate {
            file: None,
            server: "devbox_delegate_1a2b3c4d".into(),
            program: "python3".into(),
            arguments: vec![
                script.display().to_string(),
                log.display().to_string(),
                "list_targets".into(),
            ],
        }),
        ..Open::default()
    };
    open.settings.permission = Some("full".into());
    let settings = open.settings.clone();
    let mut live = Live::with_open(&place, open);
    live.opened();
    let thread = live
        .given
        .iter()
        .find(|line| line["method"] == "thread/start")
        .expect("start");
    assert_eq!(thread["params"]["approvalPolicy"], "never");
    assert_eq!(thread["params"]["sandbox"], "danger-full-access");
    live.command(Command::Instruct {
        id: "i-1".into(),
        content: ChatContent::Text {
            text: "call: list_targets {}".into(),
            images: vec![],
        },
        settings,
        images: vec![],
    });
    let answer = live.until("answer", |event| match event {
        Event::Item(ItemUpdate {
            body: ChatItemBody::Answer { text, .. },
            open: false,
            ..
        }) => Some(text.clone()),
        Event::Item(ItemUpdate {
            body: ChatItemBody::Request(_),
            ..
        }) => panic!("asked"),
        _ => None,
    });
    assert_eq!(answer, "결과: pong");
    assert_eq!(live.end(), TurnEnd::Completed);
    live.close();
}
