//! A card describes an already registered endpoint. It never selects another destination.
use super::*;
use ExternalFault::{Protocol, TooLarge, Unsupported};
use std::collections::HashSet;

fn label(value: &Value) -> A2Result<&str> {
    let text = value.as_str().ok_or(Protocol)?;
    if text.len() > 256 {
        return Err(TooLarge);
    }
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(Protocol);
    }
    Ok(text)
}

fn words(value: &Value) -> A2Result<Vec<&str>> {
    let list = value.as_array().ok_or(Protocol)?;
    if list.len() > 64 {
        return Err(TooLarge);
    }
    list.iter().map(label).collect()
}

fn text_input(modes: &[&str]) -> bool {
    modes.iter().any(|mode| {
        let media = mode.split(';').next().unwrap_or("").trim();
        media.eq_ignore_ascii_case("text/plain")
            || media.eq_ignore_ascii_case("text/*")
            || media == "*/*"
    })
}

fn binding(endpoint: &Url, card: &Value) -> A2Result<AgentBinding> {
    let interfaces = card["supportedInterfaces"].as_array().ok_or(Protocol)?;
    if interfaces.len() > 64 {
        return Err(TooLarge);
    }
    for entry in interfaces {
        if entry["protocolVersion"] != VERSION || entry.get("tenant").is_some_and(|v| v != "") {
            continue;
        }
        let Some(raw) = entry["url"].as_str() else {
            continue;
        };
        if raw.trim() != raw
            || raw.chars().any(char::is_control)
            || raw.contains('\\')
            || raw.split('/').any(|p| matches!(p, "." | ".."))
            || Url::parse(raw).as_ref().ok() != Some(endpoint)
        {
            continue;
        }
        match entry["protocolBinding"].as_str() {
            Some("JSONRPC") => return Ok(AgentBinding::JsonRpc),
            Some("HTTP+JSON") => return Ok(AgentBinding::HttpJson),
            _ => {}
        }
    }
    Err(Unsupported)
}

fn flag(value: &Value, key: &str, default: bool) -> A2Result<bool> {
    value
        .get(key)
        .map(|v| v.as_bool().ok_or(Protocol))
        .unwrap_or(Ok(default))
}

fn restriction(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().trim(),
        "read-only" | "readonly" | "read_only" | "read only" | "query-only" | "status-only"
    )
}

pub(super) fn inspect(endpoint: &Url, card: &Value) -> A2Result<ConnectionInfo> {
    let binding = binding(endpoint, card)?;
    let name = label(&card["name"])?;
    let description = card["description"].as_str().ok_or(Protocol)?;
    if description.len() > 4096 {
        return Err(TooLarge);
    }
    label(&card["version"])?;
    let capabilities = &card["capabilities"];
    if !capabilities.is_object() {
        return Err(Protocol);
    }
    if let Some(extensions) = capabilities.get("extensions") {
        for extension in extensions.as_array().ok_or(Protocol)? {
            if !extension.is_object() || !extension["uri"].is_string() {
                return Err(Protocol);
            }
            if flag(extension, "required", false)? {
                return Err(Unsupported);
            }
        }
    }
    let streaming = flag(capabilities, "streaming", false)?;
    let modes = words(&card["defaultInputModes"])?;
    let outputs = words(&card["defaultOutputModes"])?;
    let skills = card["skills"].as_array().ok_or(Protocol)?;
    if skills.len() > 64 {
        return Err(TooLarge);
    }
    let mut names = vec![];
    let mut ids = HashSet::new();
    let mut read_only = flag(card, "readOnly", false)? || flag(capabilities, "readOnly", false)?;
    let mut compatible = false;
    for skill in skills {
        let id = label(&skill["id"])?;
        if !ids.insert(id) || !skill["description"].is_string() {
            return Err(Protocol);
        }
        names.push(label(&skill["name"])?.to_owned());
        let tags = words(&skill["tags"])?;
        // ez-code publishes a status-only skill. Human descriptions cannot grant write access.
        read_only |= id.eq_ignore_ascii_case("session-status")
            || restriction(id)
            || tags.iter().any(|tag| restriction(tag))
            || flag(skill, "readOnly", false)?;
        let input = skill.get("inputModes").map(words).transpose()?;
        let output = skill.get("outputModes").map(words).transpose()?;
        compatible |= text_input(input.as_deref().unwrap_or(&modes))
            && !output.as_deref().unwrap_or(&outputs).is_empty();
    }
    // There is no per-task cancellation advertisement in the standard card. A writable agent
    // can still refuse CancelTask at runtime. Local grants are checked independently.
    let can_send = compatible && !read_only && flag(capabilities, "sendMessage", true)?;
    let can_cancel = can_send && flag(capabilities, "cancelTask", true)?;
    Ok(ConnectionInfo {
        name: name.to_owned(),
        description: description.to_owned(),
        skills: names,
        binding,
        can_send,
        can_cancel,
        streaming,
    })
}
