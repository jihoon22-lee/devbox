//! Fixed, offline documents used by the native WebView2 environment.
//! Only the top document receives native messages. It has a different origin
//! from the proxy, which in turn keeps the actual view on an opaque origin.

pub const HOST_URL: &str = "https://host.devbox.invalid/";
pub const SANDBOX_URL: &str = "https://sandbox.devbox.invalid/";
const MESSAGE_LIMIT: usize = 1024 * 1024;

macro_rules! headers {
    ($frames:literal,$assets:literal) => {
        concat!(
            "Content-Type: text/html; charset=utf-8\r\n",
            "Cache-Control: no-store\r\n",
            "Referrer-Policy: no-referrer\r\n",
            "X-Content-Type-Options: nosniff\r\n",
            "X-DNS-Prefetch-Control: off\r\n",
            "Permissions-Policy: camera=(), microphone=(), geolocation=(), clipboard-read=(), ",
            "clipboard-write=(), display-capture=(), fullscreen=(), usb=(), serial=(), hid=(), ",
            "bluetooth=(), payment=(), accelerometer=(), gyroscope=(), magnetometer=(), ",
            "publickey-credentials-get=(), web-share=(), xr-spatial-tracking=(), ",
            "picture-in-picture=(), screen-wake-lock=(), idle-detection=(), autoplay=()\r\n",
            "Content-Security-Policy: default-src 'none'; object-src 'none'; connect-src 'none'; ",
            "form-action 'none'; worker-src 'none'; base-uri 'none'; ",
            "style-src 'unsafe-inline'; script-src 'unsafe-inline'; ",
            $frames,
            $assets
        )
    };
}

pub fn document(url: &str) -> Option<(&'static str, &'static str)> {
    match url {
        HOST_URL => Some((
            include_str!("mcp_document/host.html"),
            headers!(
                "frame-ancestors 'none'; frame-src https://sandbox.devbox.invalid; ",
                "img-src 'none';"
            ),
        )),
        SANDBOX_URL => Some((
            include_str!("mcp_document/sandbox.html"),
            headers!(
                "frame-ancestors https://host.devbox.invalid; frame-src about:; ",
                "img-src data: blob:; font-src data:;"
            ),
        )),
        _ => None,
    }
}

/// One fresh, canonical v4 ID per window. The sender never supplies a path.
pub fn session_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 36
        && bytes[14] == b'4'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && bytes.iter().enumerate().all(|(i, &b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_digit() || matches!(b, b'a'..=b'f')
            }
        })
}

pub fn valid_message(json: &str) -> bool {
    if json.len() > MESSAGE_LIMIT {
        return false;
    }
    let Ok(serde_json::Value::Object(data)) = serde_json::from_str(json) else {
        return false;
    };
    data.get("jsonrpc").is_some_and(|v| v == "2.0")
        && (data
            .get("method")
            .and_then(|v| v.as_str())
            .is_some_and(|m| !m.is_empty() && m.len() <= 160)
            || data.contains_key("id"))
}

/// The native view is intentionally absent. New Tauri windows do not get
/// to run application commands by default, even if they share a URL.
pub fn caller_allowed(label: &str, command: &str) -> bool {
    if label == "main" {
        return true;
    }
    if command.starts_with("mcp_window_") {
        return false;
    }
    if matches!(label, "popout-agents-grid-main" | super::quit::CAPTURE) {
        return true;
    }
    [
        "popout-terminal-",
        "popout-agent-",
        "popout-code-",
        "popout-note-",
    ]
    .iter()
    .any(|prefix| {
        let Some(suffix) = label.strip_prefix(prefix) else {
            return false;
        };
        if suffix == "main" {
            return true;
        }
        let hex = suffix.strip_prefix("h-").unwrap_or(suffix);
        !hex.is_empty()
            && hex.len() <= 64
            && hex.len().is_multiple_of(2)
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

#[cfg(test)]
mod tests;
