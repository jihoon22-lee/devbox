//! Pinned outbound A2A 1.0 JSON-RPC and HTTP+JSON requests.
use super::*;
use reqwest::{Method, RequestBuilder, header};
use serde_json::{Value, json};
use url::Url;

mod card;
mod decode;
use card::inspect;

#[cfg(test)]
mod tests;

type A2Result<T> = std::result::Result<T, ExternalFault>;
const VERSION: &str = "1.0";
const PAGE_SIZE: usize = 50;
const JSON: &str = "application/json";
const A2A_JSON: &str = "application/a2a+json";

fn request(t: &Transport, method: Method, url: &Url) -> A2Result<RequestBuilder> {
    Ok(t.request(method, url)?.header("a2a-version", VERSION))
}

pub(super) async fn probe(t: &Transport) -> A2Result<ConnectionInfo> {
    let url = t.card.as_ref().ok_or(ExternalFault::Invalid)?;
    let req = request(t, Method::GET, url)?.header(header::ACCEPT, JSON);
    let card = t.json(req, None).await?;
    inspect(&t.endpoint, &card)
}

// Validate the correlation before interpreting a remote error as a definite refusal. Never
// copy an error message, diagnostic or arbitrary metadata from the agent into a local fault.
fn rpc_result(mut response: Value, id: &str) -> A2Result<Value> {
    use ExternalFault::*;
    if response["jsonrpc"] != "2.0"
        || response["id"].as_str() != Some(id)
        || response.get("method").is_some()
        || response.get("params").is_some()
    {
        return Err(Protocol);
    }
    match (response.get("result"), response.get("error")) {
        (Some(value), None) if value.is_object() => Ok(response["result"].take()),
        (None, Some(error)) if error["message"].is_string() => {
            Err(match error["code"].as_i64().ok_or(Protocol)? {
                -32001 => NotFound,
                -32700 | -32602..=-32600 | -32009..=-32007 | -32005..=-32002 => Rejected,
                // InternalError, InvalidAgentResponse and unrecognized server errors
                // cannot establish whether a submitted operation took effect.
                _ => Disconnected,
            })
        }
        _ => Err(Protocol),
    }
}

enum Operation<'a> {
    List(Option<&'a str>),
    Get(&'a str),
    Send(Value),
    Cancel(&'a str),
}

impl Operation<'_> {
    fn rpc(self) -> (&'static str, Value) {
        match self {
            Self::List(token) => {
                let mut params = json!({"pageSize":PAGE_SIZE,"historyLength":0});
                if let Some(token) = token {
                    params["pageToken"] = json!(token);
                }
                ("ListTasks", params)
            }
            Self::Get(id) => ("GetTask", json!({"id":id})),
            Self::Send(input) => ("SendMessage", input),
            Self::Cancel(id) => ("CancelTask", json!({"id":id})),
        }
    }

    fn http(self, mut url: Url) -> A2Result<(Method, Url, Option<Value>)> {
        let mut parts = url
            .path_segments_mut()
            .map_err(|_| ExternalFault::Invalid)?;
        parts.pop_if_empty();
        let payload = match self {
            Self::List(page) => {
                parts.push("tasks");
                drop(parts);
                {
                    let mut query = url.query_pairs_mut();
                    query
                        .append_pair("pageSize", &PAGE_SIZE.to_string())
                        .append_pair("historyLength", "0");
                    if let Some(token) = page {
                        query.append_pair("pageToken", token);
                    }
                }
                return Ok((Method::GET, url, None));
            }
            Self::Get(id) => {
                parts.push("tasks").push(id);
                None
            }
            Self::Send(input) => {
                parts.push("message:send");
                Some(input)
            }
            Self::Cancel(id) => {
                parts.push("tasks").push(&format!("{id}:cancel"));
                // google.api.http binds the task id in the path, not again in the body.
                Some(json!({}))
            }
        };
        drop(parts);
        Ok((
            if payload.is_some() {
                Method::POST
            } else {
                Method::GET
            },
            url,
            payload,
        ))
    }
}

async fn invoke(t: &Transport, info: &ConnectionInfo, operation: Operation<'_>) -> A2Result<Value> {
    match info.binding {
        AgentBinding::JsonRpc => {
            let id = uuid::Uuid::new_v4().to_string();
            let (method, params) = operation.rpc();
            let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
            let req = request(t, Method::POST, &t.endpoint)?.header(header::ACCEPT, JSON);
            rpc_result(t.json(req, Some(body)).await?, &id)
        }
        AgentBinding::HttpJson => {
            let (method, url, body) = operation.http(t.endpoint.clone())?;
            let mut req = request(t, method, &url)?
                .header(header::ACCEPT, "application/a2a+json, application/json");
            if body.is_some() {
                req = req.header(header::CONTENT_TYPE, A2A_JSON);
            }
            t.json(req, body).await
        }
        AgentBinding::Sse => Err(ExternalFault::Unsupported),
    }
}

pub(super) async fn list(
    t: &Transport,
    info: &ConnectionInfo,
    page: Option<&str>,
) -> A2Result<RemotePage> {
    if page.is_some_and(|p| !decode::token(p)) {
        return Err(ExternalFault::Invalid);
    }
    let result = invoke(t, info, Operation::List(page)).await?;
    decode::page(&result, page)
}

pub(super) async fn get(
    t: &Transport,
    info: &ConnectionInfo,
    remote_id: &str,
) -> A2Result<ExternalSnapshot> {
    if !valid_id(remote_id) {
        return Err(ExternalFault::Invalid);
    }
    let result = invoke(t, info, Operation::Get(remote_id)).await?;
    decode::task(&result, Some(remote_id))
}

fn message(
    input: &ExternalInput,
    previous: Option<&ExternalSnapshot>,
    message_id: &str,
) -> A2Result<Value> {
    use ExternalFault::*;
    if !valid_id(message_id)
        || !input.answers.is_empty()
        || input.message.trim().is_empty()
        || input.message.contains('\0')
    {
        return Err(Invalid);
    }
    if input.message.len() > MAX_SNAPSHOT {
        return Err(TooLarge);
    }
    let mut value =
        json!({"messageId":message_id,"role":"ROLE_USER","parts":[{"text":input.message}]});
    if let Some(prior) = previous {
        if prior.state != ExternalState::InputRequired {
            return Err(Changed);
        }
        let task = prior
            .remote_id
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or(Invalid)?;
        value["taskId"] = json!(task);
        if let Some(context) = prior.context_id.as_deref() {
            if !valid_id(context) {
                return Err(Invalid);
            }
            value["contextId"] = json!(context);
        }
    }
    let body = json!({"message":value,"configuration":{"returnImmediately":true}});
    if serde_json::to_vec(&body).map_err(|_| Invalid)?.len() > MAX_SNAPSHOT {
        return Err(TooLarge);
    }
    Ok(body)
}

pub(super) async fn send(
    t: &Transport,
    info: &ConnectionInfo,
    input: &ExternalInput,
    previous: Option<&ExternalSnapshot>,
    message_id: &str,
) -> A2Result<ExternalSnapshot> {
    if !info.can_send {
        return Err(ExternalFault::ReadOnly);
    }
    let body = message(input, previous, message_id)?;
    let result = invoke(t, info, Operation::Send(body)).await?;
    decode::sent(&result, previous)
}

pub(super) async fn cancel(
    t: &Transport,
    info: &ConnectionInfo,
    remote_id: &str,
) -> A2Result<ExternalSnapshot> {
    if !info.can_cancel {
        return Err(ExternalFault::ReadOnly);
    }
    if !valid_id(remote_id) {
        return Err(ExternalFault::Invalid);
    }
    let result = invoke(t, info, Operation::Cancel(remote_id)).await?;
    // Preserve the state actually returned; an accepted POST alone is not a cancellation.
    decode::task(&result, Some(remote_id))
}
