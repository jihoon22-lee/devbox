//! Shared stdio envelope and protocol negotiation for both MCP servers. Per-request
//! client metadata never changes the set of tools or the permissions of the process.
use super::protocol::*;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

#[derive(Default)]
pub(crate) struct Session {
    // Support existing headerless clients before a handshake. Once a modern client
    // has identified itself, missing metadata cannot silently select the legacy path.
    require_meta: bool,
    initialized: bool,
}

pub(crate) enum Action {
    Ignore,
    Cancel(Box<RawValue>),
    Send(Reply),
    Call(Target, CallParams),
}

pub(crate) struct Target {
    id: Box<RawValue>,
    modern: bool,
}

impl Target {
    pub(crate) fn matches(&self, other: &RawValue) -> bool {
        // No numeric conversions: arbitrarily large integers retain their spelling.
        let left = self.id.get();
        let right = other.get();
        left == right
            || matches!((left, right), ("0", "-0") | ("-0", "0"))
            || (left.starts_with('"')
                && right.starts_with('"')
                && matches!((serde_json::from_str::<String>(left),serde_json::from_str::<String>(right)),(Ok(a),Ok(b)) if a==b))
    }

    fn result<T: Serialize>(self, result: T, cacheable: bool) -> Reply {
        let result = if self.modern {
            encode(Complete {
                result_type: "complete",
                metadata: ResultMeta {
                    info: ServerInfo {
                        name: "devbox",
                        version: crate::VERSION,
                    },
                },
                ttl_ms: cacheable.then_some(0),
                cache_scope: cacheable.then_some("private"),
                result,
            })
        } else {
            encode(result)
        };
        Reply::result(self.id, result)
    }

    pub(crate) fn answer(self, result: Result<ToolResult, RpcError>) -> Reply {
        match result {
            Ok(tool) => self.result(tool, false),
            Err(error) => Reply::error(Some(self.id), error),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Complete<T> {
    result_type: &'static str,
    #[serde(rename = "_meta")]
    metadata: ResultMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_scope: Option<&'static str>,
    #[serde(flatten)]
    result: T,
}

#[derive(Serialize)]
struct ResultMeta {
    #[serde(rename = "io.modelcontextprotocol/serverInfo")]
    info: ServerInfo,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Discovered {
    supported_versions: &'static [&'static str],
    capabilities: Capabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'static str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cancelled {
    request_id: Box<RawValue>,
    #[serde(rename = "reason", default)]
    _reason: Option<String>,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "_meta", default, deserialize_with = "present_raw")]
    meta: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(
        rename = "io.modelcontextprotocol/protocolVersion",
        default,
        deserialize_with = "present_raw"
    )]
    version: Option<Box<RawValue>>,
    #[serde(
        rename = "io.modelcontextprotocol/clientCapabilities",
        default,
        deserialize_with = "present_raw"
    )]
    capabilities: Option<Box<RawValue>>,
    #[serde(
        rename = "io.modelcontextprotocol/clientInfo",
        default,
        deserialize_with = "present_raw"
    )]
    info: Option<Box<RawValue>>,
    #[serde(
        rename = "io.modelcontextprotocol/logLevel",
        default,
        deserialize_with = "present_raw"
    )]
    log_level: Option<Box<RawValue>>,
}

// Do not let a second, well-formed capability hide an invalid declaration with
// the same decoded name. A regular serde map silently keeps the last value.
struct Fields(Object);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Unique;
        impl<'de> serde::de::Visitor<'de> for Unique {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object with distinct fields")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Fields, M::Error> {
                let mut fields = Object::new();
                while let Some((key, value)) = map.next_entry()? {
                    if fields.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("duplicate capability field"));
                    }
                }
                Ok(Fields(fields))
            }
        }
        d.deserialize_map(Unique)
    }
}

fn capabilities(raw: Option<&RawValue>) -> Result<(), RpcError> {
    let Fields(declared) = params(raw)?;
    for (name, value) in declared {
        let nested: &[&str] = match name.as_str() {
            "extensions" | "experimental" | "roots" => &[],
            "sampling" => &["context", "tools"],
            "elicitation" => &["form", "url"],
            _ => continue,
        };
        let Fields(settings) = params(Some(&value))?;
        for (key, raw) in settings {
            if matches!(name.as_str(), "extensions" | "experimental")
                || nested.contains(&key.as_str())
            {
                let _: Fields = params(Some(&raw))?;
            }
        }
    }
    Ok(())
}

fn modern(raw: Option<&RawValue>, recognized: impl FnOnce()) -> Result<bool, RpcError> {
    let Some(raw) = raw else { return Ok(false) };
    let envelope: Envelope = params(Some(raw))?;
    let Some(meta) = envelope.meta else {
        return Ok(false);
    };
    // A struct also catches duplicate reserved keys instead of taking the last value.
    let meta: Metadata = params(Some(&meta))?;
    if meta.version.is_none()
        && meta.capabilities.is_none()
        && meta.info.is_none()
        && meta.log_level.is_none()
    {
        return Ok(false);
    }
    recognized();
    let version = meta.version.ok_or(ErrorKind::InvalidParams)?;
    let version: String =
        serde_json::from_str(version.get()).map_err(|_| ErrorKind::InvalidParams)?;
    capabilities(meta.capabilities.as_deref())?;
    if let Some(info) = meta.info {
        let _: ClientInfo = params(Some(&info))?;
    }
    if let Some(level) = meta.log_level {
        let level: String =
            serde_json::from_str(level.get()).map_err(|_| ErrorKind::InvalidParams)?;
        if !matches!(
            level.as_str(),
            "debug" | "info" | "notice" | "warning" | "error" | "critical" | "alert" | "emergency"
        ) {
            return Err(ErrorKind::InvalidParams.into());
        }
    }
    if version != MODERN {
        return Err(RpcError::unsupported(version));
    }
    Ok(true)
}

impl Session {
    pub(crate) fn receive(
        &mut self,
        line: &[u8],
        pending: impl Fn(&RawValue) -> bool,
        instructions: Option<&'static str>,
        list: impl FnOnce() -> Vec<Tool>,
    ) -> Action {
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err(error) => return Action::Send(Reply::error(None, error.into())),
        };
        let raw = request.params.as_deref();
        let RequestId::Present(id) = request.id else {
            // Cancellation is a notification. No other ID-less method can do work.
            if request.method == "notifications/cancelled"
                && request.misplaced_meta.is_none()
                && let Ok(cancel) = params::<Cancelled>(raw)
                && modern(raw, || {}).is_ok()
            {
                return Action::Cancel(cancel.request_id);
            }
            return Action::Ignore;
        };
        // Even an error in response to a duplicate ID can be mistaken for a pending
        // mutation's outcome. Do this before validation and before changing the session.
        if pending(&id) {
            return Action::Ignore;
        }
        if request.misplaced_meta.is_some() {
            return Action::Send(Reply::error(Some(id), ErrorKind::InvalidParams.into()));
        }
        if request.method == "server/discover" && !self.initialized {
            self.require_meta = true;
        }
        let modern = match modern(raw, || self.require_meta = !self.initialized) {
            Ok(modern) => modern,
            Err(error) => return Action::Send(Reply::error(Some(id), error)),
        };
        if !modern && request.method == "initialize" {
            let result = initialize(raw, instructions);
            if result.is_ok() {
                self.initialized = true;
                self.require_meta = false;
            }
            return Action::Send(Reply::result(id, result));
        }
        if !modern && (self.require_meta || request.method == "server/discover") {
            return Action::Send(Reply::error(Some(id), ErrorKind::InvalidParams.into()));
        }
        let target = Target { id, modern };
        let error = match request.method.as_str() {
            "tools/list" | "server/discover" => {
                if let Some(raw) = raw
                    && let Err(error) = params::<ListParams>(Some(raw))
                {
                    return Action::Send(Reply::error(Some(target.id), error));
                }
                if request.method == "server/discover" {
                    return Action::Send(target.result(
                        Discovered {
                            supported_versions: &SUPPORTED,
                            capabilities: Capabilities { tools: Empty {} },
                            instructions,
                        },
                        true,
                    ));
                }
                return Action::Send(target.result(ToolList { tools: list() }, true));
            }
            "tools/call" => match params::<CallParams>(raw) {
                Ok(call)
                    if call
                        .arguments
                        .as_deref()
                        .is_none_or(|args| args.get().starts_with('{')) =>
                {
                    return Action::Call(target, call);
                }
                _ => ErrorKind::InvalidParams,
            },
            _ => ErrorKind::MethodNotFound,
        };
        Action::Send(Reply::error(Some(target.id), error.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incoming(session: &mut Session, line: &str) -> Action {
        session.receive(line.as_bytes(), |_| false, None, Vec::new)
    }

    #[test]
    fn modern_ids_survive_without_rounding_and_notifications_do_not_authorize_calls() {
        let mut session = Session::default();
        let id = "18446744073709551615000000000000000000001";
        let call = r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"test","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}"#;
        assert!(matches!(incoming(&mut session, call), Action::Ignore));
        let line = call.replacen('{', &format!("{{\"id\":{id},"), 1);
        let Action::Call(target, _) = incoming(&mut session, &line) else {
            panic!("request")
        };
        assert!(target.matches(&RawValue::from_string(id.to_owned()).expect("integer")));
        assert!(!target.matches(&RawValue::from_string(format!("\"{id}\"")).expect("string")));
        let reply = target.answer(Ok(ToolResult::text("result".into(), false)));
        let bytes = String::from_utf8(reply.bytes().expect("encoded")).expect("utf8");
        assert!(bytes.contains(&format!("\"id\":{id},")));
    }

    #[test]
    fn duplicate_metadata_and_invalid_cancellations_cannot_reach_the_host() {
        let mut session = Session::default();
        let duplicate = r#"{"jsonrpc":"2.0","id":"dup","method":"tools/call","params":{"name":"test","_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/protocolVersion":"2099-01-01","io.modelcontextprotocol/clientCapabilities":{}}}}"#;
        assert!(matches!(
            incoming(&mut session, duplicate),
            Action::Send(Reply::Error { .. })
        ));
        let invalid = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"_meta":{"io.modelcontextprotocol/clientCapabilities":{}}}}"#;
        assert!(matches!(incoming(&mut session, invalid), Action::Ignore));
    }
}
