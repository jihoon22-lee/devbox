//! One explicitly authorized AG-UI exchange. No redirects, reconnection,
//! history upload, browser actions or local execution of remote tool calls.
use super::*;
use events::Stream;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;

mod events;
mod items;
mod replay;
mod shape;
mod sse;
#[cfg(test)]
mod tests;

type Checked<T> = Result<T, ExternalFault>;
const MAX_BODY: usize = 1024 * 1024;
const MAX_EVENTS: usize = 256;
const MAX_INTERRUPTS: usize = 32;
const PROGRESS_PERIOD: Duration = Duration::from_millis(150);
const TERMINAL_TIMEOUT: Duration = Duration::from_secs(6);

fn resume(input: &ExternalInput, prior: &ExternalSnapshot, now_ms: i64) -> Checked<Vec<Value>> {
    use ExternalFault::{Expired, Invalid};
    if prior.state != ExternalState::InputRequired
        || !input.message.is_empty()
        || prior.interrupts.is_empty()
        || prior.interrupts.len() > MAX_INTERRUPTS
        || input.answers.len() != prior.interrupts.len()
        || !prior.thread_id.as_deref().is_some_and(valid_id)
        || !prior.run_id.as_deref().is_some_and(valid_id)
    {
        return Err(Invalid);
    }
    let mut seen = HashSet::new();
    let mut budget = MAX_SNAPSHOT;
    let mut entries = Vec::new();
    for answer in &input.answers {
        if !valid_id(&answer.id) || !seen.insert(&answer.id) {
            return Err(Invalid);
        }
        let question = prior
            .interrupts
            .iter()
            .find(|p| p.id == answer.id)
            .ok_or(Invalid)?;
        let mut entry = json!({"interruptId":answer.id,"status":"cancelled"});
        if answer.cancelled {
            if answer.payload.is_some() {
                return Err(Invalid);
            }
        } else {
            // Expiry forbids resolution, never explicit abandonment. An
            // uninterpretable deadline cannot authorize a delayed action.
            if let Some(expires) = &question.expires_at {
                let expiry = chrono::DateTime::parse_from_rfc3339(expires).map_err(|_| Expired)?;
                if expiry.timestamp_millis() <= now_ms {
                    return Err(Expired);
                }
            }
            let raw = answer.payload.as_deref().ok_or(Invalid)?;
            budget = budget
                .checked_sub(raw.len())
                .ok_or(ExternalFault::TooLarge)?;
            let payload = parse_json(raw.as_bytes()).map_err(|_| Invalid)?;
            if payload.is_null() {
                return Err(Invalid);
            }
            entry["status"] = json!("resolved");
            entry["payload"] = payload;
        }
        entries.push(entry);
    }
    Ok(entries)
}

pub(super) fn validate(
    input: &ExternalInput,
    previous: Option<&ExternalSnapshot>,
    now_ms: i64,
) -> Checked<()> {
    if let Some(prior) = previous {
        resume(input, prior, now_ms)?;
    } else if input.message.trim().is_empty() || !input.answers.is_empty() {
        return Err(ExternalFault::Invalid);
    } else if input.message.len() > MAX_SNAPSHOT {
        return Err(ExternalFault::TooLarge);
    }
    Ok(())
}

fn request_body(
    input: &ExternalInput,
    previous: Option<&ExternalSnapshot>,
    initial: &ExternalSnapshot,
) -> Checked<Value> {
    let thread = initial
        .thread_id
        .as_deref()
        .filter(|id| valid_id(id))
        .ok_or(ExternalFault::Invalid)?;
    let run_id = initial
        .run_id
        .as_deref()
        .filter(|id| valid_id(id))
        .ok_or(ExternalFault::Invalid)?;
    let mut body =
        json!({"threadId":thread, "runId":run_id, "protocolVersion":"1.0", "messages":[]});
    let now = chrono::Utc::now().timestamp_millis();
    if let Some(prior) = previous {
        if prior.thread_id != initial.thread_id || prior.run_id == initial.run_id {
            return Err(ExternalFault::Changed);
        }
        // Continuity uses the registered peer's thread. No implicit permission
        // to export messages, state, opaque tokens or tool results from history.
        body["resume"] = Value::Array(resume(input, prior, now)?);
    } else {
        validate(input, None, now)?;
        body["messages"] = json!([{
            "id": uuid::Uuid::new_v4().to_string(), "role":"user","content":input.message
        }]);
    }
    if body.to_string().len() > MAX_BODY {
        return Err(ExternalFault::TooLarge);
    }
    Ok(body)
}

async fn response(t: &Transport, body: Value) -> Checked<reqwest::Response> {
    let request = t
        .request(reqwest::Method::POST, &t.endpoint)?
        .header(ACCEPT, "text/event-stream");
    let response = t.response(request, Some(body)).await?;
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(ExternalFault::Auth),
        404 => return Err(ExternalFault::NotFound),
        400..=499 => return Err(ExternalFault::Rejected),
        _ => return Err(ExternalFault::Disconnected),
    }
    let media_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next());
    if !media_type.is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream")) {
        return Err(ExternalFault::Protocol);
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BODY as u64)
    {
        return Err(ExternalFault::TooLarge);
    }
    Ok(response)
}

async fn read(
    chunks: impl futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>>,
    stream: &mut Stream,
    progress: &mpsc::Sender<ExternalSnapshot>,
) -> Checked<()> {
    use futures::StreamExt;
    tokio::pin!(chunks);
    let mut parser = sse::Frames::default();
    let mut budget = MAX_BODY;
    let mut next = Instant::now();
    let mut deadline = None;
    loop {
        // RUN_ERROR may revoke RUN_FINISHED. Require clean HTTP EOF before
        // committing a terminal state. Heartbeats cannot renew this deadline.
        let chunk = if let Some(end) = deadline {
            if Instant::now() >= end {
                return Err(ExternalFault::Disconnected);
            }
            timeout_at(end, chunks.next())
                .await
                .map_err(|_| ExternalFault::Disconnected)?
        } else {
            chunks.next().await
        };
        let Some(chunk) = chunk else {
            break;
        };
        let bytes = chunk.map_err(|_| ExternalFault::Disconnected)?;
        budget = budget
            .checked_sub(bytes.len())
            .ok_or(ExternalFault::TooLarge)?;
        parser.feed(&bytes, |data| stream.accept(data))?;
        if stream.ended() {
            deadline.get_or_insert_with(|| Instant::now() + TERMINAL_TIMEOUT);
        } else if Instant::now() >= next && stream.started() {
            next = Instant::now() + PROGRESS_PERIOD;
            stream.check_size()?;
            let _ = progress.try_send(stream.snapshot.clone());
        }
    }
    parser.check_eof()?;
    if !stream.ended() {
        return Err(ExternalFault::Disconnected);
    }
    Ok(())
}

pub(super) async fn run(
    t: &Transport,
    input: &ExternalInput,
    previous: Option<&ExternalSnapshot>,
    initial: ExternalSnapshot,
    progress: mpsc::Sender<ExternalSnapshot>,
    cancel: CancellationToken,
) -> Checked<ExternalSnapshot> {
    let mut stream = Stream::new(initial);
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ExternalFault::Canceled),
        result = timeout(Duration::from_secs(30 * 60), async {
            let body = request_body(input, previous, &stream.snapshot)?;
            let response = response(t, body).await?;
            read(response.bytes_stream(), &mut stream, &progress).await
        }) => result.unwrap_or(Err(ExternalFault::Disconnected)),
    };
    if let Err(fault) = result {
        if stream.started() {
            // Preserve the last partial delivery on a broken stream. Never
            // publish a terminal state or an actionable question on this path.
            stream.snapshot.state = ExternalState::Working;
            stream.snapshot.interrupts.clear();
            if stream.check_size().is_ok() {
                let _ = timeout(Duration::from_secs(1), progress.send(stream.snapshot)).await;
            }
        }
        return Err(fault);
    }
    stream.finish()
}

pub(super) fn replay(
    thread_id: &str,
    run_id: &str,
    events: &[ExternalEvent],
) -> Checked<Vec<String>> {
    replay::encode(thread_id, run_id, events)
}
