//! What the card of an approval shows of its request, and whether that is all of it.

use super::Session;
use super::part::{Call, Remark};
use super::wire::ToolCall;
use crate::model::text::visible;
use crate::model::{ChatAsk, ChatItemBody, PermissionAction};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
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
            reason = self.remarks(call, own, &chosen, whole);
            // A form of the tool's own that stands in for a diff has to name the same files.
            let dropped = !call.diffs.is_empty() && !self.part.whole_diffs();
            let stands = !dropped || shaped.is_none_or(|shaped| self.same_files(call, &shaped));
            let all = match chosen {
                Call::Files(changes) => {
                    action = PermissionAction::Files;
                    let hidden = changes.iter().any(|change| change.hidden);
                    files = self.files(changes, visible);
                    !hidden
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
            };
            // A tool that is named says what it was called with.
            all && stands && (name.is_none() || call.input.is_some())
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

    fn same_files(&self, call: &ToolCall, shaped: &Call) -> bool {
        let Call::Files(changes) = shaped else {
            return false;
        };
        let path = |path: &String| self.absolute(path.clone());
        let named: BTreeSet<String> = changes.iter().map(|change| path(&change.path)).collect();
        let diffed: BTreeSet<String> = call.diffs.iter().map(|diff| path(&diff.path)).collect();
        named == diffed
    }

    /// Whether the diffs that are shown have this value of an input field. Only the file and its
    /// whole content can be looked for in them.
    fn in_diffs(&self, call: &ToolCall, field: &str, value: &Value) -> bool {
        let Some(value) = value.as_str() else {
            return true;
        };
        match field {
            "path" => {
                let value = self.absolute(value.to_owned());
                let mut paths = call.diffs.iter().map(|diff| diff.path.clone());
                paths.any(|path| self.absolute(path) == value)
            }
            "content" => call.diffs.iter().any(|diff| diff.new == value),
            _ => true,
        }
    }

    /// A line for each input field the body does not show in its own place. `own` = the kind of
    /// the form the tool's own part gives this call. `whole`: the body is the input itself, and
    /// only the words that say what it does are added.
    fn remarks(
        &self,
        call: &ToolCall,
        own: Option<std::mem::Discriminant<Call>>,
        chosen: &Call,
        whole: bool,
    ) -> Vec<String> {
        let name = call.name.as_deref().unwrap_or_default();
        // The part says `Shown` of the fields of its own form, which may not be what is shown.
        let as_formed = own == Some(discriminant(chosen));
        let unnamed_command = own.is_none() && matches!(chosen, Call::Command { .. });
        let diffs = !call.diffs.is_empty() && self.part.whole_diffs();
        // A flag the part has words for when it is on says nothing when it is off.
        let off = |field: &str, value: &Value| {
            let says = |on| {
                matches!(
                    self.part.remark(name, field, &Value::Bool(on)),
                    Remark::Words(_)
                )
            };
            *value == Value::Bool(false) && says(true) && !says(false)
        };
        let fields = call.input.iter().flatten();
        fields
            .filter(|(field, value)| !self.part.idle(field) && !off(field, value))
            .filter_map(|(field, value)| {
                let listed = || {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    (!whole).then(|| visible(&format!("{field}: {value}")))
                };
                match self.part.remark(name, field, value) {
                    Remark::Words(words) => Some(words.to_owned()),
                    Remark::Shown if as_formed && (!diffs || self.in_diffs(call, field, value)) => {
                        None
                    }
                    _ if unnamed_command && field == "command" => None,
                    Remark::Shown | Remark::Listed => listed(),
                }
            })
            .collect()
    }
}
