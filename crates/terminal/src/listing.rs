use super::{Result, TerminalService, directory::without_deleted_mark, tmux_error};
use crate::{ListSessions, SessionList, TerminalError, TerminalSession, limits, store};
use devbox_core::current_rev;
use devbox_protocol::{Fail, Internal};
use std::collections::HashMap;

// Keep a dead pane distinct from an unreadable reply or a different session.
fn pane_pid(id: &str, line: &str) -> Option<Option<(u32, u32, u32)>> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    if line == "||||" {
        return Some(None);
    }
    let mut fields = line.split('|');
    if fields.next()? != id {
        return None;
    }
    let dead = fields.next()?;
    let pid = fields.next()?;
    let session = fields.next()?.strip_prefix('$')?.parse().ok()?;
    let pane = fields.next()?.strip_prefix('%')?.parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    match dead {
        "0" => pid
            .parse::<u32>()
            .ok()
            .filter(|pid| *pid > 1 && *pid <= i32::MAX as u32)
            .map(|pid| Some((pid, session, pane))),
        "1" => Some(None),
        _ => None,
    }
}

#[test]
fn task_resources_require_the_exact_live_pane() {
    assert_eq!(pane_pid("a", "a|0|123|$2|%5\n"), Some(Some((123, 2, 5))));
    assert_ne!(
        pane_pid("a", "a|0|123|$2|%5"),
        pane_pid("a", "a|0|123|$2|%6")
    );
    assert_eq!(pane_pid("a", "a|1|123|$2|%5\n"), Some(None));
    assert_eq!(pane_pid("a", "||||\n"), Some(None));
    for malformed in [
        "b|0|123|$2|%5",
        "a|0|0|$2|%5",
        "a|0|-7|$2|%5",
        "a|0|12|$2|%5\nb|0|15|$2|%5",
        "a||123|$2|%5",
        "a|0|123|2|%5",
    ] {
        assert_eq!(pane_pid("a", malformed), None);
    }
}

fn cursor(session: &TerminalSession) -> String {
    format!("{}:{}", session.created_ms, session.id)
}
fn parse_cursor(value: Option<String>) -> Result<(i64, String)> {
    let Some(value) = value else {
        return Ok((i64::MIN, String::new()));
    };
    let invalid = || Fail::Domain(TerminalError::InvalidCursor);
    if value.len() > limits::CURSOR_BYTES {
        return Err(invalid());
    }
    let (created, id) = value.split_once(':').ok_or_else(invalid)?;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(invalid());
    }
    Ok((created.parse().map_err(|_| invalid())?, id.to_owned()))
}
/// What tmux says about one live session.
struct Live {
    command: String,
    path: Option<String>,
}
fn observe(items: &mut [TerminalSession], live: &HashMap<String, Live>) {
    for item in items {
        if let Some(session) = live.get(&item.id) {
            item.alive = true;
            item.command = limits::command_preview(&session.command);
            item.current_path = session.path.clone();
        } else {
            item.command = limits::command_preview(&item.command);
        }
    }
}
fn bytes<T: serde::Serialize>(value: &T) -> Result<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(|error| Fail::Internal(format!("measure terminal page: {error}")))
}

impl TerminalService {
    /// Internal observation only. A shell and an agent can never claim the same session.
    /// Return the PID, tmux session number and pane number so all three can be checked again.
    pub async fn resource_pane(
        &self,
        id: &str,
        kind: crate::SessionKind,
    ) -> Result<Option<(u32, u32, u32)>> {
        let target = crate::tmux::Tmux::target(id).map_err(tmux_error)?;
        let key = id.to_owned();
        let owner = self
            .db
            .read(move |tx| store::get(tx, &key))
            .await
            .internal("read terminal owner")?
            .ok_or_else(|| TerminalError::NotFound { id: id.into() })?;
        if owner.kind != kind {
            return Err(TerminalError::AgentOwned.into());
        }
        let line = self
            .tmux
            .run(&[
                "display-message",
                "-p",
                "-t",
                &target,
                "#{session_name}|#{pane_dead}|#{pane_pid}|#{session_id}|#{pane_id}",
            ])
            .await
            .map_err(tmux_error)?;
        pane_pid(id, &line).ok_or_else(|| Fail::Internal("unreadable terminal identity".into()))
    }

    async fn live_sessions(&self) -> Result<HashMap<String, Live>> {
        let mut live = HashMap::new();
        for session in self.tmux.list().await.map_err(tmux_error)? {
            let path = match without_deleted_mark(&session.path).await {
                Some(removed) => removed.to_path_buf(),
                None => session.path,
            };
            let observed = Live {
                command: session.command,
                // A folder `create` would refuse, such as one with a line break, is left out.
                path: path
                    .to_str()
                    .filter(|path| !path.is_empty() && !path.contains(char::is_control))
                    .map(str::to_owned),
            };
            live.insert(session.name, observed);
        }
        Ok(live)
    }

    /// Internal summaries inspect every session, independently of bounded RPC pages.
    pub async fn all_sessions(&self, project_id: Option<&str>) -> Result<Vec<TerminalSession>> {
        let project_id = project_id.map(str::to_owned);
        let mut items = self
            .db
            .read(move |tx| store::all(tx, project_id.as_deref()))
            .await
            .internal("all terminal metadata")?;
        observe(&mut items, &self.live_sessions().await?);
        Ok(items)
    }

    pub async fn list(&self, params: ListSessions) -> Result<SessionList> {
        let after = parse_cursor(params.after_id)?;
        let live = self.live_sessions().await?;
        let (mut items, rev) = self
            .db
            .read(move |tx| {
                Ok((
                    store::page(tx, params.project_id.as_deref(), after.0, &after.1)?,
                    current_rev(tx)?,
                ))
            })
            .await
            .internal("list bounded terminal page")?;
        // The revision describes DB metadata. tmux liveness, command and folder are a separate observation.
        observe(&mut items, &live);
        let mut page = SessionList {
            rev: rev.to_string(),
            items: vec![],
            next_after_id: None,
        };
        let mut used = bytes(&page)?;
        // Conservative JSON-escaped cursor reserve also covers negative legacy timestamps.
        let reserve = ",\"nextAfterId\":".len() + 2 + limits::CURSOR_BYTES * 6;
        for item in items {
            let size = bytes(&item)? + usize::from(!page.items.is_empty());
            if page.items.len() == limits::PAGE_ROWS || used + size + reserve > limits::PAGE_BYTES {
                page.next_after_id = page.items.last().map(cursor);
                if page.items.is_empty() {
                    return Err(Fail::Internal(
                        "terminal metadata row exceeds page budget".into(),
                    ));
                }
                break;
            }
            used += size;
            page.items.push(item);
        }
        Ok(page)
    }
}
