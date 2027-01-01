//! Validate known AG-UI 1.0 fields before reducing them to the local event
//! model. Additional envelope properties never reach application code.
use super::*;
use ExternalFault::Protocol;

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

pub(super) fn ensure(valid: bool) -> Checked<()> {
    if valid { Ok(()) } else { Err(Protocol) }
}

pub(super) fn field<'a>(v: &'a Value, key: &str) -> Checked<&'a Value> {
    v.get(key).ok_or(Protocol)
}

pub(super) fn text<'a>(v: &'a Value, key: &str) -> Checked<&'a str> {
    field(v, key)?.as_str().ok_or(Protocol)
}

pub(super) fn optional<'a>(v: &'a Value, key: &str) -> Checked<Option<&'a str>> {
    v.get(key)
        .map(|value| value.as_str().ok_or(Protocol))
        .transpose()
}

pub(super) fn id<'a>(v: &'a Value, key: &str) -> Checked<&'a str> {
    let s = text(v, key)?;
    ensure(valid_id(s))?;
    Ok(s)
}

pub(super) fn opt_id<'a>(v: &'a Value, key: &str) -> Checked<Option<&'a str>> {
    v.get(key).map(|_| id(v, key)).transpose()
}

pub(super) fn array<'a>(v: &'a Value, key: &str) -> Checked<&'a [Value]> {
    field(v, key)?.as_array().map(Vec::as_slice).ok_or(Protocol)
}

pub(super) fn metadata(v: &Value) -> Checked<()> {
    ensure(v.get("metadata").is_none_or(Value::is_object))
}

fn nonnull(v: &Value, key: &str) -> Checked<()> {
    ensure(!v.get(key).is_some_and(Value::is_null))
}

pub(super) fn envelope(v: &Value) -> Checked<()> {
    metadata(v)?;
    nonnull(v, "rawEvent")?;
    if let Some(timestamp) = v.get("timestamp") {
        ensure(
            timestamp
                .as_i64()
                .is_some_and(|n| n.unsigned_abs() <= MAX_SAFE_INTEGER),
        )?;
    }
    Ok(())
}

pub(super) fn usage(v: &Value) -> Checked<()> {
    if v.get("usage").is_some() {
        for row in array(v, "usage")? {
            ensure(row.is_object())?;
            for key in ["provider", "model"] {
                optional(row, key)?;
            }
            for key in [
                "inputTokens",
                "outputTokens",
                "totalTokens",
                "reasoningTokens",
                "cachedInputTokens",
                "cacheWriteInputTokens",
            ] {
                if let Some(value) = row.get(key) {
                    ensure(value.as_u64().is_some_and(|n| n <= MAX_SAFE_INTEGER))?;
                }
            }
        }
    }
    Ok(())
}

// Part sources, IDs and encrypted values are never dereferenced or retained.
// The text-only view concatenates text parts in source order.
pub(super) fn content(value: &Value) -> Checked<String> {
    if let Some(s) = value.as_str() {
        return Ok(s.to_owned());
    }
    let mut combined = String::new();
    for part in value.as_array().ok_or(Protocol)? {
        let kind = text(part, "type")?;
        match kind {
            "text" => combined.push_str(text(part, "text")?),
            "image" | "audio" | "video" | "document" => {
                let source = field(part, "source")?;
                match text(source, "type")? {
                    "data" => {
                        text(source, "mimeType")?;
                    }
                    "file" => {
                        optional(source, "provider")?;
                        optional(source, "mimeType")?;
                    }
                    "url" => {
                        optional(source, "mimeType")?;
                    }
                    _ => continue,
                }
                text(source, "value")?;
                static WARN: std::sync::Once = std::sync::Once::new();
                WARN.call_once(|| tracing::warn!("AG-UI text-only view omitted a media part"));
            }
            _ => continue,
        }
        optional(part, "id")?;
        nonnull(part, "metadata")?;
    }
    Ok(combined)
}

pub(super) fn encrypted() {
    static WARN: std::sync::Once = std::sync::Once::new();
    WARN.call_once(|| {
        tracing::warn!("AG-UI encrypted context omitted because conversation replay is local only")
    });
}

fn message(v: &Value) -> Checked<Option<ExternalEvent>> {
    use ExternalEventKind::*;
    let key = id(v, "id")?;
    let role = text(v, "role")?;
    metadata(v)?;
    opt_id(v, "subagentRunId")?;
    let mut name = None;
    if matches!(role, "user" | "system" | "developer" | "assistant") {
        name = optional(v, "name")?.map(str::to_owned);
    }
    if role != "activity" && optional(v, "encryptedValue")?.is_some() {
        encrypted();
    }
    let (kind, value) = match role {
        "assistant" => {
            if v.get("toolCalls").is_some() {
                for call in array(v, "toolCalls")? {
                    id(call, "id")?;
                    ensure(text(call, "type")? == "function")?;
                    let function = field(call, "function")?;
                    text(function, "name")?;
                    text(function, "arguments")?;
                    metadata(call)?;
                    if optional(call, "encryptedValue")?.is_some() {
                        encrypted();
                    }
                }
            }
            (
                Answer,
                optional(v, "content")?.unwrap_or_default().to_owned(),
            )
        }
        "user" => (User, content(field(v, "content")?)?),
        "tool" => {
            id(v, "toolCallId")?;
            optional(v, "error")?;
            (ToolResult, content(field(v, "content")?)?)
        }
        "activity" => {
            name = Some(text(v, "activityType")?.to_owned());
            let data = field(v, "content")?;
            ensure(data.is_object())?;
            (Progress, data.to_string())
        }
        "developer" | "system" => (System, text(v, "content")?.to_owned()),
        "reasoning" => (Reasoning, text(v, "content")?.to_owned()),
        _ => return Ok(None),
    };
    Ok(Some(ExternalEvent {
        kind,
        id: Some(key.to_owned()),
        name,
        text: value,
    }))
}

pub(super) fn messages(v: &Value) -> Checked<Vec<ExternalEvent>> {
    let mut records = Vec::new();
    for item in array(v, "messages")? {
        if let Some(row) = message(item)? {
            if records.len() >= MAX_EVENTS {
                return Err(ExternalFault::TooLarge);
            }
            records.push(row);
        }
    }
    Ok(records)
}

pub(super) fn echo(v: &Value, thread: &str, run: &str) -> Checked<()> {
    ensure(id(v, "threadId")? == thread && id(v, "runId")? == run)?;
    optional(v, "protocolVersion")?;
    optional(v, "parentRunId")?;
    nonnull(v, "state")?;
    nonnull(v, "forwardedProps")?;
    // Do not copy the server's prompt, credentials or tool inventory to history.
    for item in array(v, "messages")? {
        message(item)?;
    }
    for field in ["tools", "context", "resume"] {
        if v.get(field).is_none() {
            continue;
        }
        for item in array(v, field)? {
            match field {
                "tools" => {
                    text(item, "name")?;
                    text(item, "description")?;
                    nonnull(item, "parameters")?;
                    metadata(item)?;
                }
                "context" => {
                    text(item, "description")?;
                    text(item, "value")?;
                }
                _ => {
                    text(item, "interruptId")?;
                    ensure(matches!(text(item, "status")?, "resolved" | "cancelled"))?;
                    nonnull(item, "payload")?;
                    metadata(item)?;
                }
            }
        }
    }
    Ok(())
}

fn pointer(s: &str) -> Checked<()> {
    ensure(s.is_empty() || s.starts_with('/'))?;
    let mut bytes = s.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'~' {
            ensure(matches!(bytes.next(), Some(b'0' | b'1')))?;
        }
    }
    Ok(())
}

// RFC 6902 operations are open objects. Check their required members and
// retain extensions for masking and display, never for local application.
pub(super) fn patch(value: &Value) -> Checked<String> {
    for item in value.as_array().ok_or(Protocol)? {
        pointer(text(item, "path")?)?;
        match text(item, "op")? {
            "add" | "replace" | "test" => {
                field(item, "value")?;
            }
            "move" | "copy" => pointer(text(item, "from")?)?,
            "remove" => {}
            _ => return Err(Protocol),
        }
    }
    Ok(value.to_string())
}
