//! One session owns both message ids and delivery. A failed call is never reissued.
mod requests;

use super::{
    McpEvent, McpInput, McpList, McpViewEvent, McpViewInput,
    apps::{self, Apps, Flow, Job, Ticket},
    http,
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
    pub(crate) apps: bool,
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
    async fn recv(
        &mut self,
        redaction: &mut Redaction,
        apps: bool,
    ) -> Result<Option<Packet>, ApiError> {
        match self {
            Self::Stdio(child) => {
                let packet = child
                    .recv()
                    .await?
                    .as_deref()
                    .map(|bytes| wire::decode_for(bytes, apps))
                    .transpose()?;
                if let Some(Packet::Reply(rpc, _)) = &packet
                    && child.pending(*rpc)
                {
                    return Err(ApiError::mcp("protocol"));
                }
                Ok(packet)
            }
            Self::Http(http) => http.recv(redaction, apps).await,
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
        McpInput::View { .. } => return Err((-32600, "view_session")),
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
        | McpInput::View { id, .. }
        | McpInput::Call { id, .. }
        | McpInput::Read { id, .. }
        | McpInput::GetPrompt { id, .. }
        | McpInput::Cancel { id } => id,
    }
}

struct Pending {
    ticket: Ticket,
    tool: Option<String>,
    id: String,
    deadline: Instant,
    method: &'static str,
    epoch: i64,
}

struct Driver<'a> {
    apps: Option<Apps>,
    view_capable: bool,
    tx: &'a StreamTx,
    redaction: Redaction,
    next: i64,
    pending: HashMap<i64, Pending>,
    modern: bool,
    catalog: Catalog,
}
impl Driver<'_> {
    async fn emit(&self, event: McpEvent) -> Result<(), ApiError> {
        if let McpEvent::View { id, .. } = &event
            && serde_json::to_vec(&event)
                .map_err(|_| ApiError::mcp("encode"))?
                .len()
                >= apps::MAX_EVENT
        {
            return write(
                self.tx,
                &McpEvent::Error {
                    id: id.clone(),
                    code: -32001,
                    message: "view_too_large".into(),
                },
            )
            .await
            .map_err(|_| ApiError::network("cancelled"));
        }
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
            Packet::CatalogChanged => {
                self.invalidate(conn).await?;
                Ok(None)
            }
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

    async fn wait(
        &mut self,
        conn: &mut Conn,
        deadline: Instant,
    ) -> Result<Option<(i64, Reply)>, ApiError> {
        loop {
            // Continuously ready notifications or duplicates must not defer the deadline.
            if Instant::now() >= deadline {
                return Ok(None);
            }
            let packet = match tokio::time::timeout_at(
                deadline,
                conn.recv(&mut self.redaction, self.apps.is_some()),
            )
            .await
            {
                Ok(packet) => packet?.ok_or_else(|| ApiError::mcp("closed"))?,
                Err(_) => return Ok(None),
            };
            if let Some(reply) = self.dispatch(conn, packet).await? {
                return Ok(Some(reply));
            }
        }
    }

    async fn negotiate(&mut self, conn: &mut Conn) -> Result<Value, ApiError> {
        self.send(
            conn,
            &wire::request(
                PROBE,
                "server/discover",
                json!({}),
                true,
                self.apps.is_some(),
            ),
        )
        .await?;
        let stdio = matches!(conn, Conn::Stdio(_));
        let mut deadline = Instant::now()
            + if stdio {
                Duration::from_secs(3)
            } else {
                super::REQUEST_TIMEOUT
            };
        let mut probe_pending = true;
        let mut init_refused = false;
        loop {
            match self.wait(conn, deadline).await? {
                // Only a silent stdio probe remains eligible during initialize.
                // A second reply to an already answered probe cannot change the mode.
                Some((PROBE, _)) if !probe_pending => continue,
                Some((PROBE, Ok(result))) => {
                    self.modern = true;
                    return Ok(result);
                }
                Some((PROBE, Err(error))) => {
                    probe_pending = false;
                    if wire::modern_error(error.code) {
                        return Err(ApiError::mcp(if error.code == -32022 {
                            "protocol_version"
                        } else {
                            "protocol"
                        }));
                    }
                    if init_refused {
                        return Err(ApiError::mcp("initialize"));
                    }
                    if !self.modern {
                        continue;
                    }
                }
                Some((INIT, _)) if init_refused => continue,
                Some((INIT, Err(_))) if !self.modern && probe_pending => {
                    // The legacy request raced a delayed stdio probe. Wait
                    // for that probe once, using the same absolute deadline.
                    init_refused = true;
                    continue;
                }
                Some((INIT, reply)) if !self.modern => {
                    return reply.map_err(|_| ApiError::mcp("initialize"));
                }
                Some(_) => return Err(ApiError::mcp("protocol")),
                None if stdio && self.modern => {}
                None => return Err(ApiError::network("timeout")),
            }
            self.modern = false;
            self.send(conn, &wire::initialize(self.apps.is_some()))
                .await?;
            deadline = Instant::now() + super::REQUEST_TIMEOUT;
        }
    }

    async fn initialize(&mut self, conn: &mut Conn) -> Result<(), ApiError> {
        let mut result = self.negotiate(conn).await?;
        if self.apps.is_some() {
            Apps::mask(&mut result, &self.redaction.redactor);
        }
        let (version, info) = wire::server(&result, self.modern)?;
        self.view_capable = result["capabilities"]["tools"].is_object()
            && result["capabilities"]["resources"].is_object();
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
        self.send(
            conn,
            &wire::cancelled(rpc, self.modern, self.apps.is_some()),
        )
        .await
    }

    async fn drive(
        &mut self,
        conn: &mut Conn,
        input: &mut mpsc::Receiver<Bytes>,
    ) -> Result<(), ApiError> {
        self.initialize(conn).await?;
        let mut lines = Lines::default();
        let mut input_open = true;
        loop {
            let deadline = self.pending.values().map(|pending| pending.deadline).min();
            tokio::select! {
                // Process an already queued close/cancel before a recheck can authorize a send.
                biased;
                chunk=input.recv(),if input_open=>{
                    let Some(chunk)=chunk else{
                        input_open=false;
                        if self.apps.is_some(){self.invalidate(conn).await?;}
                        continue;
                    };
                    for line in lines.push(&chunk)?{self.input(conn,&line).await?;}
                }
                next=conn.recv(&mut self.redaction,self.apps.is_some())=>{
                    let Some(packet)=next? else{
                        if !self.pending.is_empty(){return Err(ApiError::mcp("closed"));}
                        self.invalidate(conn).await?;
                        return self.emit(McpEvent::Closed).await;
                    };
                    if let Some((rpc,reply))=self.dispatch(conn,packet).await?{
                        self.response(conn,rpc,reply).await?;
                    }
                }
                _=tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)),if deadline.is_some()=>{
                    let now=Instant::now();
                    let late:Vec<i64>=self.pending.iter().filter(|(_,p)|p.deadline<=now).map(|(k,_)|*k).collect();
                    for rpc in late {
                        if let Some(pending)=self.pending.remove(&rpc){
                            let cancelled=self.cancel(conn,rpc).await;
                            let code=if pending.ticket.view()&&!pending.ticket.sent_call(){-32602}else{-32001};
                            self.emit(McpEvent::Error{id:pending.id,code,message:"timeout".into()}).await?;
                            cancelled?;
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
        apps,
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
        apps: apps.then(Apps::default),
        view_capable: false,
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
                driver.fail_view().await;
                let _ = write(&tx, &failed(&error)).await;
                "failed"
            }
        },
    };
    conn.close().await;
    tx.finish().await;
    tracing::debug!(
        method = if apps {
            "api.mcp_apps_connect"
        } else {
            "api.mcp_connect"
        },
        elapsed_ms = started.elapsed().as_millis() as u64,
        outcome
    );
}
