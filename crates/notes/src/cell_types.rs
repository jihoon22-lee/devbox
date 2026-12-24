//! What a value is for each property type: how a stored one is shown, sorted and
//! filtered, and which new one is accepted. The app's editor follows the same rules
//! (`tests/fixtures/cell-values.json`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::database_index::StoredValue;
use crate::database_model::{Cell, CellIssue};
use crate::definition::{Choice, Field, FieldType, date, number};
use crate::properties::{CellValue, Form};
use crate::properties_write::Put;

const MAX_TEXT: usize = 1000;
/// How much of a longer value is shown.
const LONG_SHOWN: usize = 200;

/// Why a new value is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueProblem {
    Number,
    Date,
    Checkbox,
    Option { value: String },
    Long,
    Shape,
}

/// A value that fits its type, as it is compared.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Typed {
    Text(String),
    Number(f64),
    Date(String),
    Bool(bool),
    /// The place of the choice in the definition.
    Choice(usize),
    /// In the order of the definition, each once.
    Choices(Vec<usize>),
}

/// A stored value as shown. `(Cell { value: None, issue: None }, None)` is no value.
pub(crate) fn typed(field: &Field, stored: &StoredValue) -> (Cell, Option<Typed>) {
    if stored.form == Form::Unsupported {
        let raw = stored.raw.clone().unwrap_or_default();
        let line = stored.line;
        return (issue(None, CellIssue::Unread { raw, line }), None);
    }
    let Some(value) = stored.value.as_ref().filter(|value| !is_empty(value)) else {
        return (cell(None), None);
    };
    if field.r#type == FieldType::Multi {
        return several(field, value);
    }
    if length(value) > MAX_TEXT {
        return (issue(Some(start(value)), CellIssue::Long), None);
    }
    let invalid = || (issue(Some(value.clone()), CellIssue::Invalid), None);
    let CellValue::Text(text) = value else {
        return invalid();
    };
    let typed = match field.r#type {
        FieldType::Text | FieldType::Url => Typed::Text(text.clone()),
        FieldType::Number => match text.parse() {
            Ok(parsed) if number(text) => Typed::Number(parsed),
            _ => return invalid(),
        },
        FieldType::Date if date(text) => Typed::Date(text.clone()),
        FieldType::Checkbox if text == "true" || text == "false" => Typed::Bool(text == "true"),
        FieldType::Date | FieldType::Checkbox => return invalid(),
        FieldType::Select | FieldType::Status | FieldType::Multi => match place(field, text) {
            Some(place) => Typed::Choice(place),
            None => {
                let items = vec![text.clone()];
                return (unknown(field, value.clone(), items), None);
            }
        },
    };
    (cell(Some(value.clone())), Some(typed))
}

/// A `multi` value: every item once, and a line of text is one item. The choices it
/// has are used though others are unknown.
fn several(field: &Field, value: &CellValue) -> (Cell, Option<Typed>) {
    let mut items: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for item in list(value) {
        if seen.insert(item.as_str()) {
            items.push(item.clone());
        }
    }
    let (mut places, mut others) = (Vec::new(), Vec::new());
    for item in &items {
        match place(field, item) {
            Some(place) => places.push(place),
            None => others.push(item.clone()),
        }
    }
    let value = CellValue::List(items);
    if !others.is_empty() && length(&value) > MAX_TEXT {
        return (issue(Some(start(&value)), CellIssue::Long), None);
    }
    places.sort_unstable();
    let typed = (!places.is_empty()).then_some(Typed::Choices(places));
    match others.is_empty() {
        true => (cell(Some(value)), typed),
        false => (unknown(field, value, others), typed),
    }
}

/// Checks a new value and turns it into what is written. Items of `old` may stay
/// though the definition does not have them.
pub(crate) fn accept(
    field: &Field,
    new: Option<&CellValue>,
    old: Option<&CellValue>,
) -> Result<Put, ValueProblem> {
    let Some(new) = new.filter(|value| !is_empty(value)) else {
        return Ok(Put::Clear);
    };
    let kept: HashSet<&str> = old.map_or_else(HashSet::new, |old| {
        list(old).iter().map(String::as_str).collect()
    });
    let may = |item: &str| {
        if place(field, item).is_some() || kept.contains(item) {
            return Ok(());
        }
        let value = item.to_owned();
        Err(ValueProblem::Option { value })
    };
    if field.r#type == FieldType::Multi {
        let mut items: Vec<String> = Vec::new();
        for item in list(new) {
            may(item)?;
            if !items.contains(item) {
                items.push(item.clone());
            }
        }
        return Ok(Put::List(items));
    }
    let CellValue::Text(text) = new else {
        return Err(ValueProblem::Shape);
    };
    let bare = |fits: bool, problem: ValueProblem| match fits {
        true => Ok(Put::Bare(text.clone())),
        false => Err(problem),
    };
    match field.r#type {
        FieldType::Text | FieldType::Url if text.chars().count() > MAX_TEXT => {
            Err(ValueProblem::Long)
        }
        FieldType::Text | FieldType::Url => Ok(Put::Text(text.clone())),
        FieldType::Number => bare(number(text), ValueProblem::Number),
        FieldType::Date => bare(date(text), ValueProblem::Date),
        FieldType::Checkbox => bare(text == "true" || text == "false", ValueProblem::Checkbox),
        FieldType::Select | FieldType::Status | FieldType::Multi => {
            may(text)?;
            // An unknown one that stays is quoted as it needs.
            Ok(match place(field, text) {
                Some(_) => Put::Bare(text.clone()),
                None => Put::Text(text.clone()),
            })
        }
    }
}

/// An empty text or list is no value in every type.
fn is_empty(value: &CellValue) -> bool {
    match value {
        CellValue::Text(text) => text.is_empty(),
        CellValue::List(items) => items.is_empty(),
    }
}

fn list(value: &CellValue) -> &[String] {
    match value {
        CellValue::Text(text) => std::slice::from_ref(text),
        CellValue::List(items) => items,
    }
}

fn length(value: &CellValue) -> usize {
    list(value).iter().map(|item| item.chars().count()).sum()
}

/// The first 200 characters, of a list over its items.
fn start(value: &CellValue) -> CellValue {
    let mut left = LONG_SHOWN;
    let mut cut = |text: &String| -> String {
        let part: String = text.chars().take(left).collect();
        left -= part.chars().count();
        part
    };
    match value {
        CellValue::Text(text) => CellValue::Text(cut(text)),
        CellValue::List(items) => {
            let parts = items.iter().map(cut).filter(|part| !part.is_empty());
            CellValue::List(parts.collect())
        }
    }
}

fn choices(field: &Field) -> &[Choice] {
    field.options.as_deref().unwrap_or_default()
}

fn place(field: &Field, value: &str) -> Option<usize> {
    choices(field).iter().position(|c| c.value == value)
}

fn unknown(field: &Field, value: CellValue, items: Vec<String>) -> Cell {
    let suggest = items.iter().find_map(|item| {
        let named = choices(field).iter().find(|c| c.name == *item);
        named.map(|c| c.value.clone())
    });
    issue(Some(value), CellIssue::Unknown { items, suggest })
}

fn cell(value: Option<CellValue>) -> Cell {
    Cell { value, issue: None }
}

fn issue(value: Option<CellValue>, issue: CellIssue) -> Cell {
    Cell {
        value,
        issue: Some(issue),
    }
}
