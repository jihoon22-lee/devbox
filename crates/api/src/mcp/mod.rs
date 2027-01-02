//! MCP 클라이언트(`api.mcp_connect`): stdio(자식 프로세스) 또는 streamable HTTP(+OAuth 2.1)로 연결해
//! 서버 세대 확인 뒤 화면 입력(NDJSON McpInput)을 JSON-RPC 요청으로 보내고 결과를 이벤트로 돌려준다.
//! 저장소 파일이 정의한 stdio 명령은 데몬이 그 파일의 digest·검토·명령 일치를 확인한 뒤에만 실행한다(07b 34행).
mod apps;
mod http;
mod mirror;
mod oauth;
mod profile;
mod session;
mod stdio;
mod wire;

use crate::service::ApiService;
use crate::{ApiError, Auth, Body, CollectionRoot, CollectionsService, EnvSnapshot, HeaderRow};
use crate::{Pair, R, RequestSnapshot, TlsOptions};
use devbox_protocol::message::WireError;
use devbox_protocol::{Ctx, StreamOpened};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// JSON-RPC 메시지 하나(줄·HTTP 본문·SSE data)의 상한.
pub(crate) const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// 답을 기다리는 화면 요청 수.
pub(crate) const MAX_PENDING: usize = 64;
/// `initialize`와 요청 하나의 응답 시한.
pub(crate) const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
pub(crate) const PROTOCOL_VERSION: &str = "2026-07-28";
// These two revisions and the modern transport do not require JSON-RPC batch support.
pub(crate) const LEGACY_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum McpTransport {
    /// 셸 없이 `command`를 `args`로 실행한다(치환하지 않음). `env` 값만 변수·비밀 참조를 푼다.
    Stdio {
        command: String,
        args: Vec<String>,
        cwd: Option<String>,
        env: Vec<Pair>,
    },
    Http {
        url: String,
        headers: Vec<HeaderRow>,
        tls: TlsOptions,
    },
}

/// 연결 정의의 출처. `File`이면 데몬이 그 파일을 읽어 digest·검토·정의 일치를 확인한다.
/// `Draft`(저장하지 않은 입력)는 화면이 사용자 확인을 거친다(데몬이 확인할 파일이 없다).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum McpSource {
    Draft,
    File {
        root: CollectionRoot,
        path: String,
        digest: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpConnect {
    pub transport: McpTransport,
    pub env: EnvSnapshot,
    pub source: McpSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum McpList {
    Tools,
    Resources,
    Prompts,
}

/// Only the dedicated, application-authorized stream accepts view operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum McpViewInput {
    Open {
        result_id: String,
        uri: String,
    },
    List {
        view: String,
        what: McpList,
    },
    Read {
        view: String,
        uri: String,
    },
    Prepare {
        view: String,
        name: String,
        arguments_json: String,
    },
    Approve {
        view: String,
        expect: String,
        name: String,
        arguments_json: String,
    },
    Dismiss {
        view: String,
        expect: String,
    },
    Close {
        view: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum McpViewEvent {
    Opened {
        view: String,
        tool: String,
        uri: String,
        html: String,
        input_json: String,
        result_json: String,
    },
    Approval {
        view: String,
        expect: String,
        name: String,
        arguments_json: String,
    },
    Result {
        view: String,
        json: String,
    },
    Closed {
        view: String,
    },
}

/// 화면 → 데몬 입력(NDJSON 한 줄씩). `id`는 화면이 정하고 결과 이벤트가 같은 `id`를 단다.
/// `argumentsJson`은 JSON 객체 텍스트이며 치환하지 않고 그대로 보낸다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum McpInput {
    View {
        id: String,
        action: McpViewInput,
    },
    /// The id of the pending display request, never a server-supplied id.
    Cancel {
        id: String,
    },
    List {
        id: String,
        what: McpList,
        cursor: Option<String>,
    },
    Call {
        id: String,
        name: String,
        arguments_json: String,
    },
    Read {
        id: String,
        uri: String,
    },
    GetPrompt {
        id: String,
        name: String,
        arguments_json: String,
    },
}

/// `api.mcp_connect` 스트림의 NDJSON 한 줄. JSON 텍스트는 이 연결에서 푼 비밀·토큰을 가린 것이다.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum McpEvent {
    View {
        id: String,
        event: McpViewEvent,
    },
    /// Delivery stopped. The remote operation may already have taken effect.
    Cancelled {
        id: String,
    },
    /// OAuth 2.1: 이 URL을 브라우저로 연다(콜백은 127.0.0.1, 인증 중에만).
    Authorize {
        url: String,
    },
    Ready {
        server_name: String,
        server_version: String,
        protocol_version: String,
        capabilities_json: String,
    },
    Result {
        id: String,
        json: String,
    },
    /// 서버가 돌려준 JSON-RPC 오류.
    Error {
        id: String,
        code: i64,
        message: String,
    },
    Failed {
        error: WireError,
    },
    Closed,
}

/// stdio env·HTTP 헤더·TLS 경로를 같은 치환·비밀 규칙(`resolve`)에 넣는 모양.
fn snapshot(transport: &McpTransport) -> RequestSnapshot {
    let (url, headers, tls) = match transport {
        McpTransport::Stdio { env, .. } => (
            "http://stdio.invalid/".to_owned(),
            env.iter()
                .enumerate()
                .map(|(i, p)| HeaderRow {
                    row: i as u32,
                    name: p.name.clone(),
                    value: p.value.clone(),
                })
                .collect(),
            TlsOptions::default(),
        ),
        McpTransport::Http { url, headers, tls } => (url.clone(), headers.clone(), tls.clone()),
    };
    RequestSnapshot {
        method: "POST".into(),
        url,
        query: vec![],
        headers,
        cookies: vec![],
        body: Body::None,
        auth: Auth::None,
        tls,
        timeout_ms: REQUEST_TIMEOUT.as_millis() as i64,
        follow_redirects: false,
    }
}

impl ApiService {
    /// 검사 순서(모두 스트림을 열기 전): 출처 파일 확인(digest·검토·정의 일치) → 모양 검사 →
    /// 치환·비밀 해석 → (stdio) cwd가 등록 프로젝트 안인지 → 자리 확보. 실행·연결은 스트림을 연 뒤다.
    pub async fn mcp_connect(
        &self,
        ctx: Ctx,
        p: McpConnect,
        collections: &CollectionsService,
    ) -> R<StreamOpened> {
        self.open_mcp(ctx, p, collections, false).await
    }

    pub async fn mcp_apps_connect(
        &self,
        ctx: Ctx,
        p: McpConnect,
        collections: &CollectionsService,
    ) -> R<StreamOpened> {
        self.open_mcp(ctx, p, collections, true).await
    }

    async fn open_mcp(
        &self,
        ctx: Ctx,
        p: McpConnect,
        collections: &CollectionsService,
        apps: bool,
    ) -> R<StreamOpened> {
        if let McpSource::File { root, path, digest } = &p.source {
            let bytes = collections.verified(root, path, digest).await?;
            if !profile::matches(&bytes, &p.transport) {
                return Err(ApiError::input("source", "mismatch").into());
            }
        }
        if let McpTransport::Stdio {
            command, args, env, ..
        } = &p.transport
        {
            stdio::check(command, args, env)?;
        }
        let (filled, values) = self.resolve(&snapshot(&p.transport), &p.env).await?;
        let mut values = zeroize::Zeroizing::new(values);
        if apps && matches!(&p.transport, McpTransport::Stdio { .. }) {
            // Stdio environment variables do not pass through HTTP's credential header seed.
            values.extend(
                filled
                    .headers
                    .iter()
                    .filter(|row| {
                        let key = row.name.to_ascii_uppercase();
                        matches!(
                            key.as_str(),
                            "TOKEN" | "SECRET" | "PASSWORD" | "AUTHORIZATION" | "COOKIE"
                        ) || ["_TOKEN", "_API_KEY", "_SECRET", "_PASSWORD", "_PRIVATE_KEY"]
                            .iter()
                            .any(|s| key.ends_with(s))
                            || key == "API_KEY"
                    })
                    .map(|row| row.value.clone()),
            );
        }
        let transport = match &p.transport {
            McpTransport::Stdio {
                command, args, cwd, ..
            } => {
                let projects = self
                    .projects
                    .list(devbox_projects::ListProjects {})
                    .await
                    .map_err(|_| devbox_protocol::Fail::Internal("list projects".into()))?;
                // 프로젝트 파일의 빈 cwd는 그 프로젝트 루트다. 초안·개인 파일은 cwd를 적어야 한다.
                let default = match &p.source {
                    McpSource::File {
                        root: CollectionRoot::Project { project_id },
                        ..
                    } => projects
                        .items
                        .iter()
                        .find(|item| &item.id == project_id)
                        .map(|item| item.path.clone()),
                    _ => None,
                };
                let roots: Vec<String> = projects.items.into_iter().map(|p| p.path).collect();
                let cwd = stdio::cwd(cwd.as_deref(), default.as_deref(), &roots)?;
                let env: Vec<(String, String)> = filled
                    .headers
                    .iter()
                    .map(|h| (h.name.clone(), h.value.clone()))
                    .collect();
                stdio::check_values(&env)?;
                session::Prepared::Stdio(stdio::Plan {
                    program: command.clone(),
                    args: args.clone(),
                    cwd,
                    env: stdio::child_env(|k| std::env::var(k).ok(), &env),
                })
            }
            McpTransport::Http { .. } => {
                session::Prepared::Http(http::prepare(&filled, self.inner.resolver.as_ref())?)
            }
        };
        let mut redaction = crate::redact::Redaction::new(values.iter())?;
        if let session::Prepared::Http(plan) = &transport {
            plan.seed(&mut redaction)?;
        }
        let permit = self.session_slot()?;
        let ends = ctx.open_stream().map_err(|_| ApiError::StreamUnsupported)?;
        let stream_id = ends.id;
        tokio::spawn(session::run(session::Session {
            apps,
            transport,
            tx: ends.tx,
            input: ends.input,
            redaction,
            _permit: permit,
        }));
        Ok(StreamOpened { stream_id })
    }
}
