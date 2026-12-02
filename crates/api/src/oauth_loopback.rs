//! OAuth 2.1 auth code + PKCE: 인증 중에만 `127.0.0.1:0`의 `/callback`을 연다
//! (01 §5.1 TCP 예외). state는 무작위·5분 시한·1회용이다.
use crate::auth::{OauthConfig, exchange};
use crate::events::Events;
use crate::{ApiError, SendEvent};
use http_body_util::Full;
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const WAIT: Duration = Duration::from_secs(5 * 60);
const MAX_CONNS: usize = 32;
const CONN_TIMEOUT: Duration = Duration::from_secs(10);
const FLUSH_GRACE: Duration = Duration::from_millis(250);
const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Devbox</title><p>인증이 끝났습니다. 이 창을 닫아도 됩니다.</p>";
const BAD_PAGE: &str =
    "<!doctype html><meta charset=utf-8><title>Devbox</title><p>인증 응답이 올바르지 않습니다.</p>";

pub(crate) fn random() -> String {
    let bytes: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
        .iter()
        .flat_map(|u| *u.as_bytes())
        .collect();
    data_encoding::BASE64URL_NOPAD.encode(&bytes)
}

enum Callback {
    Code(Zeroizing<String>),
    Denied,
}

fn page(status: u16, body: &'static str) -> hyper::Response<Full<bytes::Bytes>> {
    let mut response = hyper::Response::new(Full::new(bytes::Bytes::from_static(body.as_bytes())));
    *response.status_mut() =
        hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::BAD_REQUEST);
    response.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

/// state가 맞는 첫 콜백만 받는다. 다른 요청은 400으로 돌려보내고 계속 기다린다.
fn handle(
    uri: &hyper::Uri,
    state: &str,
    used: &Mutex<bool>,
    tx: &mpsc::Sender<Callback>,
) -> hyper::Response<Full<bytes::Bytes>> {
    if uri.path() != "/callback" {
        return page(404, BAD_PAGE);
    }
    let pairs: Vec<(String, String)> =
        url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
            .into_owned()
            .collect();
    let get = |name: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    if get("state") != Some(state) {
        return page(400, BAD_PAGE);
    }
    let Ok(mut used) = used.lock() else {
        return page(400, BAD_PAGE);
    };
    if *used {
        return page(400, BAD_PAGE);
    }
    *used = true;
    let callback = match get("code") {
        Some(code) if !code.is_empty() && get("error").is_none() => {
            Callback::Code(Zeroizing::new(code.to_owned()))
        }
        _ => Callback::Denied,
    };
    let denied = matches!(callback, Callback::Denied);
    let _ = tx.try_send(callback);
    if denied {
        page(400, BAD_PAGE)
    } else {
        page(200, DONE_PAGE)
    }
}

/// 인증 중에만 여는 콜백 리스너(127.0.0.1:0). `redirect_uri`는 동적 클라이언트 등록에도 쓴다.
pub(crate) struct Loopback {
    listener: tokio::net::TcpListener,
    pub(crate) redirect_uri: String,
}

/// PKCE S256: (verifier, challenge).
pub(crate) fn pkce() -> (Zeroizing<String>, String) {
    let verifier = Zeroizing::new(random());
    let challenge = data_encoding::BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

impl Loopback {
    pub(crate) async fn bind() -> Result<Self, ApiError> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| ApiError::oauth("callback"))?;
        let port = listener
            .local_addr()
            .map_err(|_| ApiError::oauth("callback"))?
            .port();
        Ok(Self {
            listener,
            redirect_uri: format!("http://127.0.0.1:{port}/callback"),
        })
    }

    /// state가 맞는 첫 콜백의 code를 기다린다(5분 시한, 1회용). 끝나면 리스너와 연결을 닫는다.
    pub(crate) async fn code(self, state: &str) -> Result<Zeroizing<String>, ApiError> {
        let (tx, mut rx) = mpsc::channel(1);
        let used = Arc::new(Mutex::new(false));
        let listener = self.listener;
        let mut tasks = tokio::task::JoinSet::new();
        let callback = tokio::time::timeout(WAIT, async {
            loop {
                while tasks.try_join_next().is_some() {}
                tokio::select! {
                    callback = rx.recv() => break callback,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            // fd 고갈 같은 accept 오류가 바쁜 루프가 되지 않게 잠깐 쉰다(전체 대기는 WAIT가 끊는다).
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                            continue;
                        };
                        while tasks.try_join_next().is_some() {}
                        if tasks.len() >= MAX_CONNS {
                            drop(stream);
                            continue;
                        }
                        let (state, used, tx) = (state.to_owned(), used.clone(), tx.clone());
                        tasks.spawn(async move {
                            let service = hyper::service::service_fn(
                                move |req: hyper::Request<hyper::body::Incoming>| {
                                    let response = handle(req.uri(), &state, &used, &tx);
                                    async move { Ok::<_, Infallible>(response) }
                                },
                            );
                            let _ = tokio::time::timeout(
                                CONN_TIMEOUT,
                                hyper::server::conn::http1::Builder::new()
                                    .keep_alive(false)
                                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service),
                            )
                            .await;
                        });
                    }
                }
            }
        })
        .await;
        drop(listener);
        let _ = tokio::time::timeout(FLUSH_GRACE, async {
            while tasks.join_next().await.is_some() {}
        })
        .await;
        tasks.abort_all();
        let callback = callback.map_err(|_| ApiError::oauth("authorize_timeout"))?;
        match callback {
            Some(Callback::Code(code)) => Ok(code),
            _ => Err(ApiError::oauth("authorize")),
        }
    }
}

pub(crate) async fn authorize(
    client: &reqwest::Client,
    config: &OauthConfig,
    events: &Events<'_>,
) -> Result<(Zeroizing<String>, Option<u64>), ApiError> {
    let loopback = Loopback::bind().await?;
    let redirect_uri = loopback.redirect_uri.clone();
    let state = random();
    let (verifier, challenge) = pkce();
    let mut url = config
        .authorization_url
        .clone()
        .ok_or_else(|| ApiError::oauth("authorize"))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &config.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if let Some(scope) = &config.scope {
            q.append_pair("scope", scope);
        }
    }
    events
        .send(&SendEvent::Authorize {
            url: url.to_string(),
        })
        .await
        .map_err(|_| ApiError::network("cancelled"))?;
    let code = loopback.code(&state).await?;
    let form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code.to_string()),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier.to_string()),
    ];
    exchange(
        client,
        config,
        form,
        tokio::time::Instant::now() + Duration::from_secs(60),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn callback_succeeds_alongside_idle_connections_and_aborts_stragglers() {
        let loopback = Loopback::bind().await.expect("bind");
        let url = url::Url::parse(&loopback.redirect_uri).expect("uri");
        let addr = format!("127.0.0.1:{}", url.port().expect("port"));
        let server = tokio::spawn(async move { loopback.code("state-ok").await });
        // Hold two idle Slowloris sockets open while a valid callback arrives.
        let _idle1 = tokio::net::TcpStream::connect(&addr).await.expect("idle1");
        let _idle2 = tokio::net::TcpStream::connect(&addr).await.expect("idle2");
        let mut valid = tokio::net::TcpStream::connect(&addr).await.expect("valid");
        valid
            .write_all(
                b"GET /callback?state=state-ok&code=auth-123 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            )
            .await
            .expect("write");
        let mut response = Vec::new();
        valid.read_to_end(&mut response).await.expect("read");
        let response = String::from_utf8_lossy(&response);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains("인증이 끝났습니다"), "{response}");
        let code = server.await.expect("join").expect("code");
        assert_eq!(code.as_str(), "auth-123");
    }
}
