use super::*;

/// Hand-fed turn tests cover the events of a whole exchange. Unless testing
/// a delayed response, answer the post-turn check with the opened session.
pub(in crate::adapter) fn checked(
    adapter: &mut dyn Adapter,
    trace: &mut Vec<(Input<'static>, Step)>,
    mut step: Step,
) -> Step {
    if step
        .events
        .iter()
        .any(|e| matches!(e, Event::Opened { .. }))
    {
        return step;
    }
    let Some(query) = step.writes.iter().find_map(|w| {
        let line: Value = serde_json::from_slice(&w.bytes).ok()?;
        (line["type"] == "get_session_stats").then_some(line)
    }) else {
        return step;
    };
    let saved: Value = serde_json::from_str(&adapter.save().state).expect("saved state");
    let response = json!({"type":"response","id":query["id"],"command":"get_session_stats","success":true,"data":{"sessionId":saved["session"]}});
    let input = out(response.to_string().into_bytes().leak());
    let reply = adapter.step(input.clone());
    trace.push((input, reply.clone()));
    step.events.extend(reply.events);
    step
}
