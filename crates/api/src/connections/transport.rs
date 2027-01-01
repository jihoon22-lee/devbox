use super::{ConnectionConfig, ExternalFault as Fault, ExternalProtocol, parse_json, valid_id};
use devbox_secrets::{SecretsService, valid_name};
use reqwest::{Client, Method, RequestBuilder, Response, header};
use serde_json::Value;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::time::timeout;
use url::{Host, Url};

const LIMIT: usize = 1024 * 1024;
type R<T> = Result<T, Fault>;

fn address(raw: &str) -> R<Url> {
    let lower = raw.to_ascii_lowercase();
    if raw.len() > 2048
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || raw.contains(['\\', '?', '#', '@'])
        || raw.split('/').any(|s| matches!(s, "." | ".."))
        || ["%2e", "%2f", "%5c", "%0a", "%0d", "%00"]
            .iter()
            .any(|s| lower.contains(s))
        || !(lower.starts_with("https://") || lower.starts_with("http://"))
        || raw
            .split_once("://")
            .is_none_or(|(_, s)| s.starts_with('/'))
    {
        return Err(Fault::Invalid);
    }
    let url = Url::parse(raw).map_err(|_| Fault::Invalid)?;
    let local = match url.host().ok_or(Fault::Invalid)? {
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
        Host::Domain(name) => name == "localhost",
    };
    if !(url.scheme() == "https" || (url.scheme() == "http" && local)) || url.port() == Some(0) {
        return Err(Fault::Invalid);
    }
    Ok(url)
}

pub(super) fn validated(mut config: ConnectionConfig) -> R<ConnectionConfig> {
    config.name = config.name.trim().to_owned();
    if config.name.is_empty()
        || config.name.len() > 160
        || config.name.chars().any(char::is_control)
        || config.secret_ref.as_deref().is_some_and(|s| !valid_name(s))
    {
        return Err(Fault::Invalid);
    }
    let url = address(&config.endpoint)?;
    match config.protocol {
        ExternalProtocol::AgUi => {
            if config.card_url.is_some() {
                return Err(Fault::Invalid);
            }
        }
        ExternalProtocol::A2a => {
            let card = match config.card_url.as_deref() {
                Some(s) => address(s)?,
                None => url
                    .join("/.well-known/agent-card.json")
                    .map_err(|_| Fault::Invalid)?,
            };
            if card.origin() != url.origin() {
                return Err(Fault::Invalid);
            }
            config.card_url = Some(card.to_string());
        }
    }
    config.endpoint = url.to_string();
    Ok(config)
}

pub(super) struct Transport {
    pub(super) endpoint: Url,
    pub(super) card: Option<Url>,
    client: Client,
    token: Option<header::HeaderValue>,
}

impl Transport {
    fn new(endpoint: Url, card: Option<Url>, token: Option<header::HeaderValue>) -> R<Self> {
        crate::tls::provider();
        let mut client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(90));
        if endpoint.host_str() == Some("localhost") {
            client = client.resolve(
                "localhost",
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            );
        }
        let client = client.build().map_err(|_| Fault::Unavailable)?;
        Ok(Self {
            endpoint,
            card,
            client,
            token,
        })
    }

    #[cfg(test)]
    pub(super) fn fixture(endpoint: &str, card: Option<&str>) -> Self {
        Self::new(
            address(endpoint).expect("target"),
            card.map(|s| address(s).expect("card")),
            None,
        )
        .expect("client")
    }

    pub(super) async fn open(
        config: &ConnectionConfig,
        secrets: &SecretsService,
        mask: &super::mask::Filter,
    ) -> R<Self> {
        if &validated(config.clone())? != config {
            return Err(Fault::Changed);
        }
        let token = if let Some(name) = &config.secret_ref {
            let mut secrets = secrets
                .resolve(std::slice::from_ref(name))
                .await
                .map_err(|_| Fault::Secrets)?;
            let raw = secrets.remove(name).ok_or(Fault::Secrets)?;
            if raw.is_empty()
                || raw.len() > 8192
                || !raw.iter().all(u8::is_ascii_graphic)
                || !mask.has_token(&raw)
            {
                return Err(Fault::Secrets);
            }
            let mut bearer = zeroize::Zeroizing::new(b"Bearer ".to_vec());
            bearer.extend_from_slice(&raw);
            let mut header =
                header::HeaderValue::from_bytes(&bearer).map_err(|_| Fault::Secrets)?;
            header.set_sensitive(true);
            Some(header)
        } else {
            None
        };
        Self::new(
            address(&config.endpoint)?,
            config.card_url.as_deref().map(address).transpose()?,
            token,
        )
    }

    // No user-supplied routing or authorization headers. A card may describe other
    // interfaces, but cannot redirect this credential to any of them.
    fn allowed(&self, method: &Method, url: &Url) -> bool {
        if self.endpoint.origin() != url.origin()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return false;
        }
        let Some(card) = &self.card else {
            return *url == self.endpoint && matches!(*method, Method::POST | Method::OPTIONS);
        };
        if (*method == Method::GET && url == card)
            || (*method == Method::POST && *url == self.endpoint)
        {
            return true;
        }
        let root = self.endpoint.path().trim_end_matches('/');
        let Some(suffix) = url.path().strip_prefix(root) else {
            return false;
        };
        if *method == Method::GET && suffix == "/tasks" {
            return url.query_pairs().all(|(key, value)| {
                matches!(key.as_ref(), "pageSize" | "historyLength" | "pageToken")
                    && value.len() <= 4096
            });
        }
        if url.query().is_some() {
            return false;
        }
        if *method == Method::POST && suffix == "/message:send" {
            return true;
        }
        let Some(id) = suffix.strip_prefix("/tasks/") else {
            return false;
        };
        let id = if *method == Method::POST {
            let Some(id) = id.strip_suffix(":cancel") else {
                return false;
            };
            id
        } else if *method == Method::GET {
            id
        } else {
            return false;
        };
        valid_segment(id)
    }
    pub(super) fn request(&self, method: Method, url: &Url) -> R<RequestBuilder> {
        if !self.allowed(&method, url) {
            return Err(Fault::Invalid);
        }
        Ok(self.client.request(method, url.clone()))
    }

    pub(super) async fn response(
        &self,
        request: RequestBuilder,
        body: Option<Value>,
    ) -> R<Response> {
        let mut request = request.build().map_err(|_| Fault::Invalid)?;
        if !self.allowed(request.method(), request.url()) || request.body().is_some() {
            return Err(Fault::Invalid);
        }
        if let Some(value) = body {
            let bytes = serde_json::to_vec(&value).map_err(|_| Fault::Invalid)?;
            if bytes.len() > LIMIT {
                return Err(Fault::TooLarge);
            }
            let headers = request.headers_mut();
            headers
                .entry(header::CONTENT_TYPE)
                .or_insert(header::HeaderValue::from_static("application/json"));
            headers.insert(header::CONTENT_LENGTH, bytes.len().into());
            // Body cannot be cloned for retry, including transport-level retries.
            let data = futures::stream::once(async move { Ok::<_, std::io::Error>(bytes) });
            *request.body_mut() = Some(reqwest::Body::wrap_stream(data));
        }
        if let Some(token) = &self.token {
            request
                .headers_mut()
                .insert(header::AUTHORIZATION, token.clone());
        }
        timeout(Duration::from_secs(30), self.client.execute(request))
            .await
            .map_err(|_| Fault::Disconnected)?
            .map_err(|_| Fault::Disconnected)
    }
    pub(super) async fn json(&self, request: RequestBuilder, body: Option<Value>) -> R<Value> {
        timeout(Duration::from_secs(35), async {
            let mut response = self.response(request, body).await?;
            match response.status().as_u16() {
                200..=299 => {}
                401 | 403 => return Err(Fault::Auth),
                404 => return Err(Fault::NotFound),
                400..=499 => return Err(Fault::Rejected),
                _ => return Err(Fault::Disconnected),
            }
            let kind = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.split(';').next())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !matches!(kind.as_str(), "application/json" | "application/a2a+json") {
                return Err(Fault::Protocol);
            }
            let mut data = Vec::new();
            while let Some(part) = response.chunk().await.map_err(|_| Fault::Disconnected)? {
                if data.len().saturating_add(part.len()) > LIMIT {
                    return Err(Fault::TooLarge);
                }
                data.extend_from_slice(&part);
            }
            parse_json(&data)
        })
        .await
        .map_err(|_| Fault::Disconnected)?
    }
}

// URL segment encoding is allowed for spaces or non-ASCII task IDs. Accept exactly
// one canonical encoding, never an encoded separator or second escape layer.
fn valid_segment(raw: &str) -> bool {
    if !raw.contains('%') {
        return valid_id(raw);
    }
    if raw.len() > 768 {
        return false;
    }
    let mut parts = raw.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let Some((hex, tail)) = part.split_at_checked(2) else {
            return false;
        };
        let Ok(byte) = u8::from_str_radix(hex, 16) else {
            return false;
        };
        bytes.push(byte);
        bytes.extend_from_slice(tail.as_bytes());
    }
    let Ok(id) = std::str::from_utf8(&bytes) else {
        return false;
    };
    if !valid_id(id) {
        return false;
    }
    let Ok(mut canonical) = Url::parse("https://fixture.invalid/") else {
        return false;
    };
    if let Ok(mut segments) = canonical.path_segments_mut() {
        segments.push(id);
    }
    canonical.path().strip_prefix('/') == Some(raw)
}

#[cfg(test)]
mod tests;
