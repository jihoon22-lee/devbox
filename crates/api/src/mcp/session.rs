//! One session owns both message ids and delivery. A failed call is never reissued.
use super::{
    McpEvent, McpInput, McpList, http,
    mirror::{Catalog, Headers},
    stdio,
    wire::{self, INIT, PROBE, Packet, Reply},
};
use crate::ApiError;
use crate::realtime::ws::Lines;
use crate::redact::Redaction;
use bytes::Bytes;
use devbox_protocol::stream::StreamTx;
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};

const MAX_ID_BYTES: usize = 128;
const MAX_ARGUMENTS_BYTES: usize = 1024 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;

pub(crate) enum Prepared {
    Stdio(stdio::Plan),
    Http(http::Plan),
}

pub(crate) struct Session {
    pub(crate) transport: Prepared,
    pub(crate) tx: StreamTx,
    pub(crate) input: mpsc::Receiver<Bytes>,
    pub(crate) redaction: Redaction,
    pub(crate) _permit: tokio::sync::OwnedSemaphorePermit,
}

enum Conn {
    Stdio(Box<stdio::Child>),
    Http(Box<http::Http>),
}

impl Conn {
    async fn send(
        &mut self,
        message: &Value,
        headers: Headers,
        tx: &StreamTx,
        redaction: &mut Redaction,
    ) -> Result<(), ApiError> {
        match self {
            Self::Stdio(child) => child.send(message),
            Self::Http(http) => http.send(message, headers, tx, redaction).await,
        }
    }
    async fn recv(&mut self, redaction: &mut Redaction) -> Result<Option<Packet>, ApiError> {
        match self {
            Self::Stdio(child) => {
                let packet = child
                    .recv()
                    .await?
                    .as_deref()
                    .map(wire::decode)
                    .transpose()?;
                if let Some(Packet::Reply(rpc, _)) = &packet
                    && child.pending(*rpc)
                {
                    return Err(ApiError::mcp("protocol"));
                }
                Ok(packet)
            }
            Self::Http(http) => http.recv(redaction).await,
        }
    }
    async fn close(self) {
        match self {
            Conn::Stdio(c) => c.shutdown().await,
            Conn::Http(h) => h.close().await,
        }
    }
}

pub(crate) async fn write(tx: &StreamTx, event: &McpEvent) -> Result<(), crate::events::Closed> {
    let mut line = serde_json::to_vec(event).map_err(|_| crate::events::Closed)?;
    line.push(b'\n');
    tx.write(&line).await.map_err(|_| crate::events::Closed)
}

fn failed(error: &ApiError) -> McpEvent {
    McpEvent::Failed {
        error: devbox_protocol::to_wire(error),
    }
}

/// 화면 입력 → (요청 메서드, params). 잘못된 인자는 보내지 않고 그 id의 오류로 돌려준다.
fn request(input: &McpInput) -> Result<(&'static str, Value), (i64, &'static str)> {
    let arguments = |text: &str| -> Result<Value, (i64, &'static str)> {
        if text.len() > MAX_ARGUMENTS_BYTES {
            return Err((-32602, "arguments_too_large"));
        }
        match serde_json::from_str::<Value>(text) {
            Ok(value @ Value::Object(_)) => Ok(value),
            _ => Err((-32602, "arguments_json")),
        }
    };
    let text = |t: &str| {
        if t.len() > MAX_TEXT_BYTES {
            Err((-32602, "too_long"))
        } else {
            Ok(())
        }
    };
    Ok(match input {
        McpInput::Cancel { .. } => return Err((-32600, "cancel")),
        McpInput::List { what, cursor, .. } => {
            let method = match what {
                McpList::Tools => "tools/list",
                McpList::Resources => "resources/list",
                McpList::Prompts => "prompts/list",
            };
            match cursor {
                Some(c) => {
                    text(c)?;
                    (method, json!({ "cursor": c }))
                }
                None => (method, json!({})),
            }
        }
        McpInput::Call {
            name,
            arguments_json,
            ..
        } => {
            text(name)?;
            (
                "tools/call",
                json!({ "name": name, "arguments": arguments(arguments_json)? }),
            )
        }
        McpInput::Read { uri, .. } => {
            text(uri)?;
            ("resources/read", json!({ "uri": uri }))
        }
        McpInput::GetPrompt {
            name,
            arguments_json,
            ..
        } => {
            text(name)?;
            (
                "prompts/get",
                json!({ "name": name, "arguments": arguments(arguments_json)? }),
            )
        }
    })
}

fn ui_id(input: &McpInput) -> &str {
    match input {
        McpInput::List { id, .. }
        | McpInput::Call { id, .. }
        | McpInput::Read { id, .. }
        | McpInput::GetPrompt { id, .. }
        | McpInput::Cancel { id } => id,
    }
}

struct Pending {
    id: String,
    deadline: Instant,
    method: &'static str,
    epoch: i64,
}

struct Driver<'a> {
    tx: &'a StreamTx,
    redaction: Redaction,
    next: i64,
    pending: HashMap<i64, Pending>,
    modern: bool,
    catalog: Catalog,
}
impl Driver<'_> {
    async fn emit(&self, event: McpEvent) -> Result<(), ApiError> {
        write(self.tx, &event)
            .await
            .map_err(|_| ApiError::network("cancelled"))
    }

    fn shown(&self, value: &Value) -> String {
        self.redaction.redactor.text(&value.to_string())
    }

    async fn send(&mut self, conn: &mut Conn, message: &Value) -> Result<(), ApiError> {
        conn.send(message, vec![], self.tx, &mut self.redaction)
            .await
    }

    async fn dispatch(
        &mut self,
        conn: &mut Conn,
        packet: Packet,
    ) -> Result<Option<(i64, Reply)>, ApiError> {
        match packet {
            Packet::Reply(id, result) => Ok(Some((id, result))),
            Packet::Notification => Ok(None),
            Packet::Request(id, method) => {
                if self.modern {
                    return Err(ApiError::mcp("protocol"));
                }
                let reply = if method == "ping" {
                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                } else {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"method not supported"}})
                };
                self.send(conn, &reply).await?;
                Ok(None)
            }
        }
    }

    async fn wait(&mut self, conn: &mut Conn, id: i64) -> Result<Option<Reply>, ApiError> {
        let may_timeout = id == PROBE && matches!(conn, Conn::Stdio(_));
        let deadline = Instant::now()
            + if may_timeout {
                Duration::from_secs(3)
            } else {
                super::REQUEST_TIMEOUT
            };
        loop {
            let packet =
                match tokio::time::timeout_at(deadline, conn.recv(&mut self.redaction)).await {
                    Ok(packet) => packet?.ok_or_else(|| ApiError::mcp("closed"))?,
                    Err(_) if may_timeout => return Ok(None),
                    Err(_) => return Err(ApiError::network("timeout")),
                };
            if let Some((rpc, reply)) = self.dispatch(conn, packet).await? {
                if rpc == id {
                    return Ok(Some(reply));
                }
                if id != INIT || rpc != PROBE {
                    return Err(ApiError::mcp("protocol"));
                }
            }
        }
    }

    async fn initialize(&mut self, conn: &mut Conn) -> Result<(), ApiError> {
        self.send(
            conn,
            &wire::request(PROBE, "server/discover", json!({}), true),
        )
        .await?;
        let result = match self.wait(conn, PROBE).await? {
            Some(Ok(result)) => result,
            Some(Err(error)) if wire::modern_error(error.code) => {
                return Err(ApiError::mcp(if error.code == -32022 {
                    "protocol_version"
                } else {
                    "protocol"
                }));
            }
            _ => {
                self.modern = false;
                self.send(conn, &wire::initialize()).await?;
                self.wait(conn, INIT)
                    .await?
                    .and_then(Result::ok)
                    .ok_or_else(|| ApiError::mcp("initialize"))?
            }
        };
        let (version, info) = wire::server(&result, self.modern)?;
        if let Conn::Http(h) = conn {
            h.set_protocol(version);
        }
        if !self.modern {
            self.send(
                conn,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            )
            .await?;
        }
        let text = |value: &Value| self.redaction.redactor.text(value.as_str().unwrap_or(""));
        self.emit(McpEvent::Ready {
            server_name: text(&info["name"]),
            server_version: text(&info["version"]),
            protocol_version: self.redaction.redactor.text(version),
            capabilities_json: self.shown(&result["capabilities"]),
        })
        .await
    }

    async fn cancel(&mut self, conn: &mut Conn, rpc: i64) -> Result<(), ApiError> {
        if let Conn::Stdio(child) = conn
            && child.withdraw(rpc)?
        {
            return Ok(());
        }
        if let Conn::Http(h) = conn {
            h.cancel(rpc);
            if self.modern {
                return Ok(());
            }
        }
        self.send(conn, &wire::cancelled(rpc, self.modern)).await
    }
    async fn input(&mut self, conn: &mut Conn, line: &[u8]) -> Result<(), ApiError> {
        let input: McpInput =
            serde_json::from_slice(line).map_err(|_| ApiError::input("input", "parse"))?;
        let id = ui_id(&input).to_owned();
        if id.is_empty() || id.len() > MAX_ID_BYTES {
            return Err(ApiError::input("input", "id"));
        }
        let refuse = |code: i64, message: &str| McpEvent::Error {
            id: id.clone(),
            code,
            message: message.into(),
        };

        if matches!(input, McpInput::Cancel { .. }) {
            if let Some((&rpc, _)) = self.pending.iter().find(|(_, pending)| pending.id == id) {
                self.pending.remove(&rpc);
                self.cancel(conn, rpc).await?;
                self.emit(McpEvent::Cancelled { id }).await?;
            }
            return Ok(());
        }
        if self.pending.values().any(|pending| pending.id == id) {
            // An error carrying this ID would incorrectly settle the original.
            return Ok(());
        }
        if self.pending.len() >= super::MAX_PENDING {
            return self.emit(refuse(-32000, "too_many_pending")).await;
        }
        let (method, params) = match request(&input) {
            Ok(value) => value,
            Err((code, message)) => return self.emit(refuse(code, message)).await,
        };
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| ApiError::mcp("protocol"))?;
        let rpc = self.next;
        let headers = if self.modern && matches!(conn, Conn::Http(_)) {
            if method == "tools/list" && params.get("cursor").is_none() {
                self.catalog.reset(rpc);
            }
            match self.catalog.headers(method, &params) {
                Ok(headers) => headers,
                Err(message) => return self.emit(refuse(-32602, message)).await,
            }
        } else {
            vec![]
        };
        self.pending.insert(
            rpc,
            Pending {
                id,
                deadline: Instant::now() + super::REQUEST_TIMEOUT,
                method,
                epoch: self.catalog.epoch,
            },
        );
        conn.send(
            &wire::request(rpc, method, params, self.modern),
            headers,
            self.tx,
            &mut self.redaction,
        )
        .await
    }

    async fn response(&mut self, rpc: i64, reply: Reply, http: bool) -> Result<(), ApiError> {
        let Some(Pending {
            id, method, epoch, ..
        }) = self.pending.remove(&rpc)
        else {
            // A cancelled or timed-out request can still receive a late response on stdio.
            if rpc > self.next || rpc < PROBE {
                return Err(ApiError::mcp("protocol"));
            }
            return Ok(());
        };
        let event = match reply {
            Ok(mut result) => {
                if self.modern {
                    match wire::complete(method, &result) {
                        Ok(()) => {}
                        Err("input_required") => {
                            return self
                                .emit(McpEvent::Error {
                                    id,
                                    code: -32000,
                                    message: "input_required".into(),
                                })
                                .await;
                        }
                        Err(_) => return Err(ApiError::mcp("protocol")),
                    }
                    if http && method == "tools/list" {
                        if epoch != self.catalog.epoch {
                            return self
                                .emit(McpEvent::Error {
                                    id,
                                    code: -32602,
                                    message: "tool_list_changed".into(),
                                })
                                .await;
                        }
                        self.catalog.record(&mut result);
                    }
                }
                McpEvent::Result {
                    id,
                    json: self.shown(&result),
                }
            }
            Err(error) => {
                if self.modern && http && error.code == -32020 {
                    self.catalog.reset(-rpc);
                }
                McpEvent::Error {
                    id,
                    code: error.code,
                    message: self.redaction.redactor.text(&error.message),
                }
            }
        };
        self.emit(event).await
    }

    async fn drive(
        &mut self,
        conn: &mut Conn,
        input: &mut mpsc::Receiver<Bytes>,
    ) -> Result<(), ApiError> {
        self.initialize(conn).await?;
        let mut lines = Lines::default();
        let mut input_open = true;
        let http = matches!(conn, Conn::Http(_));
        loop {
            let deadline = self.pending.values().map(|pending| pending.deadline).min();
            tokio::select! {
                chunk=input.recv(),if input_open=>{
                    let Some(chunk)=chunk else{input_open=false;continue;};
                    for line in lines.push(&chunk)?{self.input(conn,&line).await?;}
                }
                next=conn.recv(&mut self.redaction)=>{
                    let Some(packet)=next? else{
                        if !self.pending.is_empty(){return Err(ApiError::mcp("closed"));}
                        return self.emit(McpEvent::Closed).await;
                    };
                    if let Some((rpc,reply))=self.dispatch(conn,packet).await?{
                        self.response(rpc,reply,http).await?;
                    }
                }
                _=tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)),if deadline.is_some()=>{
                    let now=Instant::now();
                    let late:Vec<i64>=self.pending.iter().filter(|(_,p)|p.deadline<=now).map(|(k,_)|*k).collect();
                    for rpc in late {
                        if let Some(pending)=self.pending.remove(&rpc){
                            self.cancel(conn,rpc).await?;
                            self.emit(McpEvent::Error{id:pending.id,code:-32001,message:"timeout".into()}).await?;
                        }
                    }
                }
            }
        }
    }
}
pub(crate) async fn run(s: Session) {
    let started = std::time::Instant::now();
    let Session {
        transport,
        tx,
        mut input,
        redaction,
        _permit,
    } = s;
    let closed = tx.closed();
    let conn = match transport {
        Prepared::Stdio(plan) => stdio::spawn(&plan).map(|c| Conn::Stdio(Box::new(c))),
        Prepared::Http(plan) => Ok(Conn::Http(Box::new(http::Http::new(plan)))),
    };
    let mut conn = match conn {
        Ok(conn) => conn,
        Err(error) => {
            let _ = write(&tx, &failed(&error)).await;
            tx.finish().await;
            return;
        }
    };
    let mut driver = Driver {
        tx: &tx,
        redaction,
        next: 0,
        modern: true,
        catalog: Catalog::default(),
        pending: HashMap::new(),
    };
    let outcome = tokio::select! {
        biased;
        _ = closed.cancelled() => "cancelled",
        r = driver.drive(&mut conn, &mut input) => match r {
            Ok(()) => "closed",
            Err(error) => {
                let _ = write(&tx, &failed(&error)).await;
                "failed"
            }
        },
    };
    conn.close().await;
    tx.finish().await;
    tracing::debug!(
        method = "api.mcp_connect",
        elapsed_ms = started.elapsed().as_millis() as u64,
        outcome
    );
}
