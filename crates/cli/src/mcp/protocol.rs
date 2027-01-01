//! External MCP wire types. Raw JSON is retained only for IDs and passthrough fields.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Default)]
pub enum RequestId {
    #[default]
    Missing,
    Present(Box<RawValue>),
}
fn request_id<'de, D: Deserializer<'de>>(de: D) -> Result<RequestId, D::Error> {
    let raw = Box::<RawValue>::deserialize(de)?;
    let text = raw.get().trim();
    let integer = text.strip_prefix('-').unwrap_or(text);
    if !(integer.bytes().all(|c| c.is_ascii_digit()) && !integer.is_empty()
        || text.starts_with('"') && serde_json::from_str::<String>(text).is_ok())
    {
        return Err(serde::de::Error::custom("id must be an integer or string"));
    }
    Ok(RequestId::Present(raw))
}
pub(super) fn present_raw<'de, D: Deserializer<'de>>(
    de: D,
) -> Result<Option<Box<RawValue>>, D::Error> {
    Box::<RawValue>::deserialize(de).map(Some)
}
#[derive(Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    #[serde(default, deserialize_with = "request_id")]
    pub id: RequestId,
    pub method: String,
    #[serde(default, deserialize_with = "present_raw")]
    pub params: Option<Box<RawValue>>,
    // Per-request metadata belongs inside params, not alongside method.
    #[serde(rename = "_meta", default, deserialize_with = "present_raw")]
    pub misplaced_meta: Option<Box<RawValue>>,
}

impl Request {
    pub fn parse(line: &[u8]) -> Result<Self, ErrorKind> {
        // Distinguish malformed JSON from an invalid envelope.
        let raw = serde_json::from_slice::<&RawValue>(line).map_err(|_| ErrorKind::Parse)?;
        if !raw.get().starts_with('{') {
            return Err(ErrorKind::InvalidRequest);
        }
        let request: Self =
            serde_json::from_str(raw.get()).map_err(|_| ErrorKind::InvalidRequest)?;
        if request.jsonrpc != "2.0" {
            return Err(ErrorKind::InvalidRequest);
        }
        Ok(request)
    }
}

#[derive(Clone, Copy)]
pub enum ErrorKind {
    Parse,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    Internal,
}
#[derive(Serialize)]
pub struct RpcError {
    code: i32,
    message: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<VersionError>,
}
#[derive(Serialize)]
struct VersionError {
    requested: String,
    supported: &'static [&'static str],
}
impl RpcError {
    pub(super) fn unsupported(requested: String) -> Self {
        Self {
            code: -32022,
            message: "지원하지 않는 MCP 버전입니다.",
            data: Some(VersionError {
                requested,
                supported: &SUPPORTED,
            }),
        }
    }
}
impl From<ErrorKind> for RpcError {
    fn from(kind: ErrorKind) -> Self {
        let (code, message) = match kind {
            ErrorKind::Parse => (-32700, "JSON 요청을 읽을 수 없습니다."),
            ErrorKind::InvalidRequest => (-32600, "JSON-RPC 요청 형식이 맞지 않습니다."),
            ErrorKind::MethodNotFound => (-32601, "이 기능을 사용할 수 없습니다."),
            ErrorKind::InvalidParams => (-32602, "요청의 입력값이 올바르지 않습니다."),
            ErrorKind::Internal => (-32603, "예상하지 못한 문제가 생겼습니다."),
        };
        Self {
            code,
            message,
            data: None,
        }
    }
}
#[derive(Serialize)]
#[serde(untagged)]
pub enum Reply {
    Success {
        jsonrpc: &'static str,
        id: Box<RawValue>,
        result: Box<RawValue>,
    },
    Error {
        jsonrpc: &'static str,
        id: Option<Box<RawValue>>,
        error: RpcError,
    },
}
impl Reply {
    pub(super) fn bytes(&self) -> std::io::Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
    pub async fn write(&self) -> std::io::Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&self.bytes()?).await?;
        stdout.flush().await
    }

    pub fn result(id: Box<RawValue>, result: Result<Box<RawValue>, RpcError>) -> Self {
        match result {
            Ok(result) => Self::Success {
                jsonrpc: "2.0",
                id,
                result,
            },
            Err(error) => Self::error(Some(id), error),
        }
    }
    pub fn error(id: Option<Box<RawValue>>, error: RpcError) -> Self {
        Self::Error {
            jsonrpc: "2.0",
            id,
            error,
        }
    }
}

pub type Object = BTreeMap<String, Box<RawValue>>;
fn object_field<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    de: D,
) -> Result<T, D::Error> {
    let raw = Box::<RawValue>::deserialize(de)?;
    params(Some(&raw)).map_err(|_| serde::de::Error::custom("field must be a valid object"))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialize {
    pub protocol_version: String,
    pub capabilities: Object,
    #[serde(deserialize_with = "object_field")]
    pub client_info: ClientInfo,
}
#[derive(Deserialize)]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialized {
    pub protocol_version: String,
    pub capabilities: Capabilities,
    pub server_info: ServerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<&'static str>,
}
#[derive(Serialize)]
pub struct Capabilities {
    pub tools: Empty,
}
#[derive(Serialize)]
pub struct ServerInfo {
    pub name: &'static str,
    pub version: &'static str,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListParams {
    #[serde(rename = "_meta", default)]
    pub _meta: Option<serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallParams {
    pub name: String,
    #[serde(default, deserialize_with = "present_raw")]
    pub arguments: Option<Box<RawValue>>,
    #[serde(rename = "_meta", default)]
    pub _meta: Option<serde::de::IgnoredAny>,
}

#[derive(Serialize)]
pub struct ToolList {
    pub tools: Vec<Tool>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: InputSchema,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputSchema {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub properties: BTreeMap<&'static str, PropertySchema>,
    pub required: Vec<&'static str>,
    pub additional_properties: bool,
}
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PropertySchema {
    String,
    Boolean,
    Integer { minimum: u32, maximum: u32 },
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub content: [TextContent; 1],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
}
#[derive(Serialize)]
pub struct TextContent {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub text: String,
}
impl ToolResult {
    pub fn error(message: &str) -> Self {
        Self::text(message.into(), true)
    }
    pub fn json(result: impl Serialize) -> Result<Self, RpcError> {
        Ok(Self::text(
            serde_json::to_string(&result).map_err(|_| RpcError::from(ErrorKind::Internal))?,
            false,
        ))
    }
    pub fn text(text: String, is_error: bool) -> Self {
        Self {
            content: [TextContent { kind: "text", text }],
            is_error,
        }
    }
}

pub fn params<T: serde::de::DeserializeOwned>(raw: Option<&RawValue>) -> Result<T, RpcError> {
    let raw = raw.ok_or_else(|| RpcError::from(ErrorKind::InvalidParams))?;
    // Serde structs accept positional arrays; MCP params/arguments must be objects.
    if !raw.get().trim_start().starts_with('{') {
        return Err(ErrorKind::InvalidParams.into());
    }
    serde_json::from_str(raw.get()).map_err(|_| ErrorKind::InvalidParams.into())
}
pub fn encode(result: impl Serialize) -> Result<Box<RawValue>, RpcError> {
    serde_json::value::to_raw_value(&result).map_err(|_| ErrorKind::Internal.into())
}

pub(super) const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const PRIOR: &str = "2025-06-18";
pub(super) const SUPPORTED: [&str; 3] = [MODERN, LEGACY, PRIOR];

pub fn initialize(
    raw: Option<&RawValue>,
    instructions: Option<&'static str>,
) -> Result<Box<RawValue>, RpcError> {
    let Initialize {
        protocol_version,
        capabilities: _capabilities,
        client_info,
    } = params(raw)?;
    let ClientInfo {
        name: _name,
        version: _version,
    } = client_info;
    encode(Initialized {
        // initialize always selects a legacy protocol, even if a caller proposes
        // an unknown version or one that uses per-request discovery instead.
        protocol_version: if protocol_version == PRIOR {
            PRIOR
        } else {
            LEGACY
        }
        .to_owned(),
        instructions,
        capabilities: Capabilities { tools: Empty {} },
        server_info: ServerInfo {
            name: "devbox",
            version: crate::VERSION,
        },
    })
}
