//! Serialize an already masked local turn. This module never constructs a
//! Transport or represents a local tool result as a request to run a tool.
use super::*;
use ExternalEventKind as Kind;
use std::collections::HashMap;

pub(super) fn encode(thread: &str, run: &str, events: &[ExternalEvent]) -> Checked<Vec<String>> {
    if !valid_id(thread) || !valid_id(run) || events.is_empty() {
        return Err(ExternalFault::Invalid);
    }
    if events.len() > MAX_EVENTS {
        return Err(ExternalFault::TooLarge);
    }
    let mut frames = Vec::new();
    let mut budget = MAX_SNAPSHOT;
    let mut push = |event: Value| -> Checked<()> {
        let frame = event.to_string();
        budget = budget
            .checked_sub(frame.len() + 1)
            .ok_or(ExternalFault::TooLarge)?;
        frames.push(frame);
        Ok(())
    };
    push(json!({"type":"RUN_STARTED","threadId":thread,"runId":run,"protocolVersion":"1.0"}))?;
    let mut calls: HashMap<&str, String> = HashMap::new();
    for (position, event) in events.iter().enumerate() {
        if event.text.len() > MAX_SNAPSHOT
            || event
                .name
                .as_ref()
                .is_some_and(|name| name.len() > MAX_SNAPSHOT)
        {
            return Err(ExternalFault::TooLarge);
        }
        // Local event identifiers can contain engine-specific punctuation.
        // They are correlation keys only, never copied into the protocol IDs.
        let key = format!("local-{position}");
        match event.kind {
            Kind::Answer | Kind::User | Kind::System => {
                let role = match event.kind {
                    Kind::Answer => "assistant",
                    Kind::User => "user",
                    _ => "system",
                };
                let mut start = json!({"type":"TEXT_MESSAGE_START","messageId":key,"role":role});
                if let Some(name) = &event.name {
                    start["name"] = json!(name);
                }
                push(start)?;
                push(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":key,"delta":event.text}))?;
                push(json!({"type":"TEXT_MESSAGE_END","messageId":key}))?;
            }
            Kind::Tool => {
                if let Some(id) = event.id.as_deref().filter(|id| !id.is_empty())
                    && calls.insert(id, key.clone()).is_some()
                {
                    return Err(ExternalFault::Invalid);
                }
                let name = event.name.as_deref().unwrap_or("tool");
                push(json!({"type":"TOOL_CALL_START","toolCallId":key,"toolCallName":name}))?;
                push(json!({"type":"TOOL_CALL_ARGS","toolCallId":key,"delta":event.text}))?;
                push(json!({"type":"TOOL_CALL_END","toolCallId":key}))?;
            }
            Kind::ToolResult => {
                if let Some(call) = event.id.as_deref().and_then(|id| calls.remove(id)) {
                    push(
                        json!({"type":"TOOL_CALL_RESULT","messageId":key,"toolCallId":call,"role":"tool","content":event.text}),
                    )?;
                } else {
                    // An orphaned archived result has no trustworthy call ID.
                    push(json!({"type":"CUSTOM","name":"local_tool_result","value":event.text}))?;
                }
            }
            Kind::Plan | Kind::Progress => {
                let name = event
                    .name
                    .as_deref()
                    .unwrap_or(if event.kind == Kind::Plan {
                        "plan"
                    } else {
                        "progress"
                    });
                push(json!({"type":"CUSTOM","name":name,"value":event.text}))?;
            }
            _ => return Err(ExternalFault::Unsupported),
        }
    }
    push(
        json!({"type":"RUN_FINISHED","threadId":thread,"runId":run,"outcome":{"type":"success"}}),
    )?;
    Ok(frames)
}
