//! Discovery and initialization authenticate at most once. Each later POST owns its
//! request id, headers and response reader until a reply arrives or the UI cancels.
use super::{
    McpEvent, PROTOCOL_VERSION,
    mirror::Headers,
    oauth, session,
    wire::{self, INIT, PROBE, Packet},
};
use crate::realtime::sse_parse::{ParseError, SseParser};
use crate::redact::Redaction;
use crate::tls::{self, Resolver};
use crate::{ApiError, RequestSnapshot, validate};
use devbox_protocol::stream::StreamTx;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode, header::HeaderMap};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const MAX_SESSION_ID: usize = 1024;
/// 읽은 메시지 대기열 길이(검토 2 N2). 메시지 하나가 4MiB까지라 대기열 자체는 64MiB까지다. 세션 전체 상한은
/// 아니다: POST마다 응답 읽기 작업이 하나씩 있고(답을 기다리는 요청은 `MAX_PENDING` 64개까지), 작업마다
/// 끝나지 않은 메시지를 약 8MiB(JSON 본문 4MiB, SSE는 줄 4MiB + data 4MiB)까지 쥘 수 있다(검토 3 R2).
const READ_QUEUE: usize = 16;
const CLOSE_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct Plan {
    url: url::Url,
    headers: Vec<(HeaderName, HeaderValue)>,
    client: reqwest::Client,
    /// OAuth 메타데이터·등록·토큰 요청용: 기본 검증·클라이언트 인증서 없음(MCP 연결의 TLS 설정을 쓰지 않음).
    oauth_client: reqwest::Client,
    /// 사용자가 Authorization을 직접 넣었으면 OAuth를 하지 않는다.
    user_auth: bool,
}

impl Plan {
    pub(crate) fn seed(&self, redaction: &mut crate::redact::Redaction) -> Result<(), ApiError> {
        redaction.request_headers(
            self.headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_bytes())),
        )
    }
}

pub(crate) fn prepare(
    filled: &RequestSnapshot,
    resolver: Option<&Resolver>,
) -> Result<Plan, ApiError> {
    let url = validate::url(&filled.url)?;
    let rows = crate::realtime::headers(
        &filled.headers,
        &[
            "mcp-session-id",
            "mcp-protocol-version",
            "mcp-method",
            "mcp-name",
            "mcp-param-*",
            "last-event-id",
            "accept",
            "content-type",
        ],
    )?;
    let mut headers = vec![];
    for (name, value) in rows {
        headers.push((
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ApiError::input("header", "invalid_token"))?,
            HeaderValue::from_str(&value)
                .map_err(|_| ApiError::input("header", "control_character"))?,
        ));
    }
    let user_auth = headers
        .iter()
        .any(|(n, _)| n == reqwest::header::AUTHORIZATION);
    let prepared = tls::prepare(&filled.tls)?;
    let client = tls::client(&prepared, true, resolver)?;
    let oauth_client = tls::client(
        &tls::prepare(&crate::TlsOptions::default())?,
        false,
        resolver,
    )?;
    Ok(Plan {
        url,
        headers,
        client,
        oauth_client,
        user_auth,
    })
}

pub(crate) struct Http {
    plan: Plan,
    session_id: Option<String>,
    protocol: Option<String>,
    token: Option<Zeroizing<String>>,
    tx: mpsc::Sender<(i64, Chunk)>,
    rx: mpsc::Receiver<(i64, Chunk)>,
    readers: tokio::task::JoinSet<()>,
    active: HashMap<i64, tokio::task::AbortHandle>,
}

enum Chunk {
    Headers(HeaderMap),
    Message { body: Vec<u8>, single: bool },
    Legacy,
    Failure(ApiError),
}
type Sender = mpsc::Sender<(i64, Chunk)>;

fn reject(status: StatusCode) -> ApiError {
    ApiError::StreamRejected {
        status: status.as_u16(),
        reason: if matches!(status.as_u16(), 401 | 403) {
            "unauthorized"
        } else {
            "status"
        }
        .into(),
    }
}

fn response_headers(headers: &HeaderMap, redaction: &mut Redaction) -> Result<(), ApiError> {
    redaction.response_headers(
        headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_bytes())),
    )
}

async fn post(request: RequestBuilder) -> Result<Response, ApiError> {
    tokio::time::timeout(super::REQUEST_TIMEOUT, request.send())
        .await
        .map_err(|_| ApiError::network("timeout"))?
        .map_err(|e| crate::http::kind(&e))
}

async fn body(mut response: Response) -> Result<Vec<u8>, ApiError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ApiError::network("protocol"))?
    {
        if body.len() + chunk.len() > super::MAX_MESSAGE_BYTES {
            return Err(validate::too_large(super::MAX_MESSAGE_BYTES));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn sse_error(error: ParseError) -> ApiError {
    match error {
        ParseError::LineTooLong | ParseError::FieldTooLong | ParseError::DataTooLong => {
            validate::too_large(super::MAX_MESSAGE_BYTES)
        }
        _ => ApiError::mcp("protocol"),
    }
}

async fn sse(mut response: Response, rpc: i64, out: &Sender) -> Result<(), ApiError> {
    let mut parser = SseParser::with_limit(super::MAX_MESSAGE_BYTES);
    loop {
        let next = response
            .chunk()
            .await
            .map_err(|_| ApiError::network("protocol"))?;
        // Only a blank line commits an SSE event. A JSON-looking tail at EOF is not a reply.
        let Some(next) = next else {
            return Err(ApiError::mcp("protocol"));
        };
        let events = parser.feed(&next).map_err(sse_error)?;
        for event in events.into_iter().filter(|e| !e.data.is_empty()) {
            let chunk = Chunk::Message {
                body: event.data.into_bytes(),
                single: false,
            };
            if out.send((rpc, chunk)).await.is_err() {
                return Ok(());
            }
        }
    }
}

async fn read(response: Response, rpc: i64, out: &Sender) -> Result<(), ApiError> {
    let status = response.status();
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let chunk = if status.is_success() && status != StatusCode::ACCEPTED {
        match kind.as_str() {
            "application/json" => Chunk::Message {
                body: body(response).await?,
                single: true,
            },
            "text/event-stream" => return sse(response, rpc, out).await,
            _ => return Err(ApiError::mcp("protocol")),
        }
    } else if matches!(status.as_u16(), 400 | 404 | 405) {
        let bytes = body(response).await?;
        let code = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v["error"]["code"].as_i64());
        let modern = code.is_some_and(wire::modern_error)
            || (status == StatusCode::NOT_FOUND && code == Some(-32601));
        if rpc == PROBE && !modern {
            Chunk::Legacy
        } else {
            if !matches!(wire::decode(&bytes),Ok(Packet::Reply(id,Err(_))) if id==rpc) {
                return Err(reject(status));
            }
            if rpc == PROBE && code == Some(-32601) {
                return Err(ApiError::mcp("protocol"));
            }
            Chunk::Message {
                body: bytes,
                single: true,
            }
        }
    } else {
        return Err(reject(status));
    };
    let _ = out.send((rpc, chunk)).await;
    Ok(())
}

impl Http {
    pub(crate) fn new(plan: Plan) -> Self {
        let (tx, rx) = mpsc::channel(READ_QUEUE);
        Self {
            plan,
            session_id: None,
            protocol: None,
            token: None,
            tx,
            rx,
            readers: tokio::task::JoinSet::new(),
            active: HashMap::new(),
        }
    }

    pub(crate) fn set_protocol(&mut self, version: &str) {
        self.protocol = Some(version.to_owned());
    }
    fn request(&self, method: reqwest::Method) -> reqwest::RequestBuilder {
        let mut request = self.plan.client.request(method, self.plan.url.clone());
        for (name, value) in &self.plan.headers {
            request = request.header(name, value);
        }
        if let Some(token) = &self.token {
            request = request.bearer_auth(token.as_str());
        }
        if let Some(id) = &self.session_id {
            request = request.header("mcp-session-id", id);
        }
        if let Some(version) = &self.protocol {
            request = request.header("mcp-protocol-version", version);
        }
        request
    }

    fn build(&self, message: &Value, headers: Headers) -> Result<RequestBuilder, ApiError> {
        let mut request = self
            .request(reqwest::Method::POST)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            );
        let method = message["method"].as_str().unwrap_or("");
        if method == "server/discover" {
            request = request.header("mcp-protocol-version", PROTOCOL_VERSION);
        }
        if method == "server/discover" || self.protocol.as_deref() == Some(PROTOCOL_VERSION) {
            request = request.header("mcp-method", method);
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let bytes = serde_json::to_vec(message).map_err(|_| ApiError::mcp("encode"))?;
        if method == "tools/call" {
            // A non-cloneable body also prevents automatic replay by the underlying HTTP client.
            let size = bytes.len();
            let stream = futures::stream::once(async move { Ok::<_, std::io::Error>(bytes) });
            Ok(request
                .header(reqwest::header::CONTENT_LENGTH, size)
                .body(reqwest::Body::wrap_stream(stream)))
        } else {
            Ok(request.body(bytes))
        }
    }

    async fn handshake(
        &mut self,
        message: &Value,
        request: RequestBuilder,
        tx: &StreamTx,
        redaction: &mut Redaction,
    ) -> Result<Response, ApiError> {
        let mut response = post(request).await?;
        response_headers(response.headers(), redaction)?;
        if response.status() == StatusCode::UNAUTHORIZED
            && !self.plan.user_auth
            && self.token.is_none()
        {
            let challenge = response
                .headers()
                .get(reqwest::header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            drop(response);
            let token = oauth::authorize(
                &self.plan.oauth_client,
                &self.plan.url,
                challenge.as_deref(),
                |url| async move {
                    session::write(tx, &McpEvent::Authorize { url })
                        .await
                        .map_err(|_| ApiError::network("cancelled"))
                },
            )
            .await?;
            redaction.add(token.as_str())?;
            self.token = Some(token);
            response = post(self.build(message, vec![])?).await?;
            response_headers(response.headers(), redaction)?;
        }
        if message["method"] == "initialize"
            && response.status().is_success()
            && let Some(id) = response.headers().get("mcp-session-id")
        {
            let id = id.to_str().map_err(|_| ApiError::mcp("session_id"))?;
            if id.is_empty()
                || id.len() > MAX_SESSION_ID
                || !id.bytes().all(|b| (0x21..=0x7e).contains(&b))
            {
                return Err(ApiError::mcp("session_id"));
            }
            redaction.add(id)?;
            self.session_id = Some(id.to_owned());
        }
        Ok(response)
    }

    pub(super) async fn send(
        &mut self,
        message: &Value,
        headers: Headers,
        tx: &StreamTx,
        redaction: &mut Redaction,
    ) -> Result<(), ApiError> {
        while self.readers.try_join_next().is_some() {}
        let request = self.build(message, headers)?;
        let id = message.get("method").and_then(|_| message["id"].as_i64());
        let Some(rpc) = id else {
            if message["method"] == "notifications/cancelled" {
                if self.readers.len() < super::MAX_PENDING * 2 {
                    self.readers.spawn(async move {
                        let _ = tokio::time::timeout(CLOSE_WAIT, post(request)).await;
                    });
                }
                return Ok(());
            }
            let response = post(request).await?;
            response_headers(response.headers(), redaction)?;
            if !response.status().is_success() {
                return Err(reject(response.status()));
            }
            return Ok(());
        };
        let out = self.tx.clone();
        let handle = if matches!(rpc, PROBE | INIT) {
            let response = self.handshake(message, request, tx, redaction).await?;
            self.readers.spawn(async move {
                if let Err(error) = read(response, rpc, &out).await {
                    let _ = out.send((rpc, Chunk::Failure(error))).await;
                }
            })
        } else {
            let session = self.session_id.clone();
            self.readers.spawn(async move {
                let result = async {
                    let response = post(request).await?;
                    if out
                        .send((rpc, Chunk::Headers(response.headers().clone())))
                        .await
                        .is_err()
                    {
                        return Ok(());
                    }
                    if let Some(expected) = session
                        && let Some(value) = response.headers().get("mcp-session-id")
                        && value.as_bytes() != expected.as_bytes()
                    {
                        return Err(ApiError::mcp("session_id"));
                    }
                    read(response, rpc, &out).await
                }
                .await;
                if let Err(error) = result {
                    let _ = out.send((rpc, Chunk::Failure(error))).await;
                }
            })
        };
        self.active.insert(rpc, handle);
        Ok(())
    }

    pub(super) fn cancel(&mut self, id: i64) {
        if let Some(handle) = self.active.remove(&id) {
            handle.abort();
        }
    }

    pub(super) async fn recv(
        &mut self,
        redaction: &mut Redaction,
        apps: bool,
    ) -> Result<Option<Packet>, ApiError> {
        while let Some((rpc, chunk)) = self.rx.recv().await {
            if !self.active.contains_key(&rpc) {
                continue;
            }
            let packet = match chunk {
                Chunk::Headers(headers) => {
                    response_headers(&headers, redaction)?;
                    continue;
                }
                Chunk::Failure(error) => return Err(error),
                Chunk::Legacy => Packet::Reply(
                    PROBE,
                    Err(wire::Error {
                        code: -32601,
                        message: String::new(),
                    }),
                ),
                Chunk::Message { body, single } => {
                    let packet = wire::decode_for(&body, apps)?;
                    if single && !matches!(packet, Packet::Reply(..)) {
                        return Err(ApiError::mcp("protocol"));
                    }
                    packet
                }
            };
            if let Packet::Reply(id, _) = &packet {
                if rpc != *id {
                    return Err(ApiError::mcp("protocol"));
                }
                self.cancel(rpc);
            }
            return Ok(Some(packet));
        }
        Ok(None)
    }
    /// 읽기 작업을 멈추고 세션이 있으면 DELETE로 닫는다(실패해도 상관없음, 1초 상한).
    pub(crate) async fn close(mut self) {
        self.readers.abort_all();
        while self.readers.join_next().await.is_some() {}
        if self.session_id.is_some() {
            let _ = tokio::time::timeout(CLOSE_WAIT, self.request(reqwest::Method::DELETE).send())
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn the_read_queue_is_bounded_by_bytes() {
        assert!(super::READ_QUEUE * super::super::MAX_MESSAGE_BYTES <= 64 * 1024 * 1024);
    }
}
