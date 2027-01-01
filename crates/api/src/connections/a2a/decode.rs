//! Only structured fields needed by the local review are retained. Remote metadata, URLs,
//! extensions and embedded JSON are never interpreted as local commands or destinations.
use super::*;
use ExternalFault::{Protocol, TooLarge};
use std::collections::{HashMap, HashSet};

pub(super) fn token(value: &str) -> bool {
    !value.is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control)
}

fn id(value: &Value) -> A2Result<&str> {
    value.as_str().filter(|s| valid_id(s)).ok_or(Protocol)
}
fn label(value: &Value) -> A2Result<&str> {
    let s = value.as_str().ok_or(Protocol)?;
    if s.len() > 256 {
        return Err(TooLarge);
    }
    if s.trim().is_empty() || s.chars().any(char::is_control) {
        return Err(Protocol);
    }
    Ok(s)
}

fn state(task: &Value) -> A2Result<ExternalState> {
    use ExternalState::*;
    Ok(match task["status"]["state"].as_str().ok_or(Protocol)? {
        "TASK_STATE_UNSPECIFIED" => Unknown,
        "TASK_STATE_SUBMITTED" => Submitted,
        "TASK_STATE_WORKING" => Working,
        "TASK_STATE_COMPLETED" => Completed,
        "TASK_STATE_CANCELED" => Canceled,
        "TASK_STATE_REJECTED" => Rejected,
        "TASK_STATE_FAILED" => Failed,
        "TASK_STATE_AUTH_REQUIRED" => AuthRequired,
        "TASK_STATE_INPUT_REQUIRED" => InputRequired,
        _ => return Err(Protocol),
    })
}

fn bounded<T: serde::Serialize>(value: T) -> A2Result<T> {
    if serde_json::to_vec(&value).map_err(|_| Protocol)?.len() > MAX_SNAPSHOT {
        return Err(TooLarge);
    }
    Ok(value)
}

pub(super) fn page(result: &Value, previous: Option<&str>) -> A2Result<RemotePage> {
    let entries = result["tasks"].as_array().ok_or(Protocol)?;
    if entries.len() > PAGE_SIZE {
        return Err(TooLarge);
    }
    let size = result["pageSize"].as_u64().ok_or(Protocol)?;
    let total = result["totalSize"].as_u64().ok_or(Protocol)?;
    if size > PAGE_SIZE as u64 || size < entries.len() as u64 || total < entries.len() as u64 {
        return Err(Protocol);
    }
    let next = match result["nextPageToken"].as_str().ok_or(Protocol)? {
        "" => None,
        v if token(v) && Some(v) != previous => Some(v.to_owned()),
        _ => return Err(Protocol),
    };
    let mut tasks = vec![];
    let mut seen = HashSet::new();
    for item in entries {
        let remote = id(&item["id"])?;
        if !seen.insert(remote) {
            return Err(Protocol);
        }
        if let Some(history) = item.get("history")
            && !history.as_array().is_some_and(Vec::is_empty)
        {
            return Err(Protocol);
        }
        let title = match item["metadata"].get("title") {
            Some(value) if value != "" => label(value)?,
            _ => remote,
        };
        tasks.push(RemoteTask {
            id: remote.into(),
            context_id: item
                .get("contextId")
                .map(id)
                .transpose()?
                .map(str::to_owned),
            state: state(item)?,
            label: title.into(),
        });
    }
    bounded(RemotePage { tasks, next })
}

fn parts(item: &Value) -> A2Result<&[Value]> {
    let list = item["parts"].as_array().ok_or(Protocol)?;
    if list.is_empty() {
        return Err(Protocol);
    }
    if list.len() > 256 {
        return Err(TooLarge);
    }
    Ok(list)
}

enum Part<'a> {
    Text(&'a str),
    Data(&'a Value),
    Url(&'a str),
    Omitted,
}
fn part(value: &Value) -> A2Result<Part<'_>> {
    let raw = value.get("raw");
    match (value.get("text"), value.get("data"), value.get("url"), raw) {
        (Some(text), None, None, None) => Ok(Part::Text(text.as_str().ok_or(Protocol)?)),
        (None, Some(data), None, None) => Ok(Part::Data(data)),
        (None, None, Some(url), None) => {
            let url = url.as_str().ok_or(Protocol)?;
            if url.is_empty() || url.chars().any(char::is_control) {
                return Err(Protocol);
            }
            Ok(Part::Url(url))
        }
        (None, None, None, Some(binary)) if binary.is_string() => Ok(Part::Omitted),
        _ => Err(Protocol),
    }
}

fn artifact(
    view: &mut ExternalSnapshot,
    value: &Value,
    name: &str,
    content: Part<'_>,
) -> A2Result<()> {
    if view.artifacts.len() >= 64 {
        return Err(TooLarge);
    }
    let advertised = value.get("mediaType").map(label).transpose()?;
    let (mime, text) = match content {
        Part::Text(body) => (advertised.unwrap_or("text/plain"), body.to_owned()),
        Part::Data(data) => (
            advertised.unwrap_or(JSON),
            serde_json::to_string(data).map_err(|_| Protocol)?,
        ),
        Part::Url(url) => ("text/uri-list", url.to_owned()),
        Part::Omitted => (
            "application/octet-stream",
            "바이너리 내용은 표시하지 않습니다.".into(),
        ),
    };
    let name = value
        .get("filename")
        .map(label)
        .transpose()?
        .unwrap_or(name);
    view.artifacts.push(ExternalArtifact {
        name: name.to_owned(),
        mime: mime.to_owned(),
        text,
    });
    Ok(())
}

fn event(
    view: &mut ExternalSnapshot,
    kind: ExternalEventKind,
    identifier: &str,
    text: &str,
) -> A2Result<()> {
    if view.events.len() >= 256 {
        return Err(TooLarge);
    }
    view.events.push(ExternalEvent {
        kind,
        id: Some(identifier.to_owned()),
        name: None,
        text: text.to_owned(),
    });
    Ok(())
}

fn append_message(view: &mut ExternalSnapshot, item: &Value, history: bool) -> A2Result<()> {
    let message_id = id(&item["messageId"])?;
    for (field, expected) in [("taskId", &view.remote_id), ("contextId", &view.context_id)] {
        if let Some(actual) = item.get(field) {
            let actual = id(actual)?;
            if expected.as_ref().is_some_and(|value| value != actual) {
                return Err(Protocol);
            }
        }
    }
    match item["role"].as_str() {
        Some("ROLE_USER") if history => {
            // An exact receipt may establish delivery. Avoid retaining any user-provided content.
            for value in parts(item)? {
                part(value)?;
            }
            event(view, ExternalEventKind::User, message_id, "")
        }
        Some("ROLE_AGENT") => {
            for value in parts(item)? {
                match part(value)? {
                    Part::Text(text) => event(view, ExternalEventKind::Answer, message_id, text)?,
                    other => artifact(view, value, message_id, other)?,
                }
            }
            Ok(())
        }
        _ => Err(Protocol),
    }
}

pub(super) fn task(result: &Value, expected: Option<&str>) -> A2Result<ExternalSnapshot> {
    let remote = id(&result["id"])?;
    if expected.is_some_and(|wanted| wanted != remote) {
        return Err(Protocol);
    }
    let mut view = ExternalSnapshot {
        remote_id: Some(remote.into()),
        context_id: result
            .get("contextId")
            .map(id)
            .transpose()?
            .map(str::to_owned),
        state: state(result)?,
        ..Default::default()
    };
    let mut history = HashMap::new();
    if let Some(messages) = result.get("history") {
        let messages = messages.as_array().ok_or(Protocol)?;
        if messages.len() > 256 {
            return Err(TooLarge);
        }
        for message in messages {
            if history
                .insert(id(&message["messageId"])?, message)
                .is_some()
            {
                return Err(Protocol);
            }
            append_message(&mut view, message, true)?;
        }
    }
    if let Some(current) = result["status"].get("message") {
        let message_id = id(&current["messageId"])?;
        view.status_id = Some(message_id.to_owned());
        match history.get(message_id) {
            Some(previous) if *previous == current && current["role"] == "ROLE_AGENT" => {}
            Some(_) => return Err(Protocol),
            None => append_message(&mut view, current, false)?,
        }
    }
    if let Some(items) = result.get("artifacts") {
        let items = items.as_array().ok_or(Protocol)?;
        if items.len() > 64 {
            return Err(TooLarge);
        }
        let mut ids = HashSet::new();
        for item in items {
            let identifier = id(&item["artifactId"])?;
            if !ids.insert(identifier) {
                return Err(Protocol);
            }
            let name = item
                .get("name")
                .map(label)
                .transpose()?
                .unwrap_or(identifier);
            for value in parts(item)? {
                artifact(&mut view, value, name, part(value)?)?;
            }
        }
    }
    bounded(view)
}

pub(super) fn sent(
    result: &Value,
    previous: Option<&ExternalSnapshot>,
) -> A2Result<ExternalSnapshot> {
    let expected = previous.and_then(|v| v.remote_id.as_deref());
    let view = match (result.get("task"), result.get("message")) {
        (Some(value), None) => task(value, expected)?,
        (None, Some(value)) => {
            let mut snapshot = ExternalSnapshot {
                remote_id: value.get("taskId").map(id).transpose()?.map(str::to_owned),
                context_id: value
                    .get("contextId")
                    .map(id)
                    .transpose()?
                    .map(str::to_owned),
                state: ExternalState::Completed,
                ..Default::default()
            };
            if let (Some(wanted), Some(actual)) = (expected, snapshot.remote_id.as_deref())
                && wanted != actual
            {
                return Err(Protocol);
            }
            append_message(&mut snapshot, value, false)?;
            bounded(snapshot)?
        }
        _ => return Err(Protocol),
    };
    if let Some(wanted) = previous.and_then(|v| v.context_id.as_deref())
        && view.context_id.as_deref() != Some(wanted)
    {
        return Err(Protocol);
    }
    Ok(view)
}
