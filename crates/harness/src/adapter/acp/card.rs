//! What the card of an approval shows of its request, and whether that is all of it.

use super::Session;
use super::part::{Call, Remark};
use super::wire::ToolCall;
use crate::model::text::visible;
use crate::model::{ChatAsk, ChatItemBody, PermissionAction};
use serde_json::{Map, Value};
use std::mem::discriminant;

impl Session {
    /// What the card asks, from this request alone, and whether that is all of it.
    pub(super) fn approval(&self, call: &ToolCall, texts: &[String]) -> (ChatAsk, bool) {
        let empty = Map::new();
        let input = call.input.as_ref().unwrap_or(&empty);
        let mut action = PermissionAction::Tool;
        let mut subject = String::new();
        let mut folder = None;
        let mut files = Vec::new();
        let mut reason = Vec::new();
        let shown = if call.input.is_none() && call.diffs.is_empty() {
            let title = call.title.as_ref().or(call.name.as_ref());
            subject = title.map_or_else(String::new, |title| visible(title));
            false
        } else {
            let name = call.name.as_deref();
            let shaped = name.and_then(|name| self.shaped(name, call));
            let mut chosen = self.formed(name, call.title.as_deref(), call, false);
            // A tool's input that no form of its own shows is written out whole. A plan says
            // less than its input.
            let own = shaped.as_ref().map(discriminant);
            let plan = matches!(chosen, Call::Plan(_));
            let whole =
                plan || (matches!(chosen, Call::Tool { .. }) && own != Some(discriminant(&chosen)));
            if plan {
                chosen = Call::Tool {
                    name: name.or(call.title.as_deref()).unwrap_or_default().into(),
                    server: None,
                    input: Value::Object(input.clone()),
                };
            }
            if !whole {
                reason = self.remarks(name.unwrap_or_default(), input, own, &chosen);
            }
            match chosen {
                Call::Files(changes) => {
                    action = PermissionAction::Files;
                    files = self.files(changes, visible);
                    !files.iter().any(|file| reads_alike(&file.diff))
                }
                chosen => match self.item_body(chosen) {
                    ChatItemBody::Command {
                        command,
                        folder: place,
                        ..
                    } => {
                        action = PermissionAction::Command;
                        folder = place;
                        subject = command;
                        !subject.is_empty()
                    }
                    ChatItemBody::Tool {
                        name,
                        server,
                        input,
                        ..
                    } => {
                        let named = !name.is_empty();
                        subject = match server {
                            Some(server) => format!("{server} · {name}"),
                            None => name,
                        };
                        if !input.is_empty() {
                            subject = format!("{subject}\n{input}");
                        }
                        named
                    }
                    _ => false,
                },
            }
        };
        reason.extend(texts.iter().map(|text| visible(text)));
        let reason = reason.join("\n");
        let ask = ChatAsk::Permission {
            action,
            subject,
            folder,
            files,
            reason: (!reason.is_empty()).then_some(reason),
        };
        (ask, shown)
    }

    /// A line for each input field the body does not show in its own place. `own` = the kind of
    /// the form the tool's own part gives this call.
    fn remarks(
        &self,
        name: &str,
        input: &Map<String, Value>,
        own: Option<std::mem::Discriminant<Call>>,
        chosen: &Call,
    ) -> Vec<String> {
        // The part says `Shown` of the fields of its own form, which may not be what is shown.
        let as_formed = own == Some(discriminant(chosen));
        let unnamed_command = own.is_none() && matches!(chosen, Call::Command { .. });
        let fields = input.iter();
        fields
            .filter(|(field, value)| !self.part.idle(field) && **value != Value::Bool(false))
            .filter_map(|(field, value)| {
                let listed = || {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    Some(visible(&format!("{field}: {value}")))
                };
                match self.part.remark(name, field, value) {
                    Remark::Words(words) => Some(words.to_owned()),
                    Remark::Shown if as_formed => None,
                    _ if unnamed_command && field == "command" => None,
                    Remark::Shown | Remark::Listed => listed(),
                }
            })
            .collect()
    }
}

/// A hunk whose removed and added lines read the same changes something the card cannot show:
/// a written-out character and the character itself.
fn reads_alike(diff: &str) -> bool {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let mut added = false;
    for line in diff.lines().chain(["@@"]) {
        match line.split_at_checked(1) {
            Some(("@", _)) => {
                if !old.is_empty() && old == new {
                    return true;
                }
                old.clear();
                new.clear();
            }
            Some(("-", text)) => {
                old.push(text);
                added = false;
            }
            Some(("+", text)) => {
                new.push(text);
                added = true;
            }
            // The mark of a missing line end belongs to the side above it.
            Some(("\\", mark)) => {
                if added { &mut new } else { &mut old }.push(mark);
            }
            _ => {}
        }
    }
    false
}
