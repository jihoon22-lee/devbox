//! A Streamable HTTP tool may mirror only statically reachable primitive parameters.
use reqwest::header::{HeaderName, HeaderValue};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

use crate::validate::MAX_HEADER_BYTES;

pub(super) type Headers = Vec<(HeaderName, HeaderValue)>;
const INVALID: &str = "invalid_tool_header";
const LIMIT: usize = 128;
const MAX_TOOLS: usize = 2048;
const SAFE: i64 = (1_i64 << 53) - 1;

fn encode(text: &str) -> Result<HeaderValue, &'static str> {
    let quoted;
    let text = if text.trim() != text
        || !text.bytes().all(|v| (0x20..=0x7e).contains(&v))
        || (text.starts_with("=?base64?") && text.ends_with("?="))
    {
        quoted = format!(
            "=?base64?{}?=",
            data_encoding::BASE64.encode(text.as_bytes())
        );
        &quoted
    } else {
        text
    };
    if text.len() > MAX_HEADER_BYTES {
        return Err(INVALID);
    }
    let mut value = HeaderValue::from_str(text).map_err(|_| INVALID)?;
    value.set_sensitive(true);
    Ok(value)
}

enum Kind {
    String,
    Integer,
    Boolean,
}
struct Header {
    name: HeaderName,
    kind: Kind,
    path: Vec<String>,
}

impl Header {
    fn extract(&self, arguments: &Value) -> Result<Option<HeaderValue>, &'static str> {
        let mut current = arguments;
        for key in &self.path {
            if current.is_null() {
                return Ok(None);
            }
            let object = current.as_object().ok_or(INVALID)?;
            let Some(value) = object.get(key) else {
                return Ok(None);
            };
            current = value;
        }
        if current.is_null() {
            return Ok(None);
        }
        match self.kind {
            Kind::String => encode(current.as_str().ok_or(INVALID)?),
            Kind::Integer => encode(
                &current
                    .as_i64()
                    .filter(|n| (-SAFE..=SAFE).contains(n))
                    .ok_or(INVALID)?
                    .to_string(),
            ),
            Kind::Boolean => encode(if current.as_bool().ok_or(INVALID)? {
                "true"
            } else {
                "false"
            }),
        }
        .map(Some)
    }
}

// Array items, definitions, references, conditionals and composition branches are not property paths.
fn annotated(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(annotated),
        Value::Object(keys) => keys.contains_key("x-mcp-header") || keys.values().any(annotated),
        _ => false,
    }
}

fn collect(
    node: &Value,
    path: &mut Vec<String>,
    headers: &mut Vec<Header>,
    budget: &mut usize,
) -> Option<()> {
    if !node.is_object() {
        return (!annotated(node)).then_some(());
    }
    if let Some(annotation) = node.get("x-mcp-header") {
        if path.is_empty() || headers.len() >= LIMIT {
            return None;
        }
        let suffix = annotation.as_str()?;
        if suffix.is_empty() || suffix.len() > MAX_HEADER_BYTES {
            return None;
        }
        let name = HeaderName::from_bytes(format!("mcp-param-{suffix}").as_bytes()).ok()?;
        if headers.iter().any(|h| h.name == name) {
            return None;
        }
        let kind = match node["type"].as_str()? {
            "string" => Kind::String,
            "integer" => Kind::Integer,
            "boolean" => Kind::Boolean,
            _ => return None,
        };
        *budget = budget
            .checked_sub(name.as_str().len() + path.iter().map(|p| p.len() + 24).sum::<usize>())?;
        headers.push(Header {
            name,
            kind,
            path: path.clone(),
        });
    }
    for (key, value) in node.as_object()? {
        if key == "properties" {
            for (name, schema) in value.as_object()? {
                path.push(name.clone());
                collect(schema, path, headers, budget)?;
                path.pop();
            }
        } else if key != "x-mcp-header" && annotated(value) {
            return None;
        }
    }
    Some(())
}

fn schema(tool: &Value, budget: &mut usize) -> Option<Vec<Header>> {
    let input = tool.get("inputSchema")?;
    if input["type"] != "object" {
        return None;
    }
    let mut fields = Vec::new();
    collect(input, &mut vec![], &mut fields, budget)?;
    Some(fields)
}

#[derive(Default)]
pub(super) struct Catalog {
    pub epoch: i64,
    entries: HashMap<String, Vec<Header>>,
    budget: usize,
}

impl Catalog {
    pub fn reset(&mut self, epoch: i64) {
        self.entries.clear();
        self.budget = super::MAX_MESSAGE_BYTES;
        self.epoch = epoch;
    }

    pub fn record(&mut self, result: &mut Value) {
        let Some(tools) = result["tools"].as_array_mut() else {
            return;
        };
        let mut names = HashSet::new();
        let mut duplicates = HashSet::new();
        for tool in tools.iter() {
            if let Some(name) = tool["name"].as_str()
                && !names.insert(name.to_owned())
            {
                duplicates.insert(name.to_owned());
                self.entries.remove(name);
            }
        }
        tools.retain(|tool| {
            let Some(name) = tool["name"].as_str().filter(|s| !s.is_empty()) else {
                return false;
            };
            if self.entries.remove(name).is_some()
                || duplicates.contains(name)
                || self.entries.len() >= MAX_TOOLS
            {
                return false;
            }
            let Some(mut remaining) = self.budget.checked_sub(name.len() + 32) else {
                return false;
            };
            let Some(headers) = schema(tool, &mut remaining) else {
                return false;
            };
            self.budget = remaining;
            self.entries.insert(name.to_owned(), headers);
            true
        });
    }

    pub fn headers(&self, method: &str, params: &Value) -> Result<Headers, &'static str> {
        let name = match method {
            "tools/call" | "prompts/get" => &params["name"],
            "resources/read" => &params["uri"],
            _ => return Ok(vec![]),
        }
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)?;
        let mut out = vec![(HeaderName::from_static("mcp-name"), encode(name)?)];
        if method == "tools/call" {
            let mapped = self.entries.get(name).ok_or("tool_not_listed")?;
            let mut bytes = out[0].1.as_bytes().len() + 12;
            for header in mapped {
                if let Some(value) = header.extract(&params["arguments"])? {
                    bytes += header.name.as_str().len() + value.as_bytes().len() + 4;
                    if bytes > MAX_HEADER_BYTES {
                        return Err(INVALID);
                    }
                    out.push((header.name.clone(), value));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn header_schema_rejects_indirection_bad_tokens_duplicate_names_and_non_primitives() {
        let key = json!({"type":"string","x-mcp-header":"Account"});
        for props in [
            json!({"a":key,"b":{"type":"boolean","x-mcp-header":"aCcOuNt"}}),
            json!({"value":{"type":"number","x-mcp-header":"Foo"}}),
            json!({"value":{"type":"string","x-mcp-header":"bad:name"}}),
            json!({"value":{"type":"string","x-mcp-header":""}}),
            json!({"value":{"allOf":[key]}}),
            json!({"value":{"items":key}}),
            json!({"value":{"if":key}}),
        ] {
            let tool = json!({"name":"test","inputSchema":{"type":"object","properties":props}});
            let mut remaining = 1024;
            assert!(schema(&tool, &mut remaining).is_none());
        }
    }

    #[test]
    fn sentinel_and_non_ascii_names_use_utf8_base64() {
        for (text, expected) in [
            ("Hello, 世界", "=?base64?SGVsbG8sIOS4lueVjA==?="),
            ("=?base64?literal?=", "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="),
            ("line1\nline2", "=?base64?bGluZTEKbGluZTI=?="),
            ("normal name", "normal name"),
        ] {
            let headers = Catalog::default()
                .headers("resources/read", &json!({"uri":text}))
                .expect("headers");
            assert_eq!(headers[0].1.to_str().expect("ASCII"), expected);
        }
    }
}
