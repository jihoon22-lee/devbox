//! A view belongs to one live inspector stream. There is no global view lookup,
//! address supplied by the iframe, or persistent authorization.
mod actions;
mod resources;
mod safe;
#[cfg(test)]
mod tests;

use super::{McpInput, McpList, McpViewEvent as Event, McpViewInput as Input, mirror::Catalog};
use crate::redact::Redactor;
use resources::Pages;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use uuid::Uuid;

pub(super) const MIME: &str = "text/html;profile=mcp-app";
pub(super) const MAX_EVENT: usize = 1024 * 1024;
const MAX_JSON: usize = 256 * 1024;
const CACHE: usize = 2 * 1024 * 1024;
pub(super) type Checked<T> = Result<T, &'static str>;

/// A complete, unambiguous tool catalog. Never infer an app grant from a
/// partially read page or from a descriptor returned by a call.
#[derive(Default)]
struct Book {
    entries: BTreeMap<String, Value>,
    cursor: Option<String>,
    pages: usize,
    bytes: usize,
}
impl Book {
    fn ready(&self) -> bool {
        self.pages > 0 && self.cursor.is_none()
    }
    fn add(&mut self, cursor: Option<&str>, result: &Value) -> Checked<()> {
        if self.ready() || self.cursor.as_deref() != cursor {
            return Err("tool_list_changed");
        }
        self.pages += 1;
        let entries = result["tools"].as_array().ok_or("view_protocol")?;
        self.bytes += result["tools"].to_string().len();
        if self.pages > 8 || self.bytes > MAX_JSON || entries.len() + self.entries.len() > 1000 {
            return Err("view_too_large");
        }
        for tool in entries {
            let name = tool["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("view_tool")?;
            if self.entries.insert(name.into(), tool.clone()).is_some() {
                return Err("tool_list_changed");
            }
        }
        self.cursor = match result.get("nextCursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(s))
                if !s.is_empty()
                    && s.len() <= 4096
                    && self.pages < 8
                    && cursor != Some(s.as_str()) =>
            {
                Some(s.clone())
            }
            _ => return Err("view_protocol"),
        };
        Ok(())
    }
    fn tool(&self, name: &str) -> Checked<&Value> {
        if !self.ready() {
            return Err("tool_list_changed");
        }
        self.entries.get(name).ok_or("view_tool")
    }
}

struct Receipt {
    id: String,
    tool: String,
    uri: String,
    input_json: String,
    result_json: String,
}
impl Receipt {
    fn bytes(&self) -> usize {
        self.id.len()
            + self.tool.len()
            + self.uri.len()
            + self.input_json.len()
            + self.result_json.len()
    }
}
struct Grant {
    request_id: String,
    view: String,
    expect: String,
    name: String,
    arguments: String,
    definition: Value,
}
struct Active {
    id: String,
    uri: String,
    grant: Option<Grant>,
}

enum Step {
    Open {
        result_id: String,
    },
    Resources(Box<Pages>),
    Read {
        uri: String,
        revision: u64,
    },
    Refresh {
        grant: Grant,
        fresh: Book,
        headers: Box<Catalog>,
    },
    Call,
}
pub(super) struct Work(Step);
impl Work {
    /// A recheck must filter exactly like the original HTTP catalog, retaining
    /// its own cross-page budget without modifying the live header mappings.
    pub fn filter_headers(&mut self, result: &mut Value) {
        if let Step::Refresh { headers, .. } = &mut self.0 {
            headers.record(result);
        }
    }
}

#[derive(Default)]
pub(super) enum Ticket {
    #[default]
    Inspector,
    Catalog(Option<String>),
    Resources(Box<Pages>),
    Source {
        name: String,
        arguments: String,
    },
    Denied(&'static str),
    View(Box<Work>),
}
impl Ticket {
    pub fn sent_call(&self) -> bool {
        matches!(self,Self::View(work) if matches!(work.0,Step::Call))
    }
    pub fn view(&self) -> bool {
        matches!(self, Self::View(_))
    }
    pub fn held(&self) -> usize {
        if let Self::Source { arguments, .. } = self {
            arguments.len()
        } else {
            0
        }
    }
}

pub(super) struct Job {
    pub method: &'static str,
    pub params: Value,
    pub ticket: Ticket,
}
impl Job {
    // Reserve the approved tool while re-reading every page of its catalog.
    // This name stays local and never becomes a parameter of tools/list.
    pub fn tool_name(&self) -> Option<&str> {
        if let Ticket::View(work) = &self.ticket
            && let Step::Refresh { grant, .. } = &work.0
        {
            return Some(&grant.name);
        }
        if self.method == "tools/call" {
            return self.params["name"].as_str();
        }
        None
    }
}
pub(super) enum Flow {
    Reply(Event),
    Send(Job),
}
fn request(method: &'static str, params: Value, step: Step) -> Flow {
    Flow::Send(Job {
        method,
        params,
        ticket: Ticket::View(Box::new(Work(step))),
    })
}
fn output(event: Event) -> Checked<Flow> {
    // Reserve enough for the outer tagged envelope and a fully escaped UI request ID.
    if serde_json::to_vec(&event)
        .map_err(|_| "view_protocol")?
        .len()
        > MAX_EVENT - 1024
    {
        return Err("view_too_large");
    }
    Ok(Flow::Reply(event))
}

#[derive(Default)]
pub(super) struct Apps {
    used: HashSet<String>,
    book: Book,
    receipts: VecDeque<Receipt>,
    refused: VecDeque<(String, &'static str)>,
    resources: BTreeMap<String, bool>,
    resource_epoch: u64,
    staging: Option<Box<Pages>>,
    active: Option<Active>,
}
impl Apps {
    pub fn reserve(&mut self, id: &str) -> bool {
        self.used.len() < 8192 && self.used.insert(id.into())
    }
    pub fn invalidate(&mut self) {
        self.book = Book::default();
        self.receipts.clear();
        self.refused.clear();
        self.forget_resources();
    }
    pub fn active(&self) -> Option<&str> {
        self.active.as_ref().map(|v| v.id.as_str())
    }
    pub fn close(&mut self) -> Option<String> {
        self.active.take().map(|v| v.id)
    }

    // A cancel can reach the stream after the approval response was emitted
    // but before the host saw it and had an expectation to dismiss.
    pub fn prepared(&mut self, id: &str) {
        if let Some(grant) = self.active.as_mut().and_then(|v| v.grant.as_mut()) {
            grant.request_id = id.to_owned();
        }
    }
    pub fn cancelled(&mut self, id: &str) {
        if let Some(view) = self.active.as_mut()
            && view.grant.as_ref().is_some_and(|g| g.request_id == id)
        {
            view.grant = None;
        }
    }

    pub fn revoked(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|v| self.resources.get(&v.uri) == Some(&false))
    }

    pub fn denied(&mut self, id: &str, reason: &'static str) {
        if self.refused.len() >= 8 {
            self.refused.pop_front();
        }
        self.refused.push_back((id.into(), reason));
    }

    pub fn inspect(&mut self, input: &McpInput, mask: &Redactor, held: usize) -> Ticket {
        match input {
            McpInput::List {
                what: McpList::Tools,
                cursor,
                ..
            } => Ticket::Catalog(cursor.clone()),
            McpInput::List {
                what: McpList::Resources,
                cursor,
                ..
            } => self.inspector_page(cursor.as_deref()),
            McpInput::Call {
                name,
                arguments_json,
                ..
            } if name.len() <= 128 => {
                let Ok(tool) = self.book.tool(name) else {
                    return Ticket::Inspector;
                };
                match safe::linked(tool) {
                    Err(reason) => Ticket::Denied(reason),
                    Ok(None) => Ticket::Inspector,
                    Ok(Some(_)) if held + arguments_json.len() > CACHE => {
                        Ticket::Denied("view_too_large")
                    }
                    Ok(Some(_)) => match safe::arguments(arguments_json, mask) {
                        Err(reason) => Ticket::Denied(reason),
                        Ok(_) => Ticket::Source {
                            name: name.clone(),
                            arguments: arguments_json.clone(),
                        },
                    },
                }
            }
            _ => Ticket::Inspector,
        }
    }

    pub fn capture(
        &mut self,
        id: &str,
        ticket: Ticket,
        result: &Value,
        mask: &Redactor,
    ) -> Checked<()> {
        match ticket {
            Ticket::Catalog(cursor) => {
                safe::json_text(&result["tools"], mask)?;
                self.book.add(cursor.as_deref(), result)?;
            }
            Ticket::Resources(pages) => {
                self.received_page(pages, result, mask)?;
            }
            Ticket::Denied(reason) => return Err(reason),
            Ticket::Source { name, arguments } if safe::successful(result) => {
                let tool = self.book.tool(&name)?;
                safe::tool(tool, mask)?;
                let uri = safe::linked(tool)?.ok_or("view_resource")?.to_owned();
                safe::arguments(&arguments, mask)?;
                let entry = Receipt {
                    id: id.into(),
                    tool: name,
                    uri,
                    input_json: arguments,
                    result_json: safe::json_text(result, mask)?,
                };
                self.receipts.push_back(entry);
                while self.receipts.len() > 8
                    || self.receipts.iter().map(Receipt::bytes).sum::<usize>() > CACHE
                {
                    self.receipts.pop_front();
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn mask(result: &mut Value, mask: &Redactor) {
        safe::mask(result, mask);
    }
}
