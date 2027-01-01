//! Per-owner chunk lanes and independently interleavable explicit triads.
//! IDs identify the assembled value, not an individual network frame.
use super::shape::{content, ensure, field, id, opt_id, optional, text};
use super::*;
use ExternalFault::Protocol;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Family {
    Text,
    Tool,
    Reasoning,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Chunk,
    Explicit,
    Closed,
}

struct Item {
    row: usize,
    mode: Mode,
    owner: String,
    role: String,
    parent: Option<String>,
    answered: bool,
}

#[derive(Default)]
pub(super) struct Items {
    by_id: HashMap<(Family, String), Item>,
    result_ids: HashSet<String>,
}

pub(super) fn emit(
    snapshot: &mut ExternalSnapshot,
    kind: ExternalEventKind,
    id: Option<&str>,
    name: Option<&str>,
    text: impl Into<String>,
) -> Checked<usize> {
    let row = snapshot.events.len();
    if row >= MAX_EVENTS {
        return Err(ExternalFault::TooLarge);
    }
    snapshot.events.push(ExternalEvent {
        kind,
        id: id.map(str::to_owned),
        name: name.map(str::to_owned),
        text: text.into(),
    });
    Ok(row)
}

impl Family {
    fn key(self) -> &'static str {
        match self {
            Self::Tool => "toolCallId",
            _ => "messageId",
        }
    }

    fn fields(self, event: &Value) -> Checked<Description<'_>> {
        let mut fields = Description::default();
        match self {
            Self::Text => {
                fields.name = optional(event, "name")?;
                fields.role = optional(event, "role")?;
                ensure(matches!(
                    fields.role,
                    None | Some("assistant" | "user" | "developer" | "system")
                ))?;
            }
            Self::Tool => {
                fields.name = optional(event, "toolCallName")?;
                fields.parent = opt_id(event, "parentMessageId")?;
            }
            Self::Reasoning => {}
        }
        Ok(fields)
    }
}

#[derive(Default)]
struct Description<'a> {
    name: Option<&'a str>,
    role: Option<&'a str>,
    parent: Option<&'a str>,
}

impl Items {
    // A lane is a subagent invocation, or "" for the parent. Global events
    // close every shorthand, while an unrelated lane leaves it untouched.
    pub(super) fn close_chunks(&mut self, lane: Option<&str>) {
        for item in self.by_id.values_mut() {
            if item.mode == Mode::Chunk && lane.is_none_or(|key| key == item.owner) {
                item.mode = Mode::Closed;
            }
        }
    }

    pub(super) fn balanced(&self, lane: Option<&str>) -> bool {
        self.by_id
            .values()
            .all(|item| item.mode == Mode::Closed || lane.is_some_and(|key| key != item.owner))
    }

    pub(super) fn pending(&self, snapshot: &ExternalSnapshot) -> Vec<String> {
        let mut rows: Vec<_> = self
            .by_id
            .iter()
            .filter_map(|((family, _), item)| {
                (*family == Family::Tool && !item.answered).then_some(item.row)
            })
            .collect();
        rows.sort_unstable();
        rows.into_iter()
            .filter_map(|row| snapshot.events[row].id.clone())
            .collect()
    }

    fn infer_chunk(&self, family: Family, lane: Option<&str>) -> Checked<String> {
        let mut found = None;
        let mut ambiguous = false;
        for ((kind, key), item) in &self.by_id {
            if *kind != family || item.mode != Mode::Chunk {
                continue;
            }
            if item.owner == lane.unwrap_or_default() {
                return Ok(key.clone());
            }
            if lane.is_none() {
                ambiguous |= found.is_some();
                found = Some(key.clone());
            }
        }
        ensure(!ambiguous)?;
        found.ok_or(Protocol)
    }

    fn open(
        &mut self,
        snapshot: &mut ExternalSnapshot,
        key: (Family, String),
        description: Description<'_>,
        lane: Option<&str>,
        mode: Mode,
    ) -> Checked<usize> {
        let (family, identifier) = &key;
        let Description { name, role, parent } = description;
        let role = role.unwrap_or("assistant");
        let inherited = parent
            .and_then(|p| self.by_id.get(&(Family::Text, p.to_owned())))
            .map(|p| p.owner.as_str());
        if let (Some(parent), Some(owner)) = (inherited, lane) {
            ensure(parent == owner)?;
        }
        let owner = lane.or(inherited).unwrap_or_default().to_owned();
        let kind = match family {
            Family::Text => match role {
                "assistant" => ExternalEventKind::Answer,
                "user" => ExternalEventKind::User,
                _ => ExternalEventKind::System,
            },
            Family::Reasoning => ExternalEventKind::Reasoning,
            Family::Tool => {
                ensure(name.is_some())?;
                ExternalEventKind::Tool
            }
        };
        self.close_chunks(Some(&owner));
        if let Some(item) = self.by_id.get_mut(&key) {
            let event = &snapshot.events[item.row];
            ensure(
                item.mode == Mode::Closed
                    && !item.answered
                    && item.owner == owner
                    && item.role == role
                    && event.name.as_deref() == name
                    && item.parent.as_deref() == parent,
            )?;
            item.mode = mode;
            return Ok(item.row);
        }
        let row = emit(snapshot, kind, Some(identifier), name, String::new())?;
        self.by_id.insert(
            key,
            Item {
                row,
                mode,
                owner,
                role: role.to_owned(),
                parent: parent.map(str::to_owned),
                answered: false,
            },
        );
        Ok(row)
    }

    fn chunk(
        &mut self,
        family: Family,
        event: &Value,
        lane: Option<&str>,
        snapshot: &mut ExternalSnapshot,
    ) -> Checked<()> {
        let delta = optional(event, "delta")?.unwrap_or_default();
        let key = match opt_id(event, family.key())? {
            Some(id) => id.to_owned(),
            None => self.infer_chunk(family, lane)?,
        };
        let key = (family, key);
        let desc = family.fields(event)?;
        let row = if let Some(item) = self.by_id.get(&key).filter(|item| item.mode == Mode::Chunk) {
            let current = &snapshot.events[item.row];
            ensure(
                lane.is_none_or(|l| l == item.owner)
                    && desc.name.is_none_or(|s| Some(s) == current.name.as_deref())
                    && desc.role.is_none_or(|s| s == item.role)
                    && desc
                        .parent
                        .is_none_or(|s| Some(s) == item.parent.as_deref()),
            )?;
            item.row
        } else {
            self.open(snapshot, key, desc, lane, Mode::Chunk)?
        };
        snapshot.events[row].text.push_str(delta);
        Ok(())
    }

    pub(super) fn apply(
        &mut self,
        event_type: &str,
        event: &Value,
        lane: Option<&str>,
        snapshot: &mut ExternalSnapshot,
    ) -> Checked<()> {
        let family = if event_type.starts_with("TOOL_") {
            Family::Tool
        } else if event_type.starts_with("REASONING_") {
            Family::Reasoning
        } else {
            Family::Text
        };
        if event_type.ends_with("_CHUNK") {
            return self.chunk(family, event, lane, snapshot);
        }
        let key = (family, id(event, family.key())?.to_owned());
        if event_type.ends_with("_START") {
            if family == Family::Reasoning {
                ensure(text(event, "role")? == "reasoning")?;
            }
            self.open(snapshot, key, family.fields(event)?, lane, Mode::Explicit)?;
            return Ok(());
        }
        let item = self.by_id.get(&key).ok_or(Protocol)?;
        ensure(lane.is_none_or(|key| key == item.owner))?;
        let owner = item.owner.clone();
        self.close_chunks(Some(&owner));
        let item = self.by_id.get_mut(&key).ok_or(Protocol)?;
        if event_type == "TOOL_CALL_RESULT" {
            let message_id = id(event, "messageId")?;
            let result = content(field(event, "content")?)?;
            ensure(optional(event, "role")?.is_none_or(|role| role == "tool"))?;
            ensure(
                item.mode == Mode::Closed
                    && !item.answered
                    && self.result_ids.insert(message_id.to_owned()),
            )?;
            let name = snapshot.events[item.row].name.clone();
            emit(
                snapshot,
                ExternalEventKind::ToolResult,
                Some(&key.1),
                name.as_deref(),
                result,
            )?;
            item.answered = true;
        } else {
            ensure(item.mode == Mode::Explicit)?;
            if event_type.ends_with("_END") {
                item.mode = Mode::Closed;
            } else {
                snapshot.events[item.row]
                    .text
                    .push_str(text(event, "delta")?);
            }
        }
        Ok(())
    }
}
