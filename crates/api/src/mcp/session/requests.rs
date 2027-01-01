//! One pending entry follows an outer ID across catalog revalidation and its
//! optional single call. The fresh list and call never share a wire ID.
use super::*;
use crate::mcp::{MAX_PENDING, REQUEST_TIMEOUT};

fn error(id: String, code: i64, message: &str) -> McpEvent {
    McpEvent::Error {
        id,
        code,
        message: message.into(),
    }
}
impl Driver<'_> {
    // Distinct inspector requests may run concurrently. A view cannot race
    // a manual call to the same tool, in either direction.
    fn overlap(&self, name: &str, view: bool) -> bool {
        self.pending
            .values()
            .any(|p| p.ticket.view() != view && p.tool.as_deref() == Some(name))
    }

    async fn cancel_request(
        &mut self,
        conn: &mut Conn,
        rpc: i64,
        invalidated: bool,
    ) -> Result<(), ApiError> {
        let Some(pending) = self.pending.remove(&rpc) else {
            return Ok(());
        };
        let stopped = self.cancel(conn, rpc).await;
        if pending.ticket.sent_call() {
            self.emit(error(pending.id, -32001, "view_unavailable"))
                .await?;
            return stopped;
        }
        if invalidated && pending.ticket.view() && pending.method == "tools/list" {
            // The catalog read was still pending. Settle the approval before
            // notifying the host of closure, even if the transport failed.
            self.emit(error(pending.id, -32602, "tool_list_changed"))
                .await?;
            return stopped;
        }
        // A partially written stdio frame poisons the channel. Only acknowledge a
        // cancellation after the transport has actually withdrawn the request.
        stopped?;
        self.emit(McpEvent::Cancelled { id: pending.id }).await
    }

    async fn close_view(&mut self, conn: &mut Conn, id: String) -> Result<(), ApiError> {
        let view = self.apps.as_mut().and_then(Apps::close);
        let rpc = self
            .pending
            .iter()
            .find_map(|(&k, v)| v.ticket.view().then_some(k));
        let cancelled = if let Some(rpc) = rpc {
            self.cancel_request(conn, rpc, id.is_empty()).await
        } else {
            Ok(())
        };
        if let Some(view) = view {
            self.emit(McpEvent::View {
                id,
                event: McpViewEvent::Closed { view },
            })
            .await?;
        }
        cancelled
    }

    pub(super) async fn invalidate(&mut self, conn: &mut Conn) -> Result<(), ApiError> {
        self.catalog.reset(0);
        if let Some(apps) = &mut self.apps {
            apps.invalidate();
            self.close_view(conn, String::new()).await?;
        }
        Ok(())
    }

    pub(super) async fn fail_view(&mut self) {
        if let Some(pending) = self.pending.values().find(|p| p.ticket.view()) {
            let _ = self
                .emit(error(
                    pending.id.clone(),
                    if pending.ticket.sent_call() {
                        -32001
                    } else {
                        -32602
                    },
                    "view_unavailable",
                ))
                .await;
        }
        if let Some(view) = self.apps.as_mut().and_then(Apps::close) {
            let _ = self
                .emit(McpEvent::View {
                    id: String::new(),
                    event: McpViewEvent::Closed { view },
                })
                .await;
        }
    }

    pub(super) async fn input(&mut self, conn: &mut Conn, line: &[u8]) -> Result<(), ApiError> {
        let input = match serde_json::from_slice::<McpInput>(line) {
            Ok(input) => input,
            Err(_) => {
                let raw = crate::connections::parse_json(line)
                    .map_err(|_| ApiError::input("input", "parse"))?;
                let id = raw["id"]
                    .as_str()
                    .filter(|id| {
                        !id.is_empty() && id.len() <= MAX_ID_BYTES && raw["type"] == "view"
                    })
                    .ok_or_else(|| ApiError::input("input", "parse"))?;
                if self.pending.values().any(|pending| pending.id == id) {
                    return Ok(());
                }
                if let Some(apps) = &mut self.apps {
                    apps.reserve(id);
                }
                return self
                    .emit(error(id.into(), -32602, "view_unsupported"))
                    .await;
            }
        };
        let id = ui_id(&input).to_owned();
        if id.is_empty() || id.len() > MAX_ID_BYTES {
            return Err(ApiError::input("input", "id"));
        }
        if let Some((&rpc, _)) = self.pending.iter().find(|(_, pending)| pending.id == id) {
            // An error carrying a duplicate ID would incorrectly settle the first request.
            if matches!(input, McpInput::Cancel { .. }) {
                self.cancel_request(conn, rpc, false).await?;
            }
            return Ok(());
        }
        if matches!(input, McpInput::Cancel { .. }) {
            if let Some(apps) = self.apps.as_mut() {
                apps.cancelled(&id);
            }
            return Ok(());
        }
        if self.apps.as_mut().is_some_and(|a| !a.reserve(&id)) {
            return self.emit(error(id, -32600, "view_id")).await;
        }
        if let McpInput::View {
            action: McpViewInput::Close { view },
            ..
        } = &input
        {
            if self.apps.as_ref().and_then(Apps::active) != Some(view.as_str()) {
                return self.emit(error(id, -32602, "view_stale")).await;
            }
            return self.close_view(conn, id).await;
        }
        if self.pending.len() >= MAX_PENDING
            && !matches!(
                input,
                McpInput::View {
                    action: McpViewInput::Approve { .. } | McpViewInput::Dismiss { .. },
                    ..
                }
            )
        {
            return self.emit(error(id, -32000, "too_many_pending")).await;
        }
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        if let McpInput::View { action, .. } = input {
            let duplicate =
                matches!(&action, McpViewInput::Prepare { name, .. } if self.overlap(name, true));
            let flow = if let Some(apps) = &mut self.apps {
                if !self.view_capable {
                    Err("view_unsupported")
                } else if duplicate || self.pending.values().any(|pending| pending.ticket.view()) {
                    Err("view_busy")
                } else {
                    // Approve consumes its one-time grant before submit can
                    // reject a competing manual call or exhausted capacity.
                    apps.command(action, &self.redaction.redactor)
                }
            } else {
                Err("view_session")
            };
            return self.advance(conn, id, deadline, flow).await;
        }
        let (method, params) = match request(&input) {
            Ok(req) => req,
            Err((code, message)) => return self.emit(error(id, code, message)).await,
        };
        let ticket = self
            .apps
            .as_mut()
            .map(|apps| {
                let held = self.pending.values().map(|p| p.ticket.held()).sum();
                apps.inspect(&input, &self.redaction.redactor, held)
            })
            .unwrap_or_default();
        self.submit(
            conn,
            id,
            deadline,
            Job {
                method,
                params,
                ticket,
            },
        )
        .await
    }

    async fn advance(
        &mut self,
        conn: &mut Conn,
        id: String,
        deadline: Instant,
        flow: apps::Checked<Flow>,
    ) -> Result<(), ApiError> {
        match flow {
            Ok(Flow::Reply(event)) => {
                if matches!(event, McpViewEvent::Approval { .. })
                    && let Some(apps) = self.apps.as_mut()
                {
                    apps.prepared(&id);
                }
                self.emit(McpEvent::View { id, event }).await
            }
            Ok(Flow::Send(job)) => self.submit(conn, id, deadline, job).await,
            Err(message) => {
                self.emit(error(id, -32602, message)).await?;
                if message == "tool_list_changed" {
                    self.invalidate(conn).await?;
                }
                Ok(())
            }
        }
    }

    async fn submit(
        &mut self,
        conn: &mut Conn,
        id: String,
        deadline: Instant,
        job: Job,
    ) -> Result<(), ApiError> {
        let tool = self.apps.as_ref().and_then(|_| job.tool_name());
        if (job.ticket.view() && self.pending.len() >= MAX_PENDING)
            || tool.is_some_and(|name| self.overlap(name, job.ticket.view()))
        {
            return self.emit(error(id, -32602, "view_busy")).await;
        }
        let tool = tool.map(str::to_owned);
        let Job {
            method,
            params,
            ticket,
        } = job;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| ApiError::mcp("protocol"))?;
        let rpc = self.next;
        if !ticket.view() && method == "tools/list" && params.get("cursor").is_none() {
            self.invalidate(conn).await?;
            self.catalog.reset(rpc);
        }
        if ticket.view() && (deadline <= Instant::now() || self.tx.closed().is_cancelled()) {
            return self.emit(error(id, -32602, "timeout")).await;
        }
        let headers = if self.modern && matches!(conn, Conn::Http(_)) {
            match self.catalog.headers(method, &params) {
                Ok(headers) => headers,
                Err(message) => return self.emit(error(id, -32602, message)).await,
            }
        } else {
            vec![]
        };
        self.pending.insert(
            rpc,
            Pending {
                id,
                deadline,
                method,
                tool,
                epoch: self.catalog.epoch,
                ticket,
            },
        );
        conn.send(
            &wire::request(rpc, method, params, self.modern, self.apps.is_some()),
            headers,
            self.tx,
            &mut self.redaction,
        )
        .await
    }

    pub(super) async fn response(
        &mut self,
        conn: &mut Conn,
        rpc: i64,
        reply: Reply,
    ) -> Result<(), ApiError> {
        let Some(Pending {
            id,
            method,
            epoch,
            ticket,
            deadline,
            ..
        }) = self.pending.remove(&rpc)
        else {
            // A cancelled or timed-out request can still receive a late response on stdio.
            if rpc > self.next || rpc < PROBE {
                return Err(ApiError::mcp("protocol"));
            }
            return Ok(());
        };
        let http = matches!(conn, Conn::Http(_));
        let dispatched = ticket.sent_call();
        let rejection = if dispatched { -32001 } else { -32602 };
        // A remote error code during catalog revalidation says nothing
        // about delivery. Only the later tools/call may have taken effect.
        let response_code = |other| {
            if dispatched || (ticket.view() && method == "tools/list") {
                rejection
            } else {
                other
            }
        };
        let mut result = match reply {
            Ok(value) => value,
            Err(remote) => {
                let changed = self.modern && remote.code == -32020;
                let message = if dispatched {
                    "view_remote".to_owned()
                } else if ticket.view() {
                    if changed {
                        "tool_list_changed".to_owned()
                    } else {
                        "view_remote".to_owned()
                    }
                } else {
                    let mut value = Value::String(remote.message);
                    if self.apps.is_some() {
                        Apps::mask(&mut value, &self.redaction.redactor);
                    }
                    self.redaction
                        .redactor
                        .text(value.as_str().unwrap_or_default())
                };
                self.emit(error(id, response_code(remote.code), &message))
                    .await?;
                if changed {
                    self.invalidate(conn).await?;
                }
                return Ok(());
            }
        };
        if self.modern
            && let Err(reason) = wire::complete(method, &result)
        {
            if reason == "input_required" {
                return self
                    .emit(error(id, response_code(-32000), "input_required"))
                    .await;
            }
            if ticket.view() {
                return self.emit(error(id, rejection, "view_protocol")).await;
            }
            return Err(ApiError::mcp("protocol"));
        }
        if (method == "tools/list" || ticket.view()) && epoch != self.catalog.epoch {
            let reason = if dispatched {
                "view_unavailable"
            } else {
                "tool_list_changed"
            };
            return self.emit(error(id, rejection, reason)).await;
        }
        if let Ticket::View(mut work) = ticket {
            if self.modern && http && method == "tools/list" {
                work.filter_headers(&mut result);
            }
            let flow = self
                .apps
                .as_mut()
                .ok_or("view_session")
                .and_then(|apps| apps.finish(*work, result, &self.redaction.redactor));
            if self.apps.as_ref().is_some_and(Apps::revoked) {
                self.emit(error(id, rejection, "view_permissions")).await?;
                return self.invalidate(conn).await;
            }
            if dispatched && let Err(reason) = &flow {
                return self.emit(error(id, -32001, reason)).await;
            }
            return self.advance(conn, id, deadline, flow).await;
        }
        if self.modern && http && method == "tools/list" {
            self.catalog.record(&mut result);
        }
        if let Some(apps) = &mut self.apps {
            let captured = if epoch == self.catalog.epoch {
                apps.capture(&id, ticket, &result, &self.redaction.redactor)
            } else {
                Ok(())
            };
            if let Err(reason) = captured
                && method == "tools/call"
            {
                apps.denied(&id, reason);
            }
            if (captured.is_err() && method == "tools/list") || apps.revoked() {
                // A catalog outside the view budget can still be inspected through
                // the regular MCP UI, including its existing HTTP header checks.
                apps.invalidate();
                self.close_view(conn, String::new()).await?;
            }
            Apps::mask(&mut result, &self.redaction.redactor);
        }
        self.emit(McpEvent::Result {
            id,
            json: self.shown(&result),
        })
        .await
    }
}
