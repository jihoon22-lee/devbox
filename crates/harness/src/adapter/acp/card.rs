//! What the card of an approval shows of its request, and whether that is all of it.

use super::Session;
use super::part::{Call, Holds, Remark};
use super::wire::{ToolCall, ToolDiff};
use crate::model::text::visible;
use crate::model::{ChatAsk, ChatFileChange, ChatItemBody, MAX_OUTPUT, PermissionAction};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::mem::discriminant;

impl Session {
    /// What the card asks, from this request alone, and whether that is all of it.
    pub(super) fn approval(
        &self,
        call: &ToolCall,
        texts: &[String],
        places: &[String],
    ) -> (ChatAsk, bool) {
        let empty = Map::new();
        let input = call.input.as_ref().unwrap_or(&empty);
        let mut action = PermissionAction::Tool;
        let mut subject = String::new();
        let mut folder = None;
        let mut files = Vec::new();
        let mut paths = BTreeSet::new();
        let mut reason = Vec::new();
        // Without a name an empty input says as little as none.
        let bare = input.is_empty() && (call.input.is_none() || call.name.is_none());
        let shown = if bare && call.diffs.is_empty() {
            let title = if self.part.own_options() {
                call.name.as_ref().or(call.title.as_ref())
            } else {
                call.title.as_ref().or(call.name.as_ref())
            };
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
            let files_body = matches!(chosen, Call::Files(_));
            let from_diffs = files_body
                && !call.diffs.is_empty()
                && (self.part.whole_diffs() || shaped.is_none());
            // A folder only the command's own form would have shown.
            let lost = match &shaped {
                Some(Call::Command { folder, .. }) if !matches!(chosen, Call::Command { .. }) => {
                    folder.as_deref()
                }
                _ => None,
            };
            reason = self.remarks(call, own, &chosen, lost, whole, from_diffs);
            // Keep the original names before the folder and file rows are escaped.
            if let Call::Command {
                folder: Some(path), ..
            } = &chosen
                && !path.is_empty()
            {
                paths.insert(self.absolute(path.clone()));
            }
            if let Call::Files(changes) = &chosen {
                paths.extend(
                    changes
                        .iter()
                        .map(|change| self.absolute(change.path.clone())),
                );
                if let Some(name) = name.filter(|name| !self.part.edits_files(name)) {
                    reason.insert(0, visible(&format!("도구: {name}")));
                }
                let written = changes
                    .iter()
                    .any(|change| change.kind == ChatFileChange::Write);
                let mut content = self.fields(call, Holds::Content);
                if written && call.diffs.is_empty() && content.any(|value| value == "") {
                    reason.push(
                        "이 파일을 빈 파일로 만듭니다. 이미 있던 내용은 남지 않습니다.".into(),
                    );
                }
            }
            // Diffs the part does not show as they are need a body of the same files, and diffs
            // that stand in for the input have to be of what the input says.
            let dropped = !call.diffs.is_empty() && !self.part.whole_diffs();
            let stands =
                (!dropped || self.same_files(call, &chosen)) && (!from_diffs || self.answers(call));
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
                        // A tool without a name may run it anywhere, not in a shell of this PC.
                        if name.is_some() {
                            action = PermissionAction::Command;
                        }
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
        let show_target = call.name.is_none() || self.part.own_options();
        if show_target {
            let title = visible(call.title.as_deref().unwrap_or_default());
            // Only where it stands by itself: a word of a command says nothing of the tool.
            let stands = subject == title
                || subject.starts_with(&format!("{title}\n"))
                || reason.contains(&title)
                || files.iter().any(|file| file.path == self.file_of(&title));
            if !title.trim().is_empty() && !stands {
                reason.insert(0, title);
            }
        }
        let mut reason = reason.join("\n");
        if show_target && reason.len() <= MAX_OUTPUT {
            self.add_places(&mut reason, input, &mut paths, places);
        }
        // A literal escape and an invisible character can give distinct names the same label.
        let mut labels = BTreeSet::new();
        let shown = shown
            && reason.len() <= MAX_OUTPUT
            && paths.iter().all(|path| labels.insert(visible(path)));
        let ask = ChatAsk::Permission {
            action,
            subject,
            folder,
            files,
            reason: (!reason.is_empty()).then_some(reason),
        };
        (ask, shown)
    }

    /// Only paths shown in their own right count. A word in a command may refer to
    /// something else entirely, especially when the command changes folders.
    fn add_places(
        &self,
        reason: &mut String,
        input: &Map<String, Value>,
        paths: &mut BTreeSet<String>,
        places: &[String],
    ) {
        for (field, value) in input {
            if (field == "path" || self.part.holds(field) == Some(Holds::Path))
                && let Some(path) = value.as_str()
                && !path.is_empty()
                && (path.starts_with('/') || !input.contains_key("cwd"))
            {
                paths.insert(self.absolute(path.into()));
            }
        }
        for place in places {
            let path = self.absolute(place.clone());
            if !paths.insert(path.clone()) {
                continue;
            }
            if !reason.is_empty() {
                reason.push('\n');
            }
            reason.push_str("경로: ");
            reason.push_str(&visible(&path));
            // The common card bound will mark the cut.
            if reason.len() > MAX_OUTPUT {
                break;
            }
        }
    }

    fn same_files(&self, call: &ToolCall, body: &Call) -> bool {
        let Call::Files(changes) = body else {
            return false;
        };
        let path = |path: &String| self.file_of(path);
        let named: BTreeSet<String> = changes.iter().map(|change| path(&change.path)).collect();
        let diffed: BTreeSet<String> = call.diffs.iter().map(|diff| path(&diff.path)).collect();
        named == diffed
    }

    /// The file a path means, as far as its text says.
    fn file_of(&self, path: &str) -> String {
        resolved(&self.absolute(path.to_owned()))
    }

    /// Whether a path of the input can mean the file of a diff. The home folder is not known, so
    /// after `~/` only the rest is compared, and the card shows both paths.
    fn may_name(&self, named: &str, diffed: &str) -> bool {
        let Some(rest) = named.strip_prefix("~/") else {
            return self.file_of(named) == self.file_of(diffed);
        };
        let parts = rest.split('/').filter(|part| !matches!(*part, "" | "."));
        let parts: Vec<&str> = parts.collect();
        !parts.is_empty()
            && !parts.contains(&"..")
            && self
                .file_of(diffed)
                .ends_with(&format!("/{}", parts.join("/")))
    }

    /// The diffs of the file the input names; all of them when it names none.
    fn at_input<'a>(&'a self, call: &'a ToolCall) -> impl Iterator<Item = &'a ToolDiff> {
        call.diffs.iter().filter(move |diff| {
            let mut paths = self.fields(call, Holds::Path);
            paths.all(|named| {
                named
                    .as_str()
                    .is_some_and(|named| self.may_name(named, &diff.path))
            })
        })
    }

    fn fields<'a>(&'a self, call: &'a ToolCall, held: Holds) -> impl Iterator<Item = &'a Value> {
        let fields = call.input.iter().flatten();
        fields.filter_map(move |(field, value)| {
            (self.part.holds(field) == Some(held)).then_some(value)
        })
    }

    /// The diffs are of the file the input names, and change it when the input says so.
    fn answers(&self, call: &ToolCall) -> bool {
        let described = self
            .fields(call, Holds::Old)
            .ne(self.fields(call, Holds::New));
        let changes = || self.at_input(call).any(changed);
        self.at_input(call).next().is_some() && (call.name.is_none() || !described || changes())
    }

    /// Whether making the input's replacement in the old text gives the new one.
    fn gives(&self, call: &ToolCall, diff: &ToolDiff) -> bool {
        let one = |held| self.fields(call, held).next().and_then(Value::as_str);
        let (Some(old), Some(new)) = (one(Holds::Old), one(Holds::New)) else {
            return false;
        };
        let before = diff.old.as_deref().unwrap_or_default();
        let every = self.fields(call, Holds::Every).any(|value| value == true);
        if !every {
            return changed(diff) && before.replacen(old, new, 1) == diff.new;
        }
        // The length is compared first: replacing everywhere could make a huge text.
        let count = before.matches(old).count();
        let length =
            (before.len() - count * old.len()).saturating_add(count.saturating_mul(new.len()));
        changed(diff)
            && !old.is_empty()
            && length == diff.new.len()
            && before.replace(old, new) == diff.new
    }

    /// Whether the diffs that are shown have this value of an input field.
    fn in_diffs(&self, call: &ToolCall, field: &str, value: &Value) -> bool {
        let Some(value) = value.as_str() else {
            return false;
        };
        let mut diffs = self.at_input(call);
        match self.part.holds(field) {
            Some(Holds::Path) => diffs.any(|diff| self.file_of(value) == self.file_of(&diff.path)),
            Some(Holds::Content) => diffs.any(|diff| diff.new == value),
            Some(Holds::Old | Holds::New) => diffs.any(|diff| self.gives(call, diff)),
            Some(Holds::Every) | None => false,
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
        lost: Option<&str>,
        whole: bool,
        from_diffs: bool,
    ) -> Vec<String> {
        let name = call.name.as_deref().unwrap_or_default();
        // The part says `Shown` of the fields of its own form, which may not be what is shown.
        let as_formed = own == Some(discriminant(chosen));
        let unnamed_command = own.is_none() && matches!(chosen, Call::Command { .. });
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
            .filter(|(field, value)| {
                // A field that otherwise says nothing names the folder the command runs in.
                let idle = self.part.idle(field) && !(lost.is_some() && value.as_str() == lost);
                !idle && !off(field, value)
            })
            .flat_map(|(field, value)| {
                let listed = || {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    (!whole).then(|| visible(&format!("{field}: {value}")))
                };
                let held = || self.in_diffs(call, field, value);
                match self.part.remark(name, field, value) {
                    Remark::Words(words) => {
                        // The words do not hide a path that is not the one of the diffs.
                        let stray = from_diffs && self.part.holds(field) == Some(Holds::Path);
                        let stray = (stray && !held()).then(listed).flatten();
                        [Some(words.to_owned()), stray]
                    }
                    Remark::Shown if as_formed && (!from_diffs || held()) => [None, None],
                    _ if unnamed_command && field == "command" => [None, None],
                    Remark::Shown | Remark::Listed => [None, listed()],
                }
                .into_iter()
                .flatten()
            })
            .collect()
    }
}

/// An absolute path with `.`, `..` and `//` resolved as text: no disk is read.
fn resolved(path: &str) -> String {
    if !path.starts_with('/') {
        return path.to_owned();
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

fn changed(diff: &ToolDiff) -> bool {
    diff.old.as_deref() != Some(diff.new.as_str())
}
