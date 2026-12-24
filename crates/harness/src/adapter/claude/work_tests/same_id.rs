//! The main conversation and its subagents may use one id for calls that are open together.

use super::*;

/// `task_started` of what a subagent runs names the subagent's task.
fn linked_by(by: &str, task: &str, call: &str) -> Value {
    let mut line = linked(task, call);
    line["parent_task_id"] = json!(by);
    line["owned_by_subagent"] = json!(true);
    line
}

/// The same command of the subagent `a` or `b`, or of the conversation itself.
fn runs(parent: Option<&str>) -> Value {
    let command = format!("in {}", parent.unwrap_or("main"));
    uses(parent, "c", "Bash", json!({"command": command}))
}

fn returned(parent: Option<&str>, more: Value) -> Value {
    let mut line = returns("c", more);
    line["parent_tool_use_id"] = json!(parent);
    line
}

/// The subagents `a` and `b` with the tasks `ta` and `tb`, and `c` in each of `callers`, told in
/// this order as `c`, `c~2`, `c~3`.
fn with_calls(callers: &[Option<&str>]) -> Drive {
    let mut drive = working();
    for (task, call) in [("ta", "a"), ("tb", "b")] {
        drive.line(&agent(None, call));
        drive.line(&linked(task, call));
    }
    for caller in callers {
        drive.line(&runs(*caller));
    }
    drive
}

/// The key of the call a request is about, and what else was told with its card.
fn about(step: &Step) -> (Option<&str>, usize) {
    let Some(Event::Item(ItemUpdate {
        body: ChatItemBody::Request(card),
        ..
    })) = step.events.last()
    else {
        panic!("{:?}", step.events);
    };
    (card.about.as_deref(), step.events.len() - 1)
}

fn asks_by(agent: &str, id: &str, command: &str) -> Value {
    let mut line = asks(id, "c");
    line["request"]["agent_id"] = json!(agent);
    line["request"]["input"]["command"] = json!(command);
    line
}

#[test]
fn what_goes_on_is_the_call_of_its_own_task() {
    let (main, a, b) = (None, Some("a"), Some("b"));
    // Whose call goes on, and the key it has.
    for (order, own, key) in [
        ([main, a, b], main, "g1-t1/c"),
        ([a, main, b], main, "g1-t1/c~2"),
        ([a, b, main], a, "g1-t1/c"),
        ([main, b, a], b, "g1-t1/c~2"),
    ] {
        let started = match own {
            Some(by) => linked_by(&format!("t{by}"), "t1", "c"),
            None => linked("t1", "c"),
        };
        let named = json!({"backgroundTaskId": "t1", "stdout": ""});
        // Told by its task, or only by its result.
        for lines in [
            [started, listed(&["t1"])],
            [listed(&["t1"]), returned(own, named)],
        ] {
            let mut drive = with_calls(&order);
            let from = drive.events.len();
            for line in &lines {
                drive.line(line);
            }
            let command = format!("in {}", own.unwrap_or("main"));
            let events = drive.events.split_off(from);
            let left: Vec<&ItemUpdate> = (events.iter())
                .filter_map(|event| match event {
                    Event::Item(update) => Some(update),
                    _ => None,
                })
                .collect();
            assert_eq!(left.len(), 1, "{order:?} {own:?}: {left:?}");
            assert_eq!((left[0].key.as_str(), &left[0].turn), (key, &None));
            let wanted = work("t1", &command, Some("g1-t1"), true);
            assert_eq!(works(&events).pop(), Some(Some(vec![wanted])));

            // The others end with their results, and this one with its task.
            for other in order.into_iter().filter(|other| *other != own) {
                let step = drive.line(&returned(other, Value::Null));
                assert!(
                    matches!(&step.events[..], [Event::Item(item)] if item.key != key && !item.open),
                    "{:?}",
                    step.events
                );
            }
            let step = drive.line(&over("t1", "c", "completed", ""));
            assert_eq!(step.events, [closed(key, ItemStatus::Done)]);
        }
    }
}

#[test]
fn a_lost_end_stops_the_call_of_its_own_task() {
    let mut drive = with_calls(&[None, Some("a")]);
    drive.line(&linked("t1", "c"));
    drive.line(&listed(&["t1"]));
    let step = drive.line(&listed(&[]));
    assert_eq!(step.events[0], closed("g1-t1/c", ItemStatus::Stopped));
    // The subagent's still ends with its result.
    let step = drive.line(&returned(Some("a"), Value::Null));
    assert!(matches!(&step.events[..], [Event::Item(item)] if item.key == "g1-t1/c~2"));
}

/// `task_started` was lost, and the result does not name the task.
#[test]
fn an_end_nobody_linked_is_that_of_the_call_in_the_background() {
    let mut drive = with_calls(&[None, Some("a")]);
    let started = json!({"status": "async_launched"});
    drive.line(&returned(None, started));
    let step = drive.line(&over("t1", "c", "completed", ""));
    assert_eq!(step.events, [closed("g1-t1/c", ItemStatus::Done)]);
}

/// Which task a call has is known only while its item is open: another call with that id is not
/// taken for it.
#[test]
fn a_task_whose_call_ended_takes_no_other() {
    let mut drive = with_calls(&[None]);
    drive.line(&linked("t1", "c"));
    drive.line(&listed(&["t1"]));
    drive.line(&over("t1", "c", "completed", ""));
    drive.line(&runs(Some("a")));
    let step = drive.line(&listed(&["t1", "t2"]));
    assert_eq!(items(&step), []);
    let step = drive.line(&over("t1", "c", "completed", "again"));
    assert_eq!(step.events, []);
}

#[test]
fn a_request_is_about_the_call_of_its_own_subagent() {
    let mut drive = with_calls(&[Some("a"), Some("b"), None]);
    for (agent, id, command, key) in [
        ("ta", "r1", "in a", "g1-t1/c"),
        ("tb", "r2", "in b", "g1-t1/c~2"),
    ] {
        let step = drive.line(&asks_by(agent, id, command));
        // The input is the one its item shows, so nothing is told again.
        assert_eq!(about(&step), (Some(key), 0));
    }
    let mut own = asks_by("", "r3", "in main");
    own["request"]
        .as_object_mut()
        .expect("a request")
        .remove("agent_id");
    let step = drive.line(&own);
    assert_eq!(about(&step), (Some("g1-t1/c~3"), 0));

    // The call of `b` was lost: the one of `a` is not taken for it.
    let mut drive = with_calls(&[Some("a")]);
    let step = drive.line(&asks_by("tb", "r1", "in b"));
    assert_eq!(about(&step), (None, 0));
}

/// The line that says which call launched the subagent was lost.
#[test]
fn whose_call_it_is_is_not_guessed() {
    for (callers, key) in [
        (vec![None, Some("a")], Some("g1-t1/c~2")),
        (vec![Some("a"), Some("b")], None),
        (vec![None], None),
    ] {
        let mut drive = with_calls(&callers);
        let step = drive.line(&asks_by("tx", "r1", "in a"));
        assert_eq!(about(&step), (key, 0), "{callers:?}");
        let mut drive = with_calls(&callers);
        drive.line(&linked_by("tx", "t1", "c"));
        let step = drive.line(&listed(&["t1"]));
        let left: Vec<String> = items(&step).into_iter().map(|(key, _)| key).collect();
        assert_eq!(left, Vec::from_iter(key), "{callers:?}");
    }
}
