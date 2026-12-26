//! A tool_use precedes the request that identifies its MCP server.
use super::{Session, items::Held, wire};
use crate::adapter::{Event, ItemUpdate, Open, Step};
use crate::delegate::own_tool;
use crate::model::ChatItemBody;

pub(super) fn mcp(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix("mcp__")?.split_once("__")
}

/// Keep the full name visible, without claiming ownership from a name alone.
pub(super) fn pending(open: &Open, body: &mut ChatItemBody) {
    if let ChatItemBody::Tool { server, name, .. } = body
        && own_tool(server.as_deref(), name, open).is_some()
        && let Some(prefix) = server.take()
    {
        *name = format!("mcp__{prefix}__{name}");
    }
}

impl Session {
    pub(super) fn delegation_call(
        &mut self,
        step: &mut Step,
        ask: &wire::CanUseTool,
        at: Option<usize>,
    ) -> bool {
        let raw = ask.tool_name.as_deref().unwrap_or_default();
        let Some((server, name)) = mcp(raw) else {
            return false;
        };
        if own_tool(Some(server), name, &self.0.open).is_none() {
            return false;
        }
        let ours = ask
            .mcp_server
            .as_ref()
            .is_none_or(|info| info.name.as_deref() == Some(server) && !info.other_source);
        let Some(at) = at else { return ours };
        let item = &mut self.0.items[at];
        let Held::Call { body, .. } = &mut item.held else {
            return false;
        };
        let ChatItemBody::Tool {
            server: held,
            name: tool,
            ..
        } = body.as_mut()
        else {
            return false;
        };
        if held.is_none() && tool == raw {
            if !ours {
                return false;
            }
            *held = Some(server.to_owned());
            *tool = name.to_owned();
        } else if held.as_deref() == Some(server) && tool == name {
            if ours {
                return true;
            }
            pending(&self.0.open, body);
        } else {
            return false;
        }
        step.events.push(Event::Item(ItemUpdate {
            key: item.key.clone(),
            turn: item.turn.clone(),
            open: true,
            body: (**body).clone(),
        }));
        ours
    }
}
