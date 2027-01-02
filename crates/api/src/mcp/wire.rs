//! Both generations use exact message ids. Only discovery may select the legacy handshake.
use super::{LEGACY_VERSIONS, PROTOCOL_VERSION};
use crate::ApiError;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

pub(super) const PROBE: i64 = -1;
pub(super) const INIT: i64 = 0;
const INFO: &str = "io.modelcontextprotocol/serverInfo";

fn client() -> Value {
    json!({"name":"devbox","version":env!("CARGO_PKG_VERSION")})
}

fn capabilities(apps: bool) -> Value {
    if apps {
        json!({"extensions":{"io.modelcontextprotocol/ui":{"mimeTypes":[super::apps::MIME]}}})
    } else {
        json!({})
    }
}

pub(super) fn request(id: i64, method: &str, mut params: Value, modern: bool, apps: bool) -> Value {
    if modern {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion":PROTOCOL_VERSION,
            "io.modelcontextprotocol/clientCapabilities":capabilities(apps),
            "io.modelcontextprotocol/clientInfo":client(),
        });
    }
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

pub(super) fn initialize(apps: bool) -> Value {
    request(
        INIT,
        "initialize",
        json!({
            "protocolVersion":LEGACY_VERSIONS[0],"capabilities":capabilities(apps),"clientInfo":client(),
        }),
        false,
        apps,
    )
}

pub(super) fn cancelled(id: i64, modern: bool, apps: bool) -> Value {
    let mut value = request(
        id,
        "notifications/cancelled",
        json!({"requestId":id}),
        modern,
        apps,
    );
    value.as_object_mut().expect("envelope").remove("id");
    value
}

#[derive(Deserialize)]
pub(super) struct Error {
    pub code: i64,
    pub message: String,
}
pub(super) type Reply = Result<Value, Error>;

pub(super) enum Packet {
    Reply(i64, Reply),
    Request(Value, String),
    CatalogChanged,
    Notification,
}

// Distinguish missing fields from explicit null. Deriving an envelope also rejects duplicate ids.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct Envelope {
    jsonrpc: String,
    #[serde(default, deserialize_with = "present")]
    id: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    method: Option<String>,
    #[serde(default, deserialize_with = "present")]
    params: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    result: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    error: Option<Error>,
}

pub(super) fn decode(bytes: &[u8]) -> Result<Packet, ApiError> {
    decode_for(bytes, false)
}

pub(super) fn decode_for(bytes: &[u8], apps: bool) -> Result<Packet, ApiError> {
    let bad = || ApiError::mcp("protocol");
    // The descriptor and resource used for a grant must not have duplicate
    // keys, even if the second spelling uses JSON escapes.
    let message: Envelope = if apps {
        let v = crate::connections::parse_mcp_json(bytes).map_err(|_| bad())?;
        serde_json::from_value(v).map_err(|_| bad())?
    } else {
        serde_json::from_slice(bytes).map_err(|_| bad())?
    };
    if message.jsonrpc != "2.0" {
        return Err(bad());
    }
    if let Some(method) = message.method {
        if method.is_empty()
            || message.result.is_some()
            || message.error.is_some()
            || message.params.is_some_and(|p| !p.is_object())
        {
            return Err(bad());
        }
        return match message.id {
            None if matches!(
                method.as_str(),
                "notifications/tools/list_changed" | "notifications/resources/list_changed"
            ) =>
            {
                Ok(Packet::CatalogChanged)
            }
            None => Ok(Packet::Notification),
            Some(id) if id.is_string() || id.is_i64() => Ok(Packet::Request(id, method)),
            _ => Err(bad()),
        };
    }
    let id = message.id.and_then(|v| v.as_i64()).ok_or_else(bad)?;
    if message.params.is_some() {
        return Err(bad());
    }
    let result = match (message.result, message.error) {
        (Some(value), None) if value.is_object() => Ok(value),
        (None, Some(error)) => Err(error),
        _ => return Err(bad()),
    };
    Ok(Packet::Reply(id, result))
}

pub(super) fn modern_error(code: i64) -> bool {
    matches!(code, -32022..=-32020)
}

fn cache(result: &Value) -> bool {
    result["ttlMs"].as_u64().is_some()
        && matches!(result["cacheScope"].as_str(), Some("private" | "public"))
}

pub(super) fn server(result: &Value, modern: bool) -> Result<(&str, &Value), ApiError> {
    if !result["capabilities"].is_object() {
        return Err(ApiError::mcp("protocol"));
    }
    let (version, info) = if modern {
        if result["resultType"] != "complete" || !cache(result) {
            return Err(ApiError::mcp("protocol"));
        }
        let versions = result["supportedVersions"]
            .as_array()
            .ok_or_else(|| ApiError::mcp("protocol"))?;
        if !versions.iter().any(|s| s == PROTOCOL_VERSION) || !versions.iter().all(Value::is_string)
        {
            return Err(ApiError::mcp("protocol_version"));
        }
        (PROTOCOL_VERSION, &result["_meta"][INFO])
    } else {
        let version = result["protocolVersion"].as_str().unwrap_or("");
        if !LEGACY_VERSIONS.contains(&version) {
            return Err(ApiError::mcp("protocol_version"));
        }
        (version, &result["serverInfo"])
    };
    if (!modern || !info.is_null()) && (!info["name"].is_string() || !info["version"].is_string()) {
        return Err(ApiError::mcp("protocol"));
    }
    Ok((version, info))
}

pub(super) fn complete(method: &str, result: &Value) -> Result<(), &'static str> {
    match result["resultType"].as_str() {
        Some("complete") => {}
        Some("input_required") => return Err("input_required"),
        _ => return Err("invalid response"),
    }
    let field = match method {
        "tools/list" => "tools",
        "resources/list" => "resources",
        "prompts/list" => "prompts",
        "tools/call" => "content",
        "resources/read" => "contents",
        "prompts/get" => "messages",
        _ => return Err("invalid response"),
    };
    let entries = result[field].as_array().ok_or("invalid response")?;
    if !entries.iter().all(Value::is_object)
        || ((method.ends_with("/list") || method == "resources/read") && !cache(result))
        || (method == "resources/read"
            && entries.iter().any(|e| {
                !e["uri"].is_string()
                    || !matches!(
                        (e.get("text"), e.get("blob")),
                        (Some(Value::String(_)), None) | (None, Some(Value::String(_)))
                    )
            }))
    {
        return Err("invalid response");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_accepts_only_the_two_supported_legacy_revisions() {
        for (version, accepted) in [
            ("2025-11-25", true),
            ("2025-06-18", true),
            ("2025-03-26", false),
            ("2026-07-28", false),
            ("unknown", false),
        ] {
            let info = json!({"protocolVersion":version,"serverInfo":{"name":"owned","version":"1"},"capabilities":{}});
            assert_eq!(server(&info, false).is_ok(), accepted, "{version}");
        }
    }

    #[test]
    fn resource_reads_require_cache_metadata_and_typed_contents() {
        let mut result =
            json!({"resultType":"complete","contents":[{"uri":"ui://fixture","text":"ok"}]});
        assert!(complete("resources/read", &result).is_err());
        result["ttlMs"] = json!(0);
        result["cacheScope"] = json!("private");
        assert!(complete("resources/read", &result).is_ok());
        for invalid in [
            json!(null),
            json!("ok"),
            json!({"uri":"ui://fixture"}),
            json!({"uri":"ui://fixture","text":"a","blob":"Yg=="}),
        ] {
            result["contents"][0] = invalid;
            assert!(complete("resources/read", &result).is_err());
        }
        assert!(
            complete(
                "prompts/get",
                &json!({"resultType":"complete","messages":[]})
            )
            .is_ok()
        );
    }

    #[test]
    fn only_one_exact_response_id_can_match_an_outstanding_request() {
        for bytes in [
            r#"{"jsonrpc":"2.0","id":1,"id":2,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":"1","result":{}}"#,
            r#"{"jsonrpc":"2.0","id":1.0,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{},"error":null}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{},"method":"ping"}"#,
            r#"{"id":1,"result":{}}"#,
        ] {
            assert!(decode(bytes.as_bytes()).is_err());
        }
    }
}
