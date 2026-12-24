//! Why a model request failed, from what the tool says about it.

use super::message;
use crate::adapter::FailReason;

/// What a text says when it has no status. The first row that matches wins.
const WORDS: [(FailReason, &[&str]); 4] = [
    (
        FailReason::ContextFull,
        &[
            "context length",
            "context window",
            "maximum context",
            "too many tokens",
            "prompt is too long",
        ],
    ),
    (FailReason::SignIn, &["/login", "api key", "unauthorized"]),
    (
        FailReason::UsageLimit,
        &["quota", "rate limit", "usage limit"],
    ),
    (
        FailReason::Network,
        &[
            "connection",
            "stream ended",
            "stream closed",
            "socket",
            "fetch failed",
            "network",
            "timed out",
            "econnreset",
        ],
    ),
];

/// Why a model request failed. `status` is the HTTP status when the tool tells it.
pub fn reason(status: Option<u16>, text: &str) -> FailReason {
    match status.or_else(|| leading_status(text)) {
        Some(401 | 403) => FailReason::SignIn,
        Some(413) => FailReason::ContextFull,
        // The tools retry before they give up, and have no name of its own for a used-up limit.
        Some(402 | 429) => FailReason::UsageLimit,
        Some(500..=599) => FailReason::Server,
        _ => {
            let text = text.to_lowercase();
            WORDS
                .iter()
                .find(|(_, words)| words.iter().any(|word| text.contains(word)))
                .map_or(FailReason::Other, |(reason, _)| *reason)
        }
    }
}

/// Pi starts the text of a failed request with its status, and Oh My Pi does not always give it
/// apart.
fn leading_status(text: &str) -> Option<u16> {
    let (digits, rest) = text.split_at_checked(3)?;
    let status = digits.bytes().all(|byte| byte.is_ascii_digit()) && rest.starts_with([':', ' ']);
    status.then(|| digits.parse().ok())?
}

/// The tool's text of a failed answer, through `message`. The lines that only name omp's own
/// request file are left out.
pub fn text(said: &str) -> String {
    let lines: Vec<&str> = said
        .lines()
        .filter(|line| !line.starts_with("raw-http-request="))
        .collect();
    message(&lines.join("\n"))
}
