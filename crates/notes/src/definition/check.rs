//! What a definition may say. The first thing that is wrong stops the reading.

use std::collections::{HashMap, HashSet};

use super::{Choice, Field, FieldType, Filter, Op, ProblemKind, Sort, View, ViewType};
use crate::definition_json::Json;
use crate::ids::{valid_choice, valid_id, valid_key};
use crate::properties::CellValue;

const MAX_FIELDS: usize = 64;
const MAX_OPTIONS: usize = 200;
const MAX_VIEWS: usize = 32;
const MAX_FILTERS: usize = 16;
const MAX_SORTS: usize = 4;
const MAX_NAME: usize = 200;
const MAX_FILTER_TEXT: usize = 1000;
const MAX_NUMBER: usize = 64;

/// What is wrong and where, before the line is looked up.
pub(super) struct Bad {
    pub kind: ProblemKind,
    pub at: Option<String>,
    pub found: Option<String>,
}

fn bad(kind: ProblemKind, at: impl Into<String>, found: Option<String>) -> Bad {
    Bad {
        kind,
        at: Some(at.into()),
        found,
    }
}

fn shape(at: impl Into<String>) -> Bad {
    bad(ProblemKind::WrongShape, at, None)
}

fn over(at: impl Into<String>, count: usize, most: usize, unit: &str) -> Bad {
    let found = format!("{count}{unit}({most}{unit}까지)");
    bad(ProblemKind::Limit, at, Some(found))
}

/// An object of the JSON and its place, `""` for the top one.
struct At<'a> {
    json: &'a Json,
    path: String,
}

impl<'a> At<'a> {
    fn object(json: &'a Json, path: String) -> Result<Self, Bad> {
        match json {
            Json::Object(_) => Ok(At { json, path }),
            _ => Err(shape(path)),
        }
    }

    fn to(&self, name: &str) -> String {
        if self.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{name}", self.path)
        }
    }

    fn get(&self, name: &str) -> Option<&'a Json> {
        self.json.member(name)
    }

    fn need(&self, name: &str) -> Result<&'a Json, Bad> {
        self.get(name).ok_or_else(|| shape(self.to(name)))
    }

    fn text(&self, name: &str) -> Result<&'a str, Bad> {
        match self.need(name)? {
            Json::Text(text) => Ok(text),
            _ => Err(shape(self.to(name))),
        }
    }

    /// One of the words the type `T` is written as.
    fn word<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, Bad> {
        let word = self.text(name)?;
        serde_json::from_value(word.into()).map_err(|_| {
            bad(
                ProblemKind::UnknownType,
                self.to(name),
                Some(word.to_owned()),
            )
        })
    }

    /// The name a person reads.
    fn label(&self) -> Result<String, Bad> {
        let label = self.text("name")?;
        let count = label.chars().count();
        if count > MAX_NAME {
            return Err(over(self.to("name"), count, MAX_NAME, "자"));
        }
        if count == 0 || label.chars().any(char::is_control) {
            return Err(bad(
                ProblemKind::BadName,
                self.to("name"),
                Some(label.to_owned()),
            ));
        }
        Ok(label.to_owned())
    }

    /// An ID, a key or a choice value that no item before it has.
    fn name(
        &self,
        name: &str,
        valid: fn(&str) -> bool,
        seen: &mut HashSet<&'a str>,
    ) -> Result<String, Bad> {
        let text = self.text(name)?;
        let kind = if !valid(text) {
            ProblemKind::BadName
        } else if !seen.insert(text) {
            ProblemKind::Repeated
        } else {
            return Ok(text.to_owned());
        };
        Err(bad(kind, self.to(name), Some(text.to_owned())))
    }

    /// The items of a list with their places. A list that is not there is empty.
    fn list(&self, name: &str, most: usize) -> Result<Vec<(&'a Json, String)>, Bad> {
        let path = self.to(name);
        let items = match self.get(name) {
            None => return Ok(Vec::new()),
            Some(Json::List(items)) => items,
            Some(_) => return Err(shape(path)),
        };
        if items.len() > most {
            return Err(over(path, items.len(), most, "개"));
        }
        Ok(items
            .iter()
            .enumerate()
            .map(|(n, item)| (item, format!("{path}[{n}]")))
            .collect())
    }
}

pub(super) type Checked = (String, Vec<Field>, Vec<View>);

pub(super) fn check(json: &Json) -> Result<Checked, Bad> {
    let Json::Object(_) = json else {
        return Err(Bad {
            kind: ProblemKind::WrongShape,
            at: None,
            found: None,
        });
    };
    let top = At {
        json,
        path: String::new(),
    };
    // Nothing of another version is judged by this one's rules.
    match top.need("version")? {
        Json::Number(version) if version == "1" => {}
        Json::Number(version) => {
            let found = Some(version.clone());
            return Err(bad(ProblemKind::UnknownVersion, "version", found));
        }
        _ => return Err(shape("version")),
    }
    let id = top.name("id", valid_id, &mut HashSet::new())?;

    top.need("fields")?;
    let mut fields = Vec::new();
    let mut keys = HashSet::new();
    for (json, path) in top.list("fields", MAX_FIELDS)? {
        fields.push(field(&At::object(json, path)?, &mut keys)?);
    }

    top.need("views")?;
    let by_key: HashMap<&str, &Field> = fields.iter().map(|f| (f.key.as_str(), f)).collect();
    let mut views = Vec::new();
    let mut ids = HashSet::new();
    for (json, path) in top.list("views", MAX_VIEWS)? {
        views.push(view(&At::object(json, path)?, &mut ids, &by_key)?);
    }
    Ok((id, fields, views))
}

fn field<'a>(at: &At<'a>, keys: &mut HashSet<&'a str>) -> Result<Field, Bad> {
    let key = at.name("key", valid_key, keys)?;
    let r#type: FieldType = at.word("type")?;
    let name = at.label()?;
    let chooses = matches!(
        r#type,
        FieldType::Select | FieldType::Status | FieldType::Multi
    );
    if chooses != at.get("options").is_some() {
        return Err(shape(at.to("options")));
    }
    let mut options = None;
    if chooses {
        let mut seen = HashSet::new();
        let mut choices = Vec::new();
        for (json, path) in at.list("options", MAX_OPTIONS)? {
            let option = At::object(json, path)?;
            choices.push(Choice {
                value: option.name("value", valid_choice, &mut seen)?,
                name: option.label()?,
            });
        }
        options = Some(choices);
    }
    Ok(Field {
        key,
        r#type,
        name,
        options,
    })
}

/// The field a column, a filter or a sort names; `None` is the title.
fn target<'a>(
    fields: &HashMap<&str, &'a Field>,
    key: &str,
    path: String,
) -> Result<Option<&'a Field>, Bad> {
    match fields.get(key) {
        Some(field) => Ok(Some(field)),
        None if key == "title" => Ok(None),
        None => Err(bad(ProblemKind::UnknownName, path, Some(key.to_owned()))),
    }
}

fn view<'a>(
    at: &At<'a>,
    ids: &mut HashSet<&'a str>,
    fields: &HashMap<&str, &Field>,
) -> Result<View, Bad> {
    let id = at.name("id", valid_id, ids)?;
    let name = at.label()?;
    let r#type: ViewType = at.word("type")?;

    // The title is always the first column, so it is not one of the listed ones.
    let mut columns = Vec::new();
    let mut shown = HashSet::new();
    for (json, path) in at.list("columns", usize::MAX)? {
        let Json::Text(key) = json else {
            return Err(shape(path));
        };
        let kind = if !fields.contains_key(key.as_str()) {
            ProblemKind::UnknownName
        } else if !shown.insert(key) {
            ProblemKind::Repeated
        } else {
            columns.push(key.clone());
            continue;
        };
        return Err(bad(kind, path, Some(key.clone())));
    }

    let group_by = match r#type {
        ViewType::Table if at.get("groupBy").is_some() => return Err(shape(at.to("groupBy"))),
        ViewType::Table => None,
        ViewType::Board => {
            let key = at.text("groupBy")?;
            let Some(field) = fields.get(key) else {
                let found = Some(key.to_owned());
                return Err(bad(ProblemKind::UnknownName, at.to("groupBy"), found));
            };
            if !matches!(field.r#type, FieldType::Select | FieldType::Status) {
                return Err(shape(at.to("groupBy")));
            }
            Some(key.to_owned())
        }
    };

    let mut filters = Vec::new();
    for (json, path) in at.list("filters", MAX_FILTERS)? {
        filters.push(filter(&At::object(json, path)?, fields)?);
    }
    let mut sort = Vec::new();
    for (json, path) in at.list("sort", MAX_SORTS)? {
        let at = At::object(json, path)?;
        let key = at.text("key")?;
        target(fields, key, at.to("key"))?;
        sort.push(Sort {
            key: key.to_owned(),
            dir: at.word("dir")?,
        });
    }
    Ok(View {
        id,
        name,
        r#type,
        columns,
        group_by,
        filters,
        sort,
    })
}

fn filter(at: &At, fields: &HashMap<&str, &Field>) -> Result<Filter, Bad> {
    use FieldType as T;
    let key = at.text("key")?;
    let field = target(fields, key, at.to("key"))?;
    let kind = field.map_or(T::Text, |field| field.r#type);
    let op: Op = at.word("op")?;
    let allowed = match op {
        Op::Empty | Op::Filled => true,
        Op::Contains => matches!(kind, T::Text | T::Url),
        Op::Is => kind != T::Multi,
        Op::Before | Op::After | Op::Between => matches!(kind, T::Number | T::Date),
        Op::Any | Op::All => kind == T::Multi,
    };
    if !allowed {
        return Err(shape(at.to("op")));
    }
    let path = at.to("value");
    let one = |json: &Json, path: String| {
        let Json::Text(text) = json else {
            return Err(shape(path));
        };
        let count = text.chars().count();
        if count > MAX_FILTER_TEXT {
            return Err(over(path, count, MAX_FILTER_TEXT, "자"));
        }
        let fits = match kind {
            T::Number => number(text),
            T::Date => date(text),
            T::Checkbox => text == "true" || text == "false",
            T::Select | T::Status | T::Multi => {
                let mut choices = field.and_then(|f| f.options.as_ref()).into_iter().flatten();
                if !choices.any(|choice| choice.value == *text) {
                    return Err(bad(ProblemKind::UnknownName, path, Some(text.clone())));
                }
                true
            }
            T::Text | T::Url => !text.is_empty(),
        };
        if fits {
            Ok(text.clone())
        } else {
            Err(shape(path))
        }
    };
    let value = match (op, at.get("value")) {
        (Op::Empty | Op::Filled, None) => None,
        (Op::Empty | Op::Filled, Some(_)) | (_, None) => return Err(shape(path)),
        (Op::Between | Op::Any | Op::All, Some(Json::List(items))) => {
            let fits = match op {
                Op::Between => items.len() == 2,
                _ => !items.is_empty(),
            };
            if !fits {
                return Err(shape(path));
            }
            if items.len() > MAX_OPTIONS {
                return Err(over(path, items.len(), MAX_OPTIONS, "개"));
            }
            let items = items
                .iter()
                .enumerate()
                .map(|(n, item)| one(item, format!("{path}[{n}]")))
                .collect::<Result<_, _>>()?;
            Some(CellValue::List(items))
        }
        (Op::Between | Op::Any | Op::All, Some(_)) => return Err(shape(path)),
        (_, Some(json)) => Some(CellValue::Text(one(json, path)?)),
    };
    Ok(Filter {
        key: key.to_owned(),
        op,
        value,
    })
}

/// `-?(0|[1-9][0-9]*)(\.[0-9]+)?` and finite: what both YAML readers read alike.
fn number(text: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(w, f)| (w, Some(f)));
    text.len() <= MAX_NUMBER
        && digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && fraction.is_none_or(digits)
        && text.parse::<f64>().is_ok_and(f64::is_finite)
}

/// A day that exists, as `YYYY-MM-DD` from the year 1.
fn date(text: &str) -> bool {
    let shaped = text.len() == 10
        && text.bytes().enumerate().all(|(n, b)| {
            if n == 4 || n == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    shaped && !text.starts_with("0000") && text.parse::<chrono::NaiveDate>().is_ok()
}
