//! The form of a question: the fields its card shows and how their answers go back.

use super::part::Part;
use super::wire::FormRequest;
use crate::model::text::visible;
use crate::model::{ChatField, FieldAnswer, FieldKind, FieldOption, is_date};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

/// The type a field's answer goes back as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Type {
    #[default]
    Text,
    Number,
    Integer,
    Boolean,
    Date,
    One,
    Many,
}

/// What is kept of a field to write its answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Slot {
    name: String,
    kind: Type,
    /// What can be picked: the words on the card and the tool's value for them.
    values: Vec<(String, String)>,
    /// The field that takes a typed answer of this one.
    typed: Option<String>,
}

/// The fields of the card and their slots, in the order they were written. `None`: something of
/// the form cannot be shown.
pub(super) fn read(part: &dyn Part, form: &FormRequest) -> Option<(Vec<ChatField>, Vec<Slot>)> {
    if form.unreadable
        || form
            .required
            .iter()
            .any(|key| !form.properties.iter().any(|(name, _)| name == key))
    {
        return None;
    }
    let mut fields = Vec::new();
    let mut slots: Vec<Slot> = Vec::new();
    for (name, property) in &form.properties {
        if slots.iter().any(|slot| slot.name == *name) {
            return None;
        }
        let (mut field, slot) = one(name, property)?;
        field.required = form.required.contains(name);
        fields.push(field);
        slots.push(slot);
    }
    // A field that only takes what is typed for another is not shown by itself.
    let mut pairs = Vec::new();
    for (at, slot) in slots.iter().enumerate() {
        let owner = part.typed(&slot.name).and_then(|owner| {
            slots.iter().position(|other| {
                other.name == owner && matches!(other.kind, Type::One | Type::Many | Type::Boolean)
            })
        });
        if let Some(owner) = owner
            && slot.kind == Type::Text
        {
            pairs.push((owner, at));
        }
    }
    for &(owner, at) in &pairs {
        slots[owner].typed = Some(slots[at].name.clone());
        fields[owner].other = true;
        if fields[at].secret {
            fields[owner].secret = true;
            fields[owner].preset.clear();
        }
    }
    let hidden = |name: &str| {
        let mut owners = slots.iter().map(|slot| slot.typed.as_deref());
        owners.any(|typed| typed == Some(name))
    };
    fields.retain(|field| !hidden(&field.name));
    let shown = |slot: &Slot| fields.iter().any(|field| field.name == slot.name);
    slots.retain(shown);
    Some((fields, slots))
}

fn one(name: &str, property: &RawValue) -> Option<(ChatField, Slot)> {
    let property: Map<String, Value> = serde_json::from_str(property.get()).ok()?;
    let text = |key: &str| match property.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(value) => value.as_str().map(Some),
    };
    let (title, description) = (text("title")?, text("description")?);
    let label = match (title, description) {
        (Some(title), Some(description)) => format!("{title}: {description}"),
        (title, description) => title.or(description).unwrap_or(name).to_owned(),
    };
    let mut options: Vec<Choice> = Vec::new();
    let (slot, kind) = match text("type")?? {
        "boolean" => {
            options = vec![choice("true", "예", None), choice("false", "아니요", None)];
            (Type::Boolean, FieldKind::One)
        }
        "number" => (Type::Number, FieldKind::Number),
        "integer" => (Type::Integer, FieldKind::Number),
        "array" => {
            options = choices(property.get("items")?.as_object()?)??;
            (Type::Many, FieldKind::Many)
        }
        "string" => match choices(&property)? {
            Some(listed) => {
                options = listed;
                (Type::One, FieldKind::One)
            }
            None if text("format")? == Some("date") => (Type::Date, FieldKind::Date),
            None => (Type::Text, FieldKind::Text),
        },
        _ => return None,
    };
    // What is picked is told by the words on the card, so they name one value each.
    let mut said = HashMap::new();
    for (option, value) in &options {
        if said
            .insert(option.label.as_str(), value)
            .is_some_and(|other| other != value)
        {
            return None;
        }
    }
    // A preset is written as the card shows it: the words of an option, or the text itself.
    let written = |value: &Value| {
        let value = match value {
            Value::String(text) => text.clone(),
            Value::Bool(_) | Value::Number(_) => value.to_string(),
            _ => return None,
        };
        if options.is_empty() {
            return Some(Some(visible(&value)));
        }
        let listed = options.iter().find(|(_, listed)| *listed == value);
        Some(listed.map(|(option, _)| option.value.clone()))
    };
    let secret = text("format")? == Some("password")
        || property.get("writeOnly").and_then(Value::as_bool) == Some(true);
    let preset = match property.get("default").filter(|_| !secret) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(all)) => all.iter().map(written).collect::<Option<_>>()?,
        Some(value) => vec![written(value)?],
    };
    let preset = preset.into_iter().flatten().collect();
    let values = options
        .iter()
        .map(|(option, value)| (option.value.clone(), value.clone()))
        .collect();
    let options = options.into_iter().map(|(option, _)| option).collect();
    let field = ChatField {
        name: name.to_owned(),
        label: visible(&label),
        kind,
        options,
        preset,
        secret,
        ..ChatField::default()
    };
    let slot = Slot {
        name: name.to_owned(),
        kind: slot,
        values,
        typed: None,
    };
    Some((field, slot))
}

/// An option of the card and the tool's value for it.
type Choice = (FieldOption, String);

/// The options of `oneOf`, `anyOf` or `enum`: `Some(None)` without any of them, `None` for one
/// that cannot be used.
fn choices(property: &Map<String, Value>) -> Option<Option<Vec<Choice>>> {
    if let Some(listed) = property.get("oneOf").or_else(|| property.get("anyOf")) {
        let listed = listed.as_array()?.iter().map(|listed| {
            let text = |key: &str| match listed.get(key) {
                None | Some(Value::Null) => Some(None),
                Some(value) => value.as_str().map(Some),
            };
            let value = listed.get("const")?.as_str()?;
            let title = text("title")?.filter(|title| !title.is_empty());
            Some(choice(value, title.unwrap_or(value), text("description")?))
        });
        let listed: Vec<_> = listed.collect::<Option<_>>()?;
        return (!listed.is_empty()).then_some(Some(listed));
    }
    let Some(listed) = property.get("enum") else {
        return Some(None);
    };
    let listed = listed.as_array()?.iter().map(|value| {
        let value = value.as_str()?;
        Some(choice(value, value, None))
    });
    let listed: Vec<_> = listed.collect::<Option<_>>()?;
    (!listed.is_empty()).then_some(Some(listed))
}

/// The card's value is the words as the tool gave them.
fn choice(value: &str, words: &str, description: Option<&str>) -> Choice {
    let option = FieldOption {
        value: words.to_owned(),
        label: visible(words),
        description: description.map(visible),
    };
    (option, value.to_owned())
}

/// The `content` of an accepted form. `None` for a field the card does not have and for a value
/// that cannot be made into its type. A field without a value is left out.
pub(super) fn content(slots: &[Slot], answers: &[FieldAnswer]) -> Option<Map<String, Value>> {
    let mut content = Map::new();
    for (at, answer) in answers.iter().enumerate() {
        let slot = slots.iter().find(|slot| slot.name == answer.name)?;
        if answers[..at]
            .iter()
            .any(|earlier| earlier.name == answer.name)
        {
            return None;
        }
        // Words on the card are that option; any other text was typed.
        let value_of = |words: &str| {
            let mut listed = slot.values.iter();
            listed
                .find(|(listed, _)| listed == words)
                .map(|(_, value)| value.as_str())
        };
        // An option may itself be the empty string.
        let given = answer.values.iter().map(String::as_str);
        let given = given.filter(|words| !words.is_empty() || value_of(words).is_some());
        let mut listed: Vec<&str> = Vec::new();
        let mut typed: Vec<&str> = Vec::new();
        for words in given {
            match slot.kind {
                Type::One | Type::Many | Type::Boolean => match value_of(words) {
                    Some(value) => listed.push(value),
                    None => typed.push(words),
                },
                _ => listed.push(words),
            }
        }
        if let Some(field) = &slot.typed {
            if !typed.is_empty() {
                content.insert(field.clone(), Value::String(typed.join(", ")));
            }
        } else if !typed.is_empty() {
            return None;
        }
        let value = match (slot.kind, listed.as_slice()) {
            (_, []) => continue,
            (Type::Many, all) => all.iter().map(|value| Value::from(*value)).collect(),
            (kind, &[value]) => typed_value(kind, value)?,
            _ => return None,
        };
        content.insert(slot.name.clone(), value);
    }
    Some(content)
}

fn typed_value(kind: Type, value: &str) -> Option<Value> {
    let number = || {
        let trimmed = value.trim() == value;
        serde_json::from_str::<Number>(value)
            .ok()
            .filter(|_| trimmed)
    };
    match kind {
        Type::Number => number().map(Value::Number),
        Type::Integer => number()
            .filter(|number| number.is_i64() || number.is_u64())
            .map(Value::Number),
        Type::Boolean => value.parse().ok().map(Value::Bool),
        Type::Date => is_date(value).then(|| value.into()),
        Type::Text | Type::One | Type::Many => Some(value.into()),
    }
}
