//! omp owns the transport. Its host call ID, unlike the model ID, addresses the result.
use super::{Session, Why};
use crate::{
    adapter::{
        Event, Step,
        rpc::{asked, wire::Line},
    },
    ask_wire::{MAX_ASK, MAX_ASKS},
    delegate::{Asked, TOOLS, own_tool},
    model::text::short_id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct Host {
    active: bool,
    /// None while waiting, then the number of the single write in flight.
    waiting: BTreeMap<String, Option<u64>>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Call {
    id: String,
    tool_name: String,
    arguments: Option<Box<RawValue>>,
    target_id: String,
}

impl Host {
    pub(super) fn registered(&mut self, step: &mut Step, success: bool, line: &Line<'_>) {
        #[derive(Default, Deserialize)]
        struct Reply {
            data: Names,
        }
        #[derive(Default, Deserialize)]
        struct Names {
            #[serde(rename = "toolNames")]
            names: Vec<String>,
        }
        let names = line.read::<Reply>().data.names;
        self.active = success
            && names.len() == TOOLS.len()
            && TOOLS
                .iter()
                .all(|t| names.contains(&format!("devbox_{}", t.name)));
        step.events.push(Event::Delegates(self.active));
    }

    pub(super) fn cancel(&mut self, step: &mut Step, line: &Line<'_>) {
        let call = line.read::<Call>().target_id;
        if self.waiting.remove(&call).is_some() {
            step.events.push(Event::AskOver { call });
        }
    }

    pub(super) fn wrote(&mut self, step: &mut Step, id: u64) {
        self.waiting.retain(|call, write| {
            if *write == Some(id) {
                step.events.push(Event::Told { call: call.clone() });
                return false;
            }
            true
        });
    }

    pub(super) fn not_written(&mut self, id: u64) {
        for write in self.waiting.values_mut() {
            write.take_if(|number| *number == id);
        }
    }
}

fn result(error: bool, text: &str) -> Value {
    let mut result = json!({"result":{"content":[{"type":"text","text":text}]}});
    if error {
        result["isError"] = true.into();
    }
    result
}

impl Session {
    pub(super) fn register(&mut self, step: &mut Step) {
        if self.0.open.delegate.is_none() {
            return;
        }
        let tools = TOOLS.map(|tool| {
            let name = format!("devbox_{}", tool.name);
            let properties = tool
                .fields
                .iter()
                .map(|field| (*field, json!({"type": "string"})))
                .collect::<BTreeMap<_, _>>();
            json!({
                "name":name, "label":name, "description":tool.description, "loadMode":"essential",
                "parameters":{
                    "type":"object", "required":tool.fields, "properties":properties,
                    "additionalProperties":false
                }
            })
        });
        if std::mem::take(&mut self.0.host.active) {
            step.events.push(Event::Delegates(false));
        }
        self.0.pipe.give_up(|why| *why == Why::HostTools);
        self.0.pipe.ask(
            step,
            Why::HostTools,
            "set_host_tools",
            json!({"tools":tools}),
        );
    }

    pub(super) fn approve_host_tool(&self, q: &asked::Asked) -> bool {
        let Some(name) = q.title.strip_prefix("Allow tool: ") else {
            return false;
        };
        self.0.host.active
            && q.method == "select"
            && q.approval
            && !q.unread
            && !q.id.is_empty()
            && !q.tool_call_id.is_empty()
            && q.parent_tool_call_id.is_empty()
            && own_tool(None, name, &self.0.open).is_some()
            && self
                .0
                .talk
                .calls
                .get(&short_id(&q.tool_call_id))
                .is_none_or(|call| call.name == name)
            && q.options.iter().any(|v| v == "Approve")
    }

    pub(super) fn host_call(&mut self, step: &mut Step, line: &Line<'_>) {
        let Call {
            id,
            tool_name,
            arguments,
            ..
        } = line.read();
        let host = &mut self.0.host;
        if id.is_empty() || host.waiting.contains_key(&id) {
            return;
        }
        let args = arguments.as_deref().map(RawValue::get).unwrap_or_default();
        let name = own_tool(None, &tool_name, &self.0.open);
        let error = if !host.active {
            "Unknown delegation tool."
        } else if args.len() > MAX_ASK || line.mended() || !args.starts_with('{') {
            "Invalid delegation arguments."
        } else if host.waiting.len() >= MAX_ASKS {
            "Too many pending calls."
        } else if let Some(name) = name {
            host.waiting.insert(id.clone(), None);
            step.events.push(Event::Asked(Asked {
                call: id,
                name: name.into(),
                arguments: args.into(),
            }));
            return;
        } else {
            "Unknown delegation tool."
        };
        self.0.pipe.host_result(step, &id, result(true, error));
    }

    pub(super) fn tell(&mut self, step: &mut Step, call: String, error: bool, text: String) {
        if let Some(write @ None) = self.0.host.waiting.get_mut(&call) {
            *write = Some(self.0.pipe.host_result(step, &call, result(error, &text)));
        }
    }
}
