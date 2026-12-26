use super::*;

#[test]
fn a_tool_that_is_ended_without_close_leaves_nothing_open() {
    let open_item = || {
        let body = ChatItemBody::Answer {
            text: String::new(),
            questions: Vec::new(),
        };
        item("a", true, body)
    };
    let ending = |events| {
        let (input, mut step) = line(events);
        step.process = Some(ProcessStep::Terminate);
        (input, step)
    };
    let all = vec![started(TurnBy::Tool), request(), open_item()];
    let closed = vec![
        Event::Closed {
            key: "a".into(),
            status: ItemStatus::Stopped,
        },
        Event::RequestClosed {
            request: "r".into(),
        },
        ended(TurnEnd::Interrupted),
    ];
    for trace in [
        after_open(vec![line(all), ending(closed)]),
        after_open(vec![
            line(vec![open_item()]),
            (Input::Close, Step::default()),
            ending(vec![]),
        ]),
    ] {
        assert_eq!(check_contract(&trace), Ok(()));
    }
    let rule = "a tool that is ended without Close leaves nothing open";
    for (name, left) in [
        ("a turn", started(TurnBy::Tool)),
        ("a request", request()),
        ("an item", open_item()),
    ] {
        let trace = after_open(vec![ending(vec![left])]);
        assert_eq!(
            check_contract(&trace),
            Err(Broken { step: 2, rule }),
            "{name}"
        );
    }
}
