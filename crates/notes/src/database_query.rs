//! Filters, sorts and groups typed rows. Pure.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::cell_types::Typed;
use crate::database_index::RowProblem;
use crate::database_model::Cell;
use crate::definition::{Definition, Dir, Filter, Op, Sort, View, ViewType, number};
use crate::properties::CellValue;

pub(crate) struct TypedRow {
    pub rev: Option<String>,
    pub path: String,
    pub id: Option<String>,
    pub title: String,
    /// Only the properties that have a value.
    pub cells: BTreeMap<String, (Cell, Option<Typed>)>,
    pub problem: Option<RowProblem>,
}

/// `Err` is the place of the first filter the row does not pass.
pub(crate) fn passes(row: &TypedRow, filters: &[Filter]) -> Result<(), usize> {
    match filters.iter().position(|filter| !holds(row, filter)) {
        Some(place) => Err(place),
        None => Ok(()),
    }
}

fn holds(row: &TypedRow, filter: &Filter) -> bool {
    let wanted = match &filter.value {
        Some(CellValue::Text(text)) => std::slice::from_ref(text),
        Some(CellValue::List(items)) => items.as_slice(),
        None => &[],
    };
    if filter.key == "title" {
        return match filter.op {
            Op::Empty => false,
            Op::Filled => true,
            Op::Contains => wanted.iter().any(|w| contains(&row.title, w)),
            Op::Is => wanted.first() == Some(&row.title),
            _ => false,
        };
    }
    let Some((cell, typed)) = row.cells.get(&filter.key) else {
        return filter.op == Op::Empty;
    };
    match filter.op {
        Op::Empty => return false,
        Op::Filled => return true,
        _ => {}
    }
    // A value that does not fit its type passes no other filter.
    let Some(typed) = typed else {
        return false;
    };
    let first = wanted.first().map(String::as_str);
    // The stored items: a choice that a filter names is one the definition has.
    let has = |item: &String| match &cell.value {
        Some(CellValue::List(items)) => items.contains(item),
        _ => false,
    };
    match (filter.op, typed) {
        (Op::Contains, Typed::Text(text)) => first.is_some_and(|w| contains(text, w)),
        (Op::Is, Typed::Text(text)) => first == Some(text),
        (Op::Is, Typed::Bool(on)) => first == Some(if *on { "true" } else { "false" }),
        (Op::Is, Typed::Choice(_)) => cell.value == filter.value,
        (op, Typed::Number(value)) => {
            let bound = |w: &String| w.parse::<f64>().ok().filter(|_| number(w));
            let bounds: Vec<f64> = wanted.iter().filter_map(bound).collect();
            bounds.len() == wanted.len() && in_range(op, value, &bounds)
        }
        (op, Typed::Date(value)) => in_range(op, value, wanted),
        (Op::Any, Typed::Choices(_)) => wanted.iter().any(has),
        (Op::All, Typed::Choices(_)) => wanted.iter().all(has),
        _ => false,
    }
}

/// `between` has both ends.
fn in_range<T: PartialOrd>(op: Op, value: &T, bounds: &[T]) -> bool {
    match (op, bounds) {
        (Op::Is, [b]) => value == b,
        (Op::Before, [b]) => value < b,
        (Op::After, [b]) => value > b,
        (Op::Between, [from, to]) => value >= from && value <= to,
        _ => false,
    }
}

fn contains(text: &str, wanted: &str) -> bool {
    text.to_lowercase().contains(&wanted.to_lowercase())
}

/// The rows of a view: one group for a table, one for each choice and one for the rest
/// for a board.
pub(crate) fn arrange(
    definition: &Definition,
    view: &View,
    mut rows: Vec<TypedRow>,
) -> Vec<(Option<String>, Vec<TypedRow>)> {
    rows.retain(|row| passes(row, &view.filters).is_ok());
    rows.sort_by(|a, b| {
        let by_key = view.sort.iter().map(|sort| compare(a, b, sort));
        by_key
            .fold(Ordering::Equal, Ordering::then)
            .then_with(|| name(a).cmp(name(b)))
            // Rows may share an ID; the order stays whole.
            .then_with(|| a.path.cmp(&b.path))
    });
    let Some(key) = view
        .group_by
        .as_ref()
        .filter(|_| view.r#type == ViewType::Board)
    else {
        return vec![(None, rows)];
    };
    let grouped = definition.fields.iter().find(|field| field.key == *key);
    let choices = grouped.and_then(|field| field.options.as_deref());
    let mut groups: Vec<(Option<String>, Vec<TypedRow>)> = choices
        .unwrap_or_default()
        .iter()
        .map(|choice| (Some(choice.value.clone()), Vec::new()))
        .collect();
    let rest = groups.len();
    groups.push((None, Vec::new()));
    for row in rows {
        let group = match row.cells.get(key) {
            Some((_, Some(Typed::Choice(place)))) => (*place).min(rest),
            _ => rest,
        };
        groups[group].1.push(row);
    }
    groups
}

fn name(row: &TypedRow) -> &str {
    row.id.as_deref().unwrap_or(&row.path)
}

/// By code point in lower case, then as written.
fn texts(a: &str, b: &str) -> Ordering {
    let lower = |s| str::chars(s).flat_map(char::to_lowercase);
    lower(a).cmp(lower(b)).then_with(|| a.cmp(b))
}

/// A value that fits, one that does not and none keep this order in both directions.
fn compare(a: &TypedRow, b: &TypedRow, sort: &Sort) -> Ordering {
    let turned = |order: Ordering| match sort.dir {
        Dir::Asc => order,
        Dir::Desc => order.reverse(),
    };
    if sort.key == "title" {
        return turned(texts(&a.title, &b.title));
    }
    let (a, b) = (a.cells.get(&sort.key), b.cells.get(&sort.key));
    let class = |cell: Option<&(Cell, Option<Typed>)>| match cell {
        Some((_, Some(_))) => 0,
        Some((_, None)) => 1,
        None => 2,
    };
    let (Some((_, Some(a))), Some((_, Some(b)))) = (a, b) else {
        return class(a).cmp(&class(b));
    };
    turned(match (a, b) {
        (Typed::Text(a), Typed::Text(b)) => texts(a, b),
        (Typed::Number(a), Typed::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
        (Typed::Date(a), Typed::Date(b)) => a.cmp(b),
        (Typed::Bool(a), Typed::Bool(b)) => a.cmp(b),
        (Typed::Choice(a), Typed::Choice(b)) => a.cmp(b),
        (Typed::Choices(a), Typed::Choices(b)) => a.cmp(b),
        // One field has one type.
        _ => Ordering::Equal,
    })
}
