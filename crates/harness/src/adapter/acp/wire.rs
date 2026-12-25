//! The lines of the Agent Client Protocol, as far as they are read, and those written. Every field
//! is read on its own: one that is missing or of another type is not there, and the rest counts.

use super::options::Options;
use super::part::StepState;
use super::turn::Voice;
use serde::de::{Deserialize, DeserializeOwned, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::{self, Formatter};
use std::marker::PhantomData;

/// The longest request id that is sent back.
pub(super) const MAX_REQUEST_ID: usize = 256;
/// A request that is told apart from an unknown one even when its id is too long.
pub(super) const PERMISSION: &str = "session/request_permission";
/// Likewise, a question.
pub(super) const ELICITATION: &str = "elicitation/create";
/// The error every tool gives when nobody is signed in.
pub(in crate::adapter) const SIGN_IN: i64 = -32000;
/// Said of a reply that has neither an error nor a result that can be read.
pub(in crate::adapter) const UNREADABLE: &str = "도구의 답을 읽지 못했습니다.";

pub(super) type Fields = BTreeMap<String, Box<RawValue>>;

pub(in crate::adapter) struct ErrorReply {
    pub code: i64,
    pub message: String,
    pub data: Option<Box<RawValue>>,
    /// The result is `null`, which is all some tools say when they opened a conversation again:
    /// every field of that reply may be left out.
    pub empty: bool,
}

impl ErrorReply {
    fn unreadable() -> Self {
        Self {
            code: 0,
            message: UNREADABLE.into(),
            data: None,
            empty: false,
        }
    }
}

/// A line of the tool that is acted on.
pub(super) enum Message {
    /// `id` goes back exactly as it came.
    Request {
        id: Box<RawValue>,
        method: String,
        params: Option<Box<RawValue>>,
        /// The id is longer than what is kept.
        long: bool,
    },
    /// Any other notification: it may be one of the tool's own.
    Notification {
        method: String,
        params: Box<RawValue>,
    },
    /// `$/cancel_request`: the tool takes back a request of its own.
    Cancel { id: Box<RawValue> },
    /// To the request of ours with this number.
    Reply {
        id: u64,
        result: Result<Box<RawValue>, ErrorReply>,
    },
    /// A `session/update` of the conversation `session`.
    Update {
        session: Option<String>,
        update: Update,
    },
    /// Nothing is done about it.
    Other,
}

/// What one `session/update` says, as far as it is acted on.
pub(super) enum Update {
    Chunk {
        voice: Voice,
        message: Option<String>,
        content: Content,
    },
    /// `tool_call` and `tool_call_update`.
    Call(Box<ToolCall>),
    Plan(Vec<(String, StepState)>),
    Compaction {
        status: Option<String>,
        error: Option<String>,
    },
    Info {
        meta: Option<Box<RawValue>>,
    },
    Usage {
        used: u64,
        size: Option<u64>,
        meta: Option<Box<RawValue>>,
    },
    Commands(Vec<AvailableCommand>),
    /// `config_option_update`: all the options.
    Options(Vec<Box<RawValue>>),
    /// `current_mode_update`.
    Mode(String),
}

/// One line about a tool call. What it does not say is as it was.
#[derive(Clone, Default)]
pub(super) struct ToolCall {
    /// A `tool_call`, not an update.
    pub new: bool,
    pub id: String,
    pub name: Option<String>,
    pub title: Option<String>,
    pub status: Option<String>,
    /// `rawInput` only: some tools write the same elsewhere too.
    pub input: Option<Map<String, Value>>,
    pub output: Option<Value>,
    /// The texts of its `content`.
    pub said: Vec<String>,
    pub diffs: Vec<ToolDiff>,
}

#[derive(Clone)]
pub(super) struct ToolDiff {
    pub path: String,
    /// `None` for a new file.
    pub old: Option<String>,
    pub new: String,
}

fn call(fields: &Fields, new: bool) -> Option<ToolCall> {
    let mut said = Vec::new();
    let mut diffs = Vec::new();
    let content: Vec<Box<RawValue>> = field(fields, "content").unwrap_or_default();
    for part in content.iter().filter_map(|part| read::<Fields>(part)) {
        match field::<String>(&part, "type").as_deref() {
            Some("content") => said.extend(field::<String>(&object(&part, "content"), "text")),
            Some("diff") => {
                let path = field(&part, "path");
                let new = field(&part, "newText");
                if let (Some(path), Some(new)) = (path, new) {
                    let old = field(&part, "oldText");
                    diffs.push(ToolDiff { path, old, new });
                }
            }
            _ => {}
        }
    }
    Some(ToolCall {
        new,
        id: field(fields, "toolCallId")?,
        name: field(fields, "name"),
        title: field(fields, "title"),
        status: field(fields, "status"),
        input: field(fields, "rawInput"),
        output: field(fields, "rawOutput"),
        said,
        diffs,
    })
}

/// The content of a chunk.
pub(super) enum Content {
    Text(String),
    /// The name of its type.
    Other(String),
}

pub(in crate::adapter) struct AvailableCommand {
    pub name: String,
    pub description: String,
}

/// An `update` of a `session/update` that came by another way.
pub(super) fn update_of(raw: &RawValue) -> Option<Update> {
    update(read(raw)?)
}

fn update(mut fields: Fields) -> Option<Update> {
    let kind: String = field(&fields, "sessionUpdate")?;
    let chunk = |voice| {
        let content: Fields = field(&fields, "content")?;
        let name: String = field(&content, "type").unwrap_or_default();
        let content = match name.as_str() {
            "text" => Content::Text(field(&content, "text")?),
            _ => Content::Other(name),
        };
        Some(Update::Chunk {
            voice,
            message: field(&fields, "messageId"),
            content,
        })
    };
    match kind.as_str() {
        "agent_message_chunk" => chunk(Voice::Answer),
        "agent_thought_chunk" => chunk(Voice::Thinking),
        "tool_call" => Some(Update::Call(Box::new(call(&fields, true)?))),
        "tool_call_update" => Some(Update::Call(Box::new(call(&fields, false)?))),
        "plan" => {
            let entries: Vec<Box<RawValue>> = field(&fields, "entries")?;
            let entries = entries.iter().filter_map(|entry| {
                let entry: Fields = read(entry)?;
                let status: Option<String> = field(&entry, "status");
                let state = StepState::of(status.as_deref());
                Some((field(&entry, "content")?, state))
            });
            Some(Update::Plan(entries.collect()))
        }
        "compaction_update" => Some(Update::Compaction {
            status: field(&fields, "status"),
            // A text, or an object that has one.
            error: field(&fields, "error").or_else(|| field(&object(&fields, "error"), "message")),
        }),
        "session_info_update" => Some(Update::Info {
            meta: fields.remove("_meta"),
        }),
        "usage_update" => Some(Update::Usage {
            used: field(&fields, "used")?,
            size: field(&fields, "size"),
            meta: fields.remove("_meta"),
        }),
        "available_commands_update" => {
            let commands: Vec<Box<RawValue>> = field(&fields, "availableCommands")?;
            let commands = commands.iter().filter_map(|command| {
                let command: Fields = read(command)?;
                Some(AvailableCommand {
                    name: field(&command, "name")?,
                    description: field(&command, "description").unwrap_or_default(),
                })
            });
            Some(Update::Commands(commands.collect()))
        }
        "config_option_update" => Some(Update::Options(field(&fields, "configOptions")?)),
        "current_mode_update" => Some(Update::Mode(field(&fields, "currentModeId")?)),
        _ => None,
    }
}

pub(super) fn read<T: DeserializeOwned>(raw: &RawValue) -> Option<T> {
    serde_json::from_str(raw.get()).ok()
}

pub(super) fn field<T: DeserializeOwned>(fields: &Fields, name: &str) -> Option<T> {
    fields.get(name).and_then(|raw| read(raw))
}

fn object(fields: &Fields, name: &str) -> Fields {
    field(fields, name).unwrap_or_default()
}

/// `None` for what is not one JSON object.
pub(super) fn parse(line: &[u8]) -> Option<Message> {
    let fields = serde_json::from_slice(line).ok()?;
    Some(known(fields).unwrap_or(Message::Other))
}

fn known(mut fields: Fields) -> Option<Message> {
    if fields.contains_key("method") {
        let method: String = field(&fields, "method")?;
        let Some(id) = fields.remove("id") else {
            if method == "$/cancel_request" {
                let id = object(&fields, "params").remove("requestId")?;
                return Some(Message::Cancel { id });
            }
            if method != "session/update" {
                let params = fields.remove("params")?;
                return Some(Message::Notification { method, params });
            }
            let params = object(&fields, "params");
            let session = field(&params, "sessionId");
            let update = update(field(&params, "update")?)?;
            return Some(Message::Update { session, update });
        };
        // Text or a number. The limit is on the id itself, without quotes and escapes.
        let length = match id.get().as_bytes().first() {
            Some(b'"') => read::<String>(&id)?.len(),
            Some(b'-' | b'0'..=b'9') => id.get().len(),
            _ => return None,
        };
        let long = length > MAX_REQUEST_ID;
        // Too long to keep for later, so what does not ask the user gets nothing.
        let asks = method == PERMISSION || method == ELICITATION;
        return (!long || asks).then(|| Message::Request {
            id,
            method,
            params: fields.remove("params"),
            long,
        });
    }
    let id = field(&fields, "id")?;
    let error = fields.remove("error").filter(|raw| raw.get() != "null");
    let result = match error {
        Some(error) => Err(
            read::<Fields>(&error).map_or_else(ErrorReply::unreadable, |error| ErrorReply {
                code: field(&error, "code").unwrap_or_default(),
                message: field(&error, "message").unwrap_or_default(),
                data: error.get("data").cloned(),
                empty: false,
            }),
        ),
        None => match fields.remove("result") {
            Some(raw) if raw.get().starts_with('{') => Ok(raw),
            raw => Err(ErrorReply {
                empty: raw.is_some_and(|raw| raw.get() == "null"),
                ..ErrorReply::unreadable()
            }),
        },
    };
    Some(Message::Reply { id, result })
}

/// What a `session/request_permission` asks.
pub(super) struct PermissionRequest {
    /// `id` is empty when the request names none.
    pub call: ToolCall,
    /// Something of it is there and cannot be read, or is of a kind that is not shown.
    pub unreadable: bool,
    /// The texts of its `content`.
    pub texts: Vec<String>,
    /// The paths of its `locations` for registered tools and unnamed calls.
    pub places: Vec<String>,
    /// The `_meta` of its `toolCall`.
    pub meta: Option<Box<RawValue>>,
    pub options: Options,
}

/// A field that may be left out. One of another type says that not everything was read.
fn optional<T: DeserializeOwned>(fields: &Fields, name: &str, unreadable: &mut bool) -> Option<T> {
    let raw = fields.get(name).filter(|raw| raw.get() != "null")?;
    let read = read(raw);
    *unreadable |= read.is_none();
    read
}

pub(super) fn permission(params: Option<&RawValue>, registered: bool) -> PermissionRequest {
    let params: Fields = params.and_then(read).unwrap_or_default();
    let mut unreadable = false;
    let tool: Option<Fields> = optional(&params, "toolCall", &mut unreadable);
    unreadable |= tool.is_none();
    let tool = tool.unwrap_or_default();
    let mut call = ToolCall {
        id: optional(&tool, "toolCallId", &mut unreadable).unwrap_or_default(),
        name: optional(&tool, "name", &mut unreadable),
        title: optional(&tool, "title", &mut unreadable),
        // Its item takes it as an update of a call that has not started.
        status: Some("pending".into()),
        input: optional(&tool, "rawInput", &mut unreadable),
        ..ToolCall::default()
    };
    let mut texts = Vec::new();
    let content: Vec<Box<RawValue>> =
        optional(&tool, "content", &mut unreadable).unwrap_or_default();
    for part in &content {
        let part: Fields = read(part).unwrap_or_default();
        match field::<String>(&part, "type").as_deref() {
            Some("content") => {
                let content = object(&part, "content");
                let text = field::<String>(&content, "type")
                    .filter(|kind| kind == "text")
                    .and_then(|_| field::<String>(&content, "text"));
                unreadable |= text.is_none();
                texts.extend(text);
            }
            Some("diff") => {
                let old = optional(&part, "oldText", &mut unreadable);
                match (field(&part, "path"), field(&part, "newText")) {
                    (Some(path), Some(new)) => call.diffs.push(ToolDiff { path, old, new }),
                    _ => unreadable = true,
                }
            }
            _ => unreadable = true,
        }
    }
    // A registered tool's name does not tell us where it will act.
    let places = if registered || call.name.is_none() {
        optional::<Vec<Fields>>(&tool, "locations", &mut unreadable).unwrap_or_default()
    } else {
        Vec::new()
    };
    let path = |p: &Fields| field::<String>(p, "path").filter(|path| !path.trim().is_empty());
    let places: Vec<_> = places.iter().map(path).collect();
    unreadable |= places.contains(&None);
    PermissionRequest {
        options: Options::read(&params),
        call,
        unreadable,
        texts,
        places: places.into_iter().flatten().collect(),
        meta: tool.get("_meta").cloned(),
    }
}

/// A JSON object in the order it was written.
pub struct Ordered<T>(pub Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Ordered<T>;

            fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered<T>, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// What an `elicitation/create` with a form asks.
pub(super) struct FormRequest {
    pub call: String,
    pub message: String,
    pub properties: Vec<(String, Box<RawValue>)>,
    pub required: Vec<String>,
    /// Something of it is there and cannot be read.
    pub unreadable: bool,
}

/// `None` for another `mode`.
pub(super) fn form(params: Option<&RawValue>) -> Option<FormRequest> {
    let params: Fields = params.and_then(read).unwrap_or_default();
    if field::<String>(&params, "mode").as_deref() != Some("form") {
        return None;
    }
    let mut unreadable = false;
    let call = optional(&params, "toolCallId", &mut unreadable).unwrap_or_default();
    let message: Option<String> = optional(&params, "message", &mut unreadable);
    let schema: Option<Fields> = optional(&params, "requestedSchema", &mut unreadable);
    unreadable |= message.is_none() || schema.is_none();
    let schema = schema.unwrap_or_default();
    let properties: Option<Ordered<Box<RawValue>>> =
        optional(&schema, "properties", &mut unreadable);
    unreadable |= properties.is_none();
    let required = optional(&schema, "required", &mut unreadable);
    Some(FormRequest {
        call,
        message: message.unwrap_or_default(),
        properties: properties
            .map(|properties| properties.0)
            .unwrap_or_default(),
        required: required.unwrap_or_default(),
        unreadable,
    })
}

/// The conversation the params of a request name.
pub(super) fn session_of(params: Option<&RawValue>) -> Option<String> {
    field(&read::<Fields>(params?)?, "sessionId")
}

/// The reply to `initialize`.
pub(in crate::adapter) struct Initialized {
    /// Its title, or its name when it has none.
    pub name: Option<String>,
    pub version: Option<String>,
    pub protocol: Option<u64>,
    /// It takes `session/load`.
    pub loads: bool,
    /// It takes `session/resume`.
    pub resumes: bool,
    pub meta: Option<Box<RawValue>>,
    pub agent_meta: Option<Box<RawValue>>,
}

impl Initialized {
    pub(super) fn read(result: &RawValue) -> Self {
        let mut fields: Fields = read(result).unwrap_or_default();
        let mut capabilities = object(&fields, "agentCapabilities");
        let agent = object(&fields, "agentInfo");
        let named =
            |field_name| field::<String>(&agent, field_name).filter(|name| !name.trim().is_empty());
        let session = object(&capabilities, "sessionCapabilities");
        Self {
            name: named("title").or_else(|| named("name")),
            version: field(&agent, "version"),
            protocol: field(&fields, "protocolVersion"),
            loads: field(&capabilities, "loadSession").unwrap_or_default(),
            resumes: field::<Fields>(&session, "resume").is_some(),
            meta: fields.remove("_meta"),
            agent_meta: capabilities.remove("_meta"),
        }
    }
}

/// The reply to `session/new`, `session/resume` or `session/load`.
#[derive(Default)]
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

/// The reply to `session/prompt`.
pub(super) struct PromptReply {
    pub stop_reason: Option<String>,
    pub usage: Option<Usage>,
}

/// What one reply counted. `input` is what was not in the cache.
pub(super) struct Usage {
    pub input: u64,
    pub output: u64,
    pub thought: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total: Option<u64>,
}

impl PromptReply {
    pub(super) fn read(result: &RawValue) -> Self {
        let fields: Fields = read(result).unwrap_or_default();
        let usage = field::<Fields>(&fields, "usage").map(|usage| {
            let count = |name| field(&usage, name).unwrap_or_default();
            Usage {
                input: count("inputTokens"),
                output: count("outputTokens"),
                thought: count("thoughtTokens"),
                cache_read: count("cachedReadTokens"),
                cache_write: count("cachedWriteTokens"),
                total: field(&usage, "totalTokens"),
            }
        });
        Self {
            stop_reason: field(&fields, "stopReason"),
            usage,
        }
    }
}

/// The reply to `session/list`.
pub(super) struct Listed {
    /// The folder of each entry that has the id asked about, `None` when the entry does not say.
    pub folders: Vec<Option<String>>,
    /// The list was read and nothing comes after it.
    pub complete: bool,
    pub next: Option<String>,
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
        let next = field(&fields, "nextCursor");
        Self {
            folders,
            complete,
            next,
        }
    }
}

pub(super) fn request(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// A line nothing is replied to.
pub(super) fn notification(method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

/// What became of a steering request, in the tool's word.
pub(super) fn outcome(result: &RawValue) -> Option<String> {
    field(&read::<Fields>(result)?, "outcome")
}

/// The reply to a request of the tool. `id` is its JSON.
pub(super) fn result(id: &str, result: &Value) -> String {
    // Put together by hand so that the id stays as the tool wrote it.
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)
}

/// The reply to a request of the tool that Devbox does not answer otherwise.
pub(super) fn not_supported(id: &RawValue) -> String {
    let error = json!({"code": -32601, "message": "Not supported"});
    // Put together by hand so that the id stays as the tool wrote it.
    format!(r#"{{"jsonrpc":"2.0","id":{},"error":{error}}}"#, id.get())
}
