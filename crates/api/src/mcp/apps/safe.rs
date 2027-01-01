//! Nothing received from a view is a transport destination. A resource URI is an
//! opaque MCP selector and must also have come from this session's tool or list.
use super::{Checked, MAX_JSON, MIME};
use crate::{connections::parse_json, redact::Redactor};
use serde_json::{Value, json};

const HTML: usize = 384 * 1024;

pub(super) fn uri(text: &str) -> Checked<()> {
    if !text.starts_with("ui://")
        || text.len() > 2048
        || !text.bytes().all(|b| b.is_ascii_graphic())
        || text.contains(['\\', '@', '#', '?', '%'])
        || text.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err("view_resource");
    }
    let parsed = url::Url::parse(text).map_err(|_| "view_resource")?;
    if parsed.host_str().is_none() || parsed.port().is_some() || parsed.as_str() != text {
        return Err("view_resource");
    }
    Ok(())
}

fn sensitive_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
        "authorization"
            | "proxyauthorization"
            | "password"
            | "cookie"
            | "setcookie"
            | "apikey"
            | "xapikey"
            | "authtoken"
            | "xauthtoken"
            | "privatekey"
            | "clientsecret"
            | "token"
            | "accesstoken"
            | "refreshtoken"
    )
}

fn binary_secret(key: &str, value: &Value, redactor: &Redactor) -> bool {
    if !matches!(key, "blob" | "data" | "base64") {
        return false;
    }
    let Some(raw) = value.as_str() else {
        return false;
    };
    data_encoding::BASE64
        .decode(raw.as_bytes())
        .is_ok_and(|bytes| redactor.contains(&String::from_utf8_lossy(&bytes)))
}

// A build progress line such as "[1/2] compile [OK]" is not an array.
// Limit the exception to plain labels. JSON punctuation stays on the
// strict path, and known secrets are still checked on the entire text.
fn progress_line(body: &str) -> bool {
    let Some((counter, rest)) = body.split_once("] ") else {
        return false;
    };
    let Some((step, total)) = counter.split_once('/') else {
        return false;
    };
    let Some((label, status)) = rest.strip_suffix(']').and_then(|s| s.rsplit_once(" [")) else {
        return false;
    };
    [step, total]
        .iter()
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && !label.trim().is_empty()
        && label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        && !status.is_empty()
        && status.bytes().all(|b| b.is_ascii_uppercase())
}

// Only a document-shaped string is treated as nested JSON. This avoids
// mistaking bracketed log labels and ordinary snippets for data documents.
fn embedded(text: &str, redactor: &Redactor, nested: u8) -> bool {
    let raw = text.trim();
    let candidate = match raw.as_bytes().first() {
        Some(b'{') if raw.ends_with('}') => raw[1..].trim_start().starts_with(['"', '}']),
        Some(b'[') if raw.ends_with(']') => {
            let body = raw[1..].trim_start();
            if progress_line(body) {
                return false;
            }
            matches!(
                body.as_bytes().first(),
                Some(b'{' | b'[' | b']' | b'"' | b'-' | b'0'..=b'9')
            ) || ["true", "false", "null"]
                .iter()
                .any(|s| body.starts_with(s))
        }
        Some(b'"') => raw.len() > 1 && raw.ends_with('"'),
        _ => false,
    };
    candidate
        && (nested >= 3
            || match parse_json(raw.as_bytes()) {
                Ok(value) => sensitive(&value, redactor, nested + 1),
                Err(_) => true,
            })
}

// Redact decoded JSON values as well as their outer serialized spelling. If a JSON
// document is embedded in a string, credentials there are not safe to render either.
fn sensitive(value: &Value, redactor: &Redactor, nested: u8) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            redactor.contains(key)
                || (sensitive_key(key) && value.is_string())
                || binary_secret(key, value, redactor)
                || sensitive(value, redactor, nested)
        }),
        Value::Array(items) => items.iter().any(|v| sensitive(v, redactor, nested)),
        Value::String(text) => redactor.contains(text) || embedded(text, redactor, nested),
        _ => false,
    }
}

pub(super) fn literal(text: &str, redactor: &Redactor) -> Checked<()> {
    if redactor.contains(text) {
        Err("view_sensitive")
    } else {
        Ok(())
    }
}

pub(super) fn json_text(value: &Value, redactor: &Redactor) -> Checked<String> {
    let raw = value.to_string();
    if raw.len() > MAX_JSON {
        return Err("view_too_large");
    }
    literal(&raw, redactor)?;
    if sensitive(value, redactor, 0) {
        return Err("view_sensitive");
    }
    Ok(raw)
}

pub(super) fn arguments(text: &str, redactor: &Redactor) -> Checked<Value> {
    if text.len() > MAX_JSON {
        return Err("view_too_large");
    }
    literal(text, redactor)?;
    let value = parse_json(text.as_bytes()).map_err(|_| "view_arguments")?;
    if !value.is_object() {
        return Err("view_arguments");
    }
    json_text(&value, redactor)?;
    Ok(value)
}

/// Inspector results keep their ordinary JSON structure. Never pass credentials
/// through embedded JSON merely because their serialized spelling was escaped.
pub(super) fn mask(value: &mut Value, redactor: &Redactor) {
    match value {
        Value::Object(fields) => {
            for (key, item) in fields {
                if (sensitive_key(key) && item.is_string()) || binary_secret(key, item, redactor) {
                    *item = json!(crate::REDACTED);
                } else {
                    mask(item, redactor);
                }
            }
        }
        Value::Array(list) => {
            for item in list {
                mask(item, redactor);
            }
        }
        Value::String(text) if embedded(text, redactor, 0) => {
            *text = crate::REDACTED.to_owned();
        }
        _ => {}
    }
}

fn metadata(value: &Value) -> Checked<()> {
    let Some(meta) = value.get("_meta") else {
        return Ok(());
    };
    if !meta.is_object() {
        return Err("view_protocol");
    }
    let Some(ui) = meta.get("ui") else {
        return Ok(());
    };
    if !ui.is_object() {
        return Err("view_protocol");
    }
    if ui.get("domain").is_some()
        || ui
            .get("permissions")
            .is_some_and(|v| !v.as_object().is_some_and(|m| m.is_empty()))
    {
        return Err("view_permissions");
    }
    if let Some(csp) = ui.get("csp") {
        let fields = csp.as_object().ok_or("view_permissions")?;
        if fields
            .values()
            .any(|arr| !arr.as_array().is_some_and(|v| v.is_empty()))
        {
            return Err("view_permissions");
        }
    }
    Ok(())
}

pub(super) fn linked(tool: &Value) -> Checked<Option<&str>> {
    metadata(tool)?;
    let modern = tool["_meta"]["ui"].get("resourceUri");
    let legacy = tool["_meta"].get("ui/resourceUri");
    if modern.is_some() && legacy.is_some() && modern != legacy {
        return Err("view_resource");
    }
    modern
        .or(legacy)
        .map(|v| {
            let path = v.as_str().ok_or("view_resource")?;
            uri(path)?;
            Ok(path)
        })
        .transpose()
}

pub(super) fn tool(tool: &Value, redactor: &Redactor) -> Checked<()> {
    let name = tool["name"].as_str().ok_or("view_tool")?;
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        || tool["inputSchema"]["type"] != "object"
    {
        return Err("view_tool");
    }
    json_text(tool, redactor)?;
    linked(tool)?;
    Ok(())
}

pub(super) fn app_tool(entry: &Value, redactor: &Redactor) -> Checked<()> {
    tool(entry, redactor)?;
    if let Some(value) = entry["_meta"]["ui"].get("visibility") {
        let items = value.as_array().ok_or("view_tool")?;
        if !items.iter().any(|v| v == "app") || items.iter().any(|v| v != "app" && v != "model") {
            return Err("view_tool");
        }
    }
    Ok(())
}

pub(super) fn listed(item: &Value, redactor: &Redactor) -> Checked<Value> {
    let path = item["uri"].as_str().ok_or("view_resource")?;
    uri(path)?;
    let name = item["name"].as_str().ok_or("view_resource")?;
    if name.len() > 512 || item["mimeType"] != MIME {
        return Err("view_resource");
    }
    metadata(item)?;
    json_text(item, redactor)?;
    Ok(json!({"uri":path,"name":name,"mimeType":MIME}))
}

pub(super) fn content(result: &Value, expected: &str, redactor: &Redactor) -> Checked<String> {
    let [item] = result["contents"]
        .as_array()
        .ok_or("view_resource")?
        .as_slice()
    else {
        return Err("view_resource");
    };
    if item["uri"] != expected || item["mimeType"] != MIME {
        return Err("view_resource");
    }
    uri(expected)?;
    for entry in [result, item] {
        metadata(entry)?;
        if let Some(meta) = entry.get("_meta") {
            json_text(meta, redactor)?;
        }
    }
    literal(expected, redactor)?;
    let html = match (item.get("text"), item.get("blob")) {
        (Some(Value::String(s)), None) if s.len() <= HTML => s.clone(),
        (None, Some(Value::String(s))) if s.len() <= HTML * 4 / 3 => {
            let bytes = data_encoding::BASE64
                .decode(s.as_bytes())
                .map_err(|_| "view_resource")?;
            String::from_utf8(bytes).map_err(|_| "view_resource")?
        }
        (Some(Value::String(_)), None) | (None, Some(Value::String(_))) => {
            return Err("view_too_large");
        }
        _ => return Err("view_resource"),
    };
    if html.trim().is_empty() || html.contains('\0') {
        return Err("view_resource");
    }
    literal(&html, redactor)?;
    Ok(html)
}

pub(super) fn successful(result: &Value) -> bool {
    result.get("isError").is_none_or(|v| v == false)
        && result["content"]
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_object))
}
