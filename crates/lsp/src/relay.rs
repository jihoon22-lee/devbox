//! A generation-scoped JSON-RPC relay. Dynamic JSON never crosses an RPC type boundary.
use crate::{LspError, RelayMessage, adapters::DocumentAccess, relay_documents::Documents};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
const MAX_PENDING: usize = 512;
#[derive(Default, Debug)]
pub struct RelayOutput {
    pub server: Vec<String>,
    pub clients: Vec<(u32, String)>,
    pub close: Vec<u32>,
    pub diagnostics: Vec<crate::diagnostics::Diagnostics>,
}
struct Pending {
    client: u32,
    id: Value,
    workspace_edit: bool,
}
pub struct Relay {
    root: String,
    generation: u64,
    next: u64,
    members: BTreeSet<u32>,
    initialized: BTreeSet<u32>,
    init_id: Option<u64>,
    waiting: Vec<Pending>,
    cache: Option<Value>,
    requests: BTreeMap<u64, Pending>,
    server_requests: BTreeMap<String, Pending>,
    pub(crate) documents: Documents,
    pub(crate) proofs: crate::workspace::Proofs,
    capture_hints: BTreeMap<u32, Vec<String>>,
}
impl Relay {
    pub fn new(root_uri: String, generation: u64) -> Self {
        Self {
            root: root_uri,
            generation,
            next: 0,
            members: BTreeSet::new(),
            initialized: BTreeSet::new(),
            init_id: None,
            waiting: vec![],
            cache: None,
            requests: BTreeMap::new(),
            server_requests: BTreeMap::new(),
            documents: Documents::default(),
            proofs: crate::workspace::Proofs::default(),
            capture_hints: BTreeMap::new(),
        }
    }
    pub fn attach(&mut self, client: u32) -> Result<(), LspError> {
        if self.members.len() >= 16 || !self.members.insert(client) {
            return Err(LspError::LimitExceeded);
        }
        Ok(())
    }
    fn id(&mut self) -> Result<u64, LspError> {
        self.next = self.next.checked_add(1).ok_or(LspError::LimitExceeded)?;
        Ok(self.next)
    }
    pub async fn client(
        &mut self,
        client: u32,
        message: RelayMessage,
        access: &DocumentAccess,
    ) -> Result<RelayOutput, LspError> {
        if !self.members.contains(&client) {
            return Err(LspError::Protocol);
        }
        let mut value = parse(&message.json)?;
        let mut out = RelayOutput::default();
        let Some(method) = value
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            let key = value
                .get("id")
                .and_then(Value::as_str)
                .ok_or(LspError::Protocol)?
                .to_owned();
            let pending = self.server_requests.get(&key).ok_or(LspError::Protocol)?;
            if pending.client != client {
                return Err(LspError::Protocol);
            }
            crate::uri::normalize(&mut value, access, 0).await?;
            let pending = self
                .server_requests
                .remove(&key)
                .expect("validated response");
            value["id"] = pending.id;
            out.server.push(value.to_string());
            return Ok(out);
        };
        if method == "initialize" {
            return self.initialize(client, value);
        }
        if method == "initialized" {
            return Ok(out);
        }
        if !self.initialized.contains(&client) {
            return Err(LspError::Protocol);
        }
        if method.starts_with("devbox/") {
            return self.workspace_control(client, &method, value, access).await;
        }
        if method == "shutdown" {
            let id = request_id(&value)?;
            out.clients.push((
                client,
                json!({"jsonrpc":"2.0","id":id,"result":null}).to_string(),
            ));
            return Ok(out);
        }
        if method == "exit" {
            out.close.push(client);
            return Ok(out);
        }
        if method == "$/cancelRequest" {
            let id = value.pointer("/params/id").ok_or(LspError::InvalidInput)?;
            self.proofs.cancel(client, id);
            if let Some(global) = self
                .requests
                .iter()
                .find(|(_, p)| p.client == client && &p.id == id)
                .map(|(id, _)| *id)
            {
                self.requests.remove(&global);
                out.server.push(
                    json!({"jsonrpc":"2.0","method":method,"params":{"id":global}}).to_string(),
                );
            }
            return Ok(out);
        }
        // The project workspace is fixed by the daemon, never by a secondary renderer.
        if method == "workspace/didChangeWorkspaceFolders" {
            return Err(LspError::OutsideProject);
        }
        if let Some(uri) = value
            .pointer("/params/textDocument/uri")
            .and_then(Value::as_str)
        {
            let grant = access(uri.into(), message.lease_id.clone()).await?;
            value["params"]["textDocument"]["uri"] = Value::String(grant.uri.clone());
            if [
                "textDocument/didOpen",
                "textDocument/didChange",
                "textDocument/didClose",
                "textDocument/didSave",
            ]
            .contains(&method.as_str())
            {
                out.server = self
                    .documents
                    .notification(client, &method, &value, grant)?;
                return Ok(out);
            }
        }
        crate::uri::normalize(&mut value, access, 0).await?;
        if value.get("id").is_some() {
            let original = request_id(&value)?;
            if self.requests.len() >= MAX_PENDING
                || self
                    .requests
                    .values()
                    .any(|p| p.client == client && p.id == original)
            {
                return Err(LspError::LimitExceeded);
            }
            let global = self.id()?;
            self.requests.insert(
                global,
                Pending {
                    client,
                    id: original,
                    workspace_edit: method == "textDocument/rename",
                },
            );
            value["id"] = global.into();
        }
        out.server.push(value.to_string());
        Ok(out)
    }
    fn initialize(&mut self, client: u32, mut value: Value) -> Result<RelayOutput, LspError> {
        let id = request_id(&value)?;
        let mut out = RelayOutput::default();
        if self.waiting.iter().any(|p| p.client == client) {
            return Err(LspError::Protocol);
        }
        if let Some(result) = &self.cache {
            self.initialized.insert(client);
            out.clients.push((
                client,
                json!({"jsonrpc":"2.0","id":id,"result":result}).to_string(),
            ));
            return Ok(out);
        }
        self.waiting.push(Pending {
            client,
            id,
            workspace_edit: false,
        });
        if self.init_id.is_some() {
            return Ok(out);
        }
        let global = self.id()?;
        self.init_id = Some(global);
        value["id"] = global.into();
        if !value.get("params").is_some_and(Value::is_object) {
            value["params"] = json!({});
        }
        let params = &mut value["params"];
        params["rootUri"] = self.root.clone().into();
        params["rootPath"] = Value::Null;
        params["processId"] = Value::Null;
        params["workspaceFolders"] = json!([{"uri":self.root,"name":"project"}]);
        if !params.get("capabilities").is_some_and(Value::is_object) {
            params["capabilities"] = json!({});
        }
        if !params["capabilities"]
            .get("general")
            .is_some_and(Value::is_object)
        {
            params["capabilities"]["general"] = json!({});
        }
        params
            .as_object_mut()
            .expect("params")
            .remove("offsetEncoding");
        params["capabilities"]
            .as_object_mut()
            .expect("capabilities")
            .remove("offsetEncoding");
        params["capabilities"]["general"]["positionEncodings"] = json!(["utf-16"]);
        out.server.push(value.to_string());
        Ok(out)
    }
    pub async fn server(
        &mut self,
        json: &str,
        access: &DocumentAccess,
    ) -> Result<RelayOutput, LspError> {
        let mut value = parse(json)?;
        let mut out = RelayOutput::default();
        if value.get("method").is_none() {
            let global = value
                .get("id")
                .and_then(Value::as_u64)
                .ok_or(LspError::Protocol)?;
            if self.init_id == Some(global) {
                self.init_id = None;
                let result = value
                    .get("result")
                    .filter(|v| v.is_object())
                    .ok_or(LspError::Protocol)?;
                if result
                    .pointer("/capabilities/positionEncoding")
                    .is_some_and(|v| v.as_str() != Some("utf-16"))
                {
                    return Err(LspError::Protocol);
                }
                self.cache = Some(result.clone());
                for pending in self.waiting.drain(..) {
                    if self.members.contains(&pending.client) {
                        self.initialized.insert(pending.client);
                        out.clients.push((
                            pending.client,
                            json!({"jsonrpc":"2.0","id":pending.id,"result":result}).to_string(),
                        ));
                    }
                }
                out.server
                    .push(json!({"jsonrpc":"2.0","method":"initialized","params":{}}).to_string());
                return Ok(out);
            }
            // Cancelled/disconnected responses have no recipient. Do not let their
            // stale result trigger authority errors in the shared generation.
            if !self.requests.contains_key(&global) {
                return Ok(out);
            }
            let workspace_edit = self.requests.get(&global).is_some_and(|p| p.workspace_edit);
            // Rename targets must already be canonical keys in the pre-request covered
            // set. Current authority is checked in the final validation, never recaptured
            // here. This also rejects a server alias retargeted while the request waited.
            if !workspace_edit && crate::uri::normalize(&mut value, access, 0).await.is_err() {
                if let Some(pending) = self.requests.remove(&global) {
                    self.proofs.cancel(pending.client, &pending.id);
                    out.clients
                        .push((pending.client, crate::workspace::refused(pending.id)));
                }
                return Ok(out);
            }
            if let Some(pending) = self.requests.remove(&global) {
                value["id"] = pending.id.clone();
                let current = !pending.workspace_edit
                    || value
                        .get_mut("result")
                        .is_none_or(|edit| self.documents.workspace_versions(pending.client, edit));
                if !current {
                    value = json!({"jsonrpc":"2.0","id":pending.id,"error":{"code":-32801,"message":"Document version changed"}});
                }
                self.workspace_response(&pending, &mut value);
                let encoded = value.to_string();
                if encoded.len() > crate::framing::MAX_BODY {
                    self.proofs.cancel(pending.client, &pending.id);
                    out.clients
                        .push((pending.client, crate::workspace::refused(pending.id)));
                } else {
                    out.clients.push((pending.client, encoded));
                }
            }
            // Late replies to cancelled/disconnected requests are deliberately ignored.
            return Ok(out);
        }
        let apply = value.get("method").and_then(Value::as_str) == Some("workspace/applyEdit");
        if apply {
            let owned = value.pointer("/params/edit").is_some_and(|edit| {
                self.initialized
                    .iter()
                    .any(|client| self.documents.owned_versioned(*client, edit))
            });
            if !owned {
                out.server.push(json!({"jsonrpc":"2.0","id":request_id(&value)?,"result":{"applied":false,"failureReason":"Exact owned document versions required"}}).to_string());
                return Ok(out);
            }
        }
        let publish =
            value.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics");
        let mut uri_cache = crate::uri::AccessCache::new();
        if publish && !diagnostics_inside(&mut value, access, &mut uri_cache).await? {
            tracing::debug!("dropped diagnostics for a document outside the project");
            return Ok(out);
        }
        let backup = publish.then(|| value.clone());
        let mut normalized = crate::uri::normalize_cached(&mut value, access, &mut uri_cache, 0).await;
        if let (Err(LspError::OutsideProject), Some(mut original)) = (&normalized, backup) {
            // Keep the publish: drop only the diagnostics that point outside.
            drop_outside_diagnostics(&mut original, access, &mut uri_cache).await?;
            value = original;
            normalized =
                crate::uri::normalize_cached(&mut value, access, &mut uri_cache, 0).await;
        }
        if let Err(error) = normalized {
            if apply {
                out.server.push(json!({"jsonrpc":"2.0","id":request_id(&value)?,"result":{"applied":false,"failureReason":"Document authority changed"}}).to_string());
                return Ok(out);
            }
            if !matches!(error, LspError::OutsideProject) {
                return Err(error);
            }
            // A location outside the project must not fail the shared session.
            if value.get("id").is_some() {
                out.server.push(json!({"jsonrpc":"2.0","id":request_id(&value)?,"error":{"code":-32602,"message":"Outside project"}}).to_string());
            } else {
                tracing::debug!("dropped server notification pointing outside the project");
            }
            return Ok(out);
        }
        if value.get("method").and_then(Value::as_str) == Some("$/cancelRequest") {
            if let Some(original) = value.pointer("/params/id")
                && let Some((id, pending)) =
                    self.server_requests.iter().find(|(_, p)| &p.id == original)
            {
                out.clients.push((
                    pending.client,
                    json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}})
                        .to_string(),
                ));
            }
            return Ok(out);
        }
        if value.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics") {
            let diagnostics = crate::diagnostics::parse(
                &value.get("params").ok_or(LspError::Protocol)?.to_string(),
            )?;
            if !self
                .documents
                .version_current(&diagnostics.uri, diagnostics.version)
            {
                return Ok(out);
            }
            for client in &self.initialized {
                if let Some(version) =
                    self.documents
                        .renderer_version(&diagnostics.uri, *client, diagnostics.version)
                {
                    let mut message = value.clone();
                    if diagnostics.version.is_some() {
                        message["params"]["version"] = version.into();
                    }
                    out.clients.push((*client, message.to_string()));
                }
            }
            out.diagnostics.push(diagnostics);
            return Ok(out);
        }
        if value.get("id").is_some() {
            let original = request_id(&value)?;
            if value.get("method").and_then(Value::as_str) == Some("workspace/workspaceFolders") {
                out.server.push(json!({"jsonrpc":"2.0","id":original,"result":[{"uri":self.root,"name":"project"}]}).to_string());
                return Ok(out);
            }
            if self.server_requests.len() >= MAX_PENDING
                || self.server_requests.values().any(|p| p.id == original)
            {
                return Err(LspError::LimitExceeded);
            }
            let preferred = value
                .pointer("/params/edit/changes")
                .and_then(Value::as_object)
                .and_then(|changes| changes.keys().find_map(|uri| self.documents.owner(uri)))
                .or_else(|| {
                    value
                        .pointer("/params/edit/documentChanges")
                        .and_then(Value::as_array)
                        .and_then(|changes| {
                            changes.iter().find_map(|change| {
                                change
                                    .pointer("/textDocument/uri")
                                    .and_then(Value::as_str)
                                    .and_then(|uri| self.documents.owner(uri))
                            })
                        })
                });
            let target = preferred
                .or_else(|| self.initialized.first().copied())
                .or_else(|| self.waiting.first().map(|p| p.client));
            let Some(client) = target else {
                out.server.push(json!({"jsonrpc":"2.0","id":original,"error":{"code":-32800,"message":"No active client"}}).to_string());
                return Ok(out);
            };
            if value.get("method").and_then(Value::as_str) == Some("workspace/applyEdit")
                && value.pointer_mut("/params/edit").is_none_or(|edit| {
                    !self.documents.owned_versioned(client, edit)
                        || !self.documents.workspace_versions(client, edit)
                })
            {
                out.server.push(json!({"jsonrpc":"2.0","id":original,"result":{"applied":false,"failureReason":"Document version changed"}}).to_string());
                return Ok(out);
            }
            let next = self.id()?;
            let id = format!("devbox-server-{}-{next}", self.generation);
            self.server_requests.insert(
                id.clone(),
                Pending {
                    client,
                    id: original,
                    workspace_edit: false,
                },
            );
            value["id"] = id.into();
            out.clients.push((client, value.to_string()));
            return Ok(out);
        }
        for client in &self.initialized {
            out.clients.push((*client, value.to_string()));
        }
        Ok(out)
    }
    pub(crate) fn take_capture_hints(&mut self, client: u32) -> Vec<String> {
        self.capture_hints.remove(&client).unwrap_or_default()
    }
    pub(crate) fn capture_allowed(&mut self, client: u32) -> bool {
        self.initialized.contains(&client) && !self.proofs.pending(client)
    }
    pub(crate) fn root(&self) -> &str {
        &self.root
    }
    pub fn detach(&mut self, client: u32) -> RelayOutput {
        self.proofs.detach(client);
        self.capture_hints.remove(&client);
        self.members.remove(&client);
        self.initialized.remove(&client);
        self.waiting.retain(|p| p.client != client);
        let mut out = RelayOutput::default();
        self.requests.retain(|id, p| {
            if p.client != client {
                return true;
            }
            out.server.push(
                json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}}).to_string(),
            );
            false
        });
        self.server_requests.retain(|_,p|{if p.client!=client{return true;}out.server.push(json!({"jsonrpc":"2.0","id":p.id,"error":{"code":-32800,"message":"Client disconnected"}}).to_string());false});
        out.server.extend(self.documents.detach(client));
        out
    }
    pub fn ready(&self) -> bool {
        self.cache.is_some()
    }
    pub fn pending_count(&self) -> usize {
        self.requests.len() + self.server_requests.len()
    }
}
fn parse(text: &str) -> Result<Value, LspError> {
    if text.len() > crate::framing::MAX_BODY {
        return Err(LspError::LimitExceeded);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| LspError::Protocol)?;
    if !value.is_object() || value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(LspError::Protocol);
    }
    if value
        .get("method")
        .is_some_and(|v| v.as_str().is_none_or(|s| s.len() > 256))
    {
        return Err(LspError::Protocol);
    }
    if value.get("method").is_none()
        && (value.get("result").is_some() == value.get("error").is_some())
    {
        return Err(LspError::Protocol);
    }
    Ok(value)
}
fn request_id(value: &Value) -> Result<Value, LspError> {
    let id = value.get("id").ok_or(LspError::Protocol)?;
    if id.as_i64().is_some() || id.as_str().is_some_and(|s| s.len() <= 256) {
        Ok(id.clone())
    } else {
        Err(LspError::Protocol)
    }
}
/// Drops `relatedInformation` entries outside the project. Returns `false` when the
/// diagnostics' own document is outside, so the whole notification is dropped.
async fn diagnostics_inside(
    value: &mut Value,
    access: &DocumentAccess,
    cache: &mut crate::uri::AccessCache,
) -> Result<bool, LspError> {
    let Some(uri) = value.pointer("/params/uri").and_then(Value::as_str) else {
        return Ok(true);
    };
    match crate::uri::resolve_cached(uri, access, cache).await {
        Ok(_) => {}
        Err(LspError::OutsideProject) => return Ok(false),
        Err(error) => return Err(error),
    }
    let Some(diagnostics) = value
        .pointer_mut("/params/diagnostics")
        .and_then(Value::as_array_mut)
    else {
        return Ok(true);
    };
    for diagnostic in diagnostics {
        let Some(related) = diagnostic
            .get_mut("relatedInformation")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let mut kept = Vec::with_capacity(related.len());
        for entry in related.drain(..) {
            let inside = match entry.pointer("/location/uri").and_then(Value::as_str) {
                Some(uri) => match crate::uri::resolve_cached(uri, access, cache).await {
                    Ok(_) => true,
                    Err(LspError::OutsideProject) => false,
                    Err(error) => return Err(error),
                },
                None => true,
            };
            if inside {
                kept.push(entry);
            }
        }
        *related = kept;
    }
    Ok(true)
}
/// Removes diagnostics that fail authority with `OutsideProject`, keeping the others in order.
async fn drop_outside_diagnostics(
    value: &mut Value,
    access: &DocumentAccess,
    cache: &mut crate::uri::AccessCache,
) -> Result<(), LspError> {
    let Some(diagnostics) = value
        .pointer_mut("/params/diagnostics")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    let mut kept = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics.drain(..) {
        let mut probe = diagnostic.clone();
        match crate::uri::normalize_cached(&mut probe, access, cache, 0).await {
            Ok(()) => kept.push(diagnostic),
            Err(LspError::OutsideProject) => {
                tracing::debug!("dropped a diagnostic pointing outside the project");
            }
            Err(error) => return Err(error),
        }
    }
    *diagnostics = kept;
    Ok(())
}
#[cfg(test)]
mod tests;

mod workspace;
