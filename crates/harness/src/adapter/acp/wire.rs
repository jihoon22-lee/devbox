//! The lines of the Agent Client Protocol, as far as they are read, and those written. Every field
//! is read on its own: one that is missing or of another type is not there, and the rest counts.

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The longest request id that is sent back.
const MAX_REQUEST_ID: usize = 256;
/// Said of a reply that has neither an error nor a result that can be read.
pub(in crate::adapter) const UNREADABLE: &str = "도구의 답을 읽지 못했습니다.";

type Fields = BTreeMap<String, Box<RawValue>>;

pub(in crate::adapter) struct ErrorReply {
    pub code: i64,
    pub message: String,
}

impl ErrorReply {
    fn unreadable() -> Self {
        Self {
            code: 0,
            message: UNREADABLE.into(),
        }
    }
}

/// A line of the tool that is acted on.
pub(super) enum Message {
    /// `id` goes back exactly as it came.
    Request { id: Box<RawValue>, method: String },
    /// To the request of ours with this number.
    Reply {
        id: u64,
        result: Result<Box<RawValue>, ErrorReply>,
    },
}

fn read<T: DeserializeOwned>(raw: &RawValue) -> Option<T> {
    serde_json::from_str(raw.get()).ok()
}

fn field<T: DeserializeOwned>(fields: &Fields, name: &str) -> Option<T> {
    fields.get(name).and_then(|raw| read(raw))
}

fn object(fields: &Fields, name: &str) -> Fields {
    field(fields, name).unwrap_or_default()
}

/// `None` for what is not one JSON object, and for what nothing is done about.
pub(super) fn parse(line: &[u8]) -> Option<Message> {
    let mut fields: Fields = serde_json::from_slice(line).ok()?;
    if fields.contains_key("method") {
        let method = field(&fields, "method")?;
        let id = fields.remove("id")?;
        // Text or a number. The limit is on the id itself, without quotes and escapes.
        let length = match id.get().as_bytes().first() {
            Some(b'"') => read::<String>(&id)?.len(),
            Some(b'-' | b'0'..=b'9') => id.get().len(),
            _ => return None,
        };
        return (length <= MAX_REQUEST_ID).then_some(Message::Request { id, method });
    }
    let id = field(&fields, "id")?;
    let error = fields.remove("error").filter(|raw| raw.get() != "null");
    let result = match error {
        Some(error) => Err(
            read::<Fields>(&error).map_or_else(ErrorReply::unreadable, |error| ErrorReply {
                code: field(&error, "code").unwrap_or_default(),
                message: field(&error, "message").unwrap_or_default(),
            }),
        ),
        None => fields
            .remove("result")
            .filter(|raw| raw.get().starts_with('{'))
            .ok_or_else(ErrorReply::unreadable),
    };
    Some(Message::Reply { id, result })
}

/// The reply to `initialize`.
pub(in crate::adapter) struct Initialized {
    pub version: Option<String>,
    pub protocol: Option<u64>,
    pub meta: Option<Box<RawValue>>,
    pub agent_meta: Option<Box<RawValue>>,
}

impl Initialized {
    pub(super) fn read(result: &RawValue) -> Self {
        let mut fields: Fields = read(result).unwrap_or_default();
        let mut capabilities = object(&fields, "agentCapabilities");
        Self {
            version: field(&object(&fields, "agentInfo"), "version"),
            protocol: field(&fields, "protocolVersion"),
            meta: fields.remove("_meta"),
            agent_meta: capabilities.remove("_meta"),
        }
    }
}

/// The reply to `session/new` or `session/resume`.
pub(in crate::adapter) struct SessionReply {
    pub session_id: Option<String>,
    pub config_options: Option<Vec<Box<RawValue>>>,
    pub models: Option<Box<RawValue>>,
}

impl SessionReply {
    pub(super) fn read(result: &RawValue) -> Self {
        let mut fields: Fields = read(result).unwrap_or_default();
        Self {
            session_id: field(&fields, "sessionId"),
            config_options: field(&fields, "configOptions"),
            models: fields.remove("models"),
        }
    }
}

/// The reply to `session/list`.
pub(super) struct Listed {
    /// The folder of each entry that has the id asked about, `None` when the entry does not say.
    pub folders: Vec<Option<String>>,
    /// The list was read and nothing comes after it.
    pub complete: bool,
}

impl Listed {
    pub(super) fn read(result: &RawValue, session: &str) -> Self {
        let fields: Fields = read(result).unwrap_or_default();
        let sessions: Option<Vec<Box<RawValue>>> = field(&fields, "sessions");
        let more = fields.get("nextCursor");
        let complete = sessions.is_some() && more.is_none_or(|cursor| cursor.get() == "null");
        let folders = sessions
            .unwrap_or_default()
            .iter()
            .filter_map(|entry| read::<Fields>(entry))
            .filter(|entry| field::<String>(entry, "sessionId").as_deref() == Some(session))
            .map(|entry| field(&entry, "cwd"))
            .collect();
        Self { folders, complete }
    }
}

pub(super) fn request(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// The reply to a request of the tool that Devbox does not answer otherwise.
pub(super) fn not_supported(id: &RawValue) -> String {
    let error = json!({"code": -32601, "message": "Not supported"});
    // Put together by hand so that the id stays as the tool wrote it.
    format!(r#"{{"jsonrpc":"2.0","id":{},"error":{error}}}"#, id.get())
}
