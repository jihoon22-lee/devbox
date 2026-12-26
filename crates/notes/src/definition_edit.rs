//! `notes.database_update`: changes the fields, choices or views of a definition. The page
//! is read, compared and changed inside `edit_note`, on its newest text. Only what is
//! between the two fences changes, and what this app does not know there stays.

use devbox_protocol::Fail;
use serde::Serialize;

use crate::database_model::*;
use crate::definition::{Field, Page, View, ViewType, parts, read_page, rev};
use crate::definition_json::{Json, read_json, write_definition};
use crate::row_ops::changed;
use crate::service::NotesService;
use crate::{NotesError, R, vault};

/// The lists of an object whose items may have more than this app knows, and by which
/// members an item is the same one.
type Lists<'a> = &'a [(&'a str, &'a [&'a str])];

const IN_FIELD: Lists = &[("options", &["value"])];

impl NotesService {
    pub async fn database_update(&self, p: UpdateDatabase) -> R<DatabaseUpdated> {
        self.ensure_vault().await?;
        if !vault::valid_note_path(&p.path) {
            return Err(NotesError::OutOfVault.into());
        }
        if self.template(&p.path)
            || self
                .indexed_pages(&p.id)
                .await?
                .iter()
                .any(|other| *other != p.path)
        {
            return Err(changed(ChangedPart::Definition));
        }
        let done = |saved: &str| edit(&p, Some(saved)).is_ok_and(|text| text == saved);
        let text = self
            .edit_shown(
                &p.path,
                crate::daily_ops::DatabaseEdit::Definition,
                |text| edit(&p, text),
                done,
            )
            .await;
        let text = match text {
            // The page is as it was shown, so only a window's unsaved text is not. Reading
            // the page again would show nothing new.
            Err(Fail::Domain(NotesError::StateChanged { .. })) if self.is_shown(&p).await => {
                return Err(NotesError::OpenUnsaved.into());
            }
            text => text?,
        };
        match read_page(&text) {
            Page::Ready { definition, .. } => Ok(DatabaseUpdated { definition }),
            _ => Err(Fail::Internal("read changed definition".into())),
        }
    }

    /// Whether the file has the definition that was shown.
    async fn is_shown(&self, p: &UpdateDatabase) -> bool {
        let key = self.key(&p.path);
        let disk = self.s.docs.read_exact_note(&key).await;
        let text = disk.ok().and_then(|(disk, _)| disk.text);
        text.is_some_and(|text| match read_page(&text) {
            Page::Ready { definition, .. } => definition.id == p.id && definition.rev == p.rev,
            _ => false,
        })
    }
}

/// `text` with the change, or as it is when its definition already is the wanted one.
/// It is what `edit_note` gives (LF, no BOM), which writes the file's own line ends.
fn edit(p: &UpdateDatabase, text: Option<&str>) -> R<String> {
    let stale = || changed(ChangedPart::Definition);
    let text = text.ok_or_else(stale)?;
    let (json, definition, inside) = match read_page(text) {
        Page::Ready {
            json,
            definition,
            inside,
        } if definition.id == p.id => (json, definition, inside),
        Page::Ready { .. } | Page::None => return Err(stale()),
        Page::Problem { problem, .. } => {
            return Err(NotesError::DefinitionProblem { problem }.into());
        }
    };
    let new = match change(&json, &p.change) {
        Ok(None) => return Ok(text.to_owned()),
        // Before a refusal: what is refused may be right for the one that was shown.
        _ if definition.rev != p.rev => return Err(stale()),
        Ok(Some(new)) => write_definition(&new),
        Err(error) => return Err(error),
    };
    let new = [&text[..inside.start], &new, &text[inside.end..]].concat();
    match read_page(&new) {
        Page::Ready { .. } => Ok(new),
        Page::Problem { mut problem, .. } => {
            // A line of a text that is not written.
            problem.line = None;
            Err(NotesError::DefinitionProblem { problem }.into())
        }
        Page::None => Err(Fail::Internal("find changed definition".into())),
    }
}

/// `json` with the change, `None` when it already is what is wanted. It is one of a
/// [`Page::Ready`]; whether the new one is a definition is for the caller to check.
pub(crate) fn change(json: &Json, change: &DatabaseChange) -> R<Option<Json>> {
    let Some((fields, views)) = parts(json) else {
        return Err(Fail::Internal("read definition to change".into()));
    };
    let mut new = json.clone();
    match change {
        DatabaseChange::AddView { view } => {
            let wanted = written_view(view)?;
            // Another one with its ID stays: the check finds the ID twice.
            if !views.contains(view) {
                items(&mut new, "views", |views| views.push(wanted));
            }
        }
        DatabaseChange::SetView { view, origins } => {
            let mut old = views.iter();
            let at = old.position(|old| old.id == view.id && old.r#type == view.r#type);
            let at = at.ok_or(NotesError::InvalidInput)?;
            // A repeated request refers to the indices before the first edit.
            if views[at] == *view {
                return Ok(None);
            }
            let Some(Json::List(previous)) = json.member("views") else {
                return Err(NotesError::InvalidInput.into());
            };
            let mut wanted = written_view(view)?;
            for name in ["filters", "sort"] {
                let positions = origins.as_ref().map(|o| {
                    if name == "filters" {
                        o.filters.as_slice()
                    } else {
                        o.sort.as_slice()
                    }
                });
                preserve_lines(&previous[at], &mut wanted, name, positions)?;
            }
            items(&mut new, "views", |views| {
                lay(&mut views[at], wanted, &[]);
            });
        }
        DatabaseChange::RemoveView { id } => {
            items(&mut new, "views", |views| {
                views.retain(|view| !has(view, "id", id));
            });
        }
        DatabaseChange::AddField { field, view } => {
            let shown = view.as_ref().map(|id| {
                let at = views.iter().position(|view| view.id == *id);
                at.ok_or(NotesError::InvalidInput)
            });
            let shown = shown.transpose()?;
            let in_view = shown.is_none_or(|at| views[at].columns.contains(&field.key));
            if !(fields.contains(field) && in_view) {
                let wanted = written(field)?;
                items(&mut new, "fields", |fields| fields.push(wanted));
                items(&mut new, "views", |views| {
                    if let Some(at) = shown {
                        let key = Json::Text(field.key.clone());
                        items(&mut views[at], "columns", |columns| columns.push(key));
                    }
                });
            }
        }
        DatabaseChange::RenameField { key, name } => {
            let at = fields.iter().position(|field| field.key == *key);
            let at = at.ok_or(NotesError::InvalidInput)?;
            let wanted = vec![("name".to_owned(), written(name)?)];
            items(&mut new, "fields", |fields| {
                lay(&mut fields[at], Json::Object(wanted), &[]);
            });
        }
        DatabaseChange::SetOptions { key, options } => {
            let chooses = |field: &Field| field.key == *key && field.options.is_some();
            let at = fields.iter().position(chooses);
            let at = at.ok_or(NotesError::InvalidInput)?;
            let wanted = vec![("options".to_owned(), written(options)?)];
            items(&mut new, "fields", |fields| {
                lay(&mut fields[at], Json::Object(wanted), IN_FIELD);
            });
            let kept = |value: &Json| options.iter().any(|o| is(value, &o.value));
            each_view(&mut new, |view| {
                items(view, "filters", |filters| {
                    filters.retain_mut(|filter| !has(filter, "key", key) || narrow(filter, kept));
                });
            });
        }
        DatabaseChange::RemoveField { key } => {
            // Views also name the title, which is no field.
            if !fields.iter().any(|field| field.key == *key) {
                return Ok(None);
            }
            let groups = |view: &&View| view.group_by.as_deref() == Some(key);
            let boards: Vec<_> = views.iter().filter(groups).collect();
            if !boards.is_empty() {
                let views = boards.iter().map(|view| view.name.clone()).collect();
                return Err(NotesError::FieldInUse { views }.into());
            }
            items(&mut new, "fields", |fields| {
                fields.retain(|field| !has(field, "key", key));
            });
            each_view(&mut new, |view| {
                items(view, "columns", |columns| {
                    columns.retain(|column| !is(column, key));
                });
                for list in ["filters", "sort"] {
                    items(view, list, |items| {
                        items.retain(|item| !has(item, "key", key));
                    });
                }
            });
        }
    }
    Ok((rev(&new) != rev(json)).then_some(new))
}

/// A type of the definition as its file has it: the wire uses the same names.
fn written(value: &impl Serialize) -> R<Json> {
    let text = serde_json::to_string(value).map_err(|_| NotesError::InvalidInput)?;
    Ok(read_json(&text).map_err(|_| NotesError::InvalidInput)?)
}

/// Only a board groups. A table with `groupBy` would be answered as done while its file
/// keeps what it has there.
fn written_view(view: &View) -> R<Json> {
    if (view.r#type == ViewType::Board) != view.group_by.is_some() {
        return Err(NotesError::InvalidInput.into());
    }
    written(view)
}

fn is(json: &Json, text: &str) -> bool {
    matches!(json, Json::Text(found) if found == text)
}

fn has(object: &Json, name: &str, text: &str) -> bool {
    object.member(name).is_some_and(|value| is(value, text))
}

/// Changes the items of a list. One that is not written is an empty one.
fn items(object: &mut Json, name: &str, edit: impl FnOnce(&mut Vec<Json>)) {
    let Json::Object(members) = object else {
        return;
    };
    let at = members.iter().position(|(member, _)| member == name);
    let at = at.unwrap_or_else(|| {
        members.push((name.to_owned(), Json::List(Vec::new())));
        members.len() - 1
    });
    if let Json::List(items) = &mut members[at].1 {
        edit(items);
    }
}

fn each_view(definition: &mut Json, edit: impl FnMut(&mut Json)) {
    items(definition, "views", |views| views.iter_mut().for_each(edit));
}

/// Leaves only the `kept` choices in the value of a filter. `false` when it had some and
/// has none now.
fn narrow(filter: &mut Json, kept: impl Fn(&Json) -> bool) -> bool {
    let mut left = true;
    match filter.member("value") {
        Some(Json::List(_)) => items(filter, "value", |values| {
            values.retain(kept);
            left = !values.is_empty();
        }),
        Some(value) => left = kept(value),
        None => {}
    }
    left
}

/// A view has no persistent IDs for individual filters or sorts. Compare indices only
/// within the revision checked by edit(). Never transfer a handwritten member twice.
fn preserve_lines(
    old: &Json,
    wanted: &mut Json,
    name: &str,
    positions: Option<&[Option<u32>]>,
) -> R<()> {
    let before = match old.member(name) {
        Some(Json::List(rows)) => rows.as_slice(),
        _ => &[],
    };
    let Some(Json::List(rows)) = wanted.member(name) else {
        return Err(NotesError::InvalidInput.into());
    };
    let legacy;
    let indices = if let Some(positions) = positions {
        if positions.len() != rows.len() {
            return Err(NotesError::InvalidInput.into());
        }
        positions
    } else {
        // Older clients did not name the lines. With handwritten members, only
        // accept unchanged lines or a single same-key edit in place.
        let known: &[&str] = if name == "filters" {
            &["key", "op", "value"]
        } else {
            &["key", "dir"]
        };
        let annotated = before.iter().any(|line| {
            let Json::Object(members) = line else {
                return false;
            };
            members.iter().any(|(k, _)| !known.contains(&k.as_str()))
        });
        if !annotated {
            return Ok(());
        }
        let changed = before
            .iter()
            .zip(rows)
            .filter(|(a, b)| known.iter().any(|k| a.member(k) != b.member(k)))
            .count();
        if before.len() != rows.len()
            || changed > 1
            || before
                .iter()
                .zip(rows)
                .any(|(a, b)| a.member("key") != b.member("key"))
        {
            return Err(NotesError::InvalidInput.into());
        }
        legacy = (0..rows.len())
            .map(|i| u32::try_from(i).ok())
            .collect::<Vec<_>>();
        &legacy
    };
    let mut used = std::collections::HashSet::new();
    let mut result = Vec::with_capacity(rows.len());
    for (row, origin) in rows.iter().zip(indices) {
        let Some(index) = origin else {
            result.push(row.clone());
            continue;
        };
        if !used.insert(*index) {
            return Err(NotesError::InvalidInput.into());
        }
        let mut source = before
            .get(*index as usize)
            .ok_or(NotesError::InvalidInput)?
            .clone();
        if name == "filters"
            && row.member("value").is_none()
            && let Json::Object(members) = &mut source
        {
            members.retain(|(key, _)| key != "value");
        }
        lay(&mut source, row.clone(), &[]);
        result.push(source);
    }
    items(wanted, name, |rows| *rows = result);
    Ok(())
}

/// Writes the members of `wanted` over those of `old`, whose other members stay. So do
/// those of an item of `lists` that is there before and after.
fn lay(old: &mut Json, mut wanted: Json, lists: Lists) {
    for (name, by) in lists {
        let mut before = match old.member(name) {
            Some(Json::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        items(&mut wanted, name, |items| {
            for item in items {
                let same = |old: &Json| by.iter().all(|name| old.member(name) == item.member(name));
                if let Some(at) = before.iter().position(same) {
                    let new = std::mem::replace(item, before.remove(at));
                    lay(item, new, &[]);
                }
            }
        });
    }
    let (Json::Object(old), Json::Object(wanted)) = (old, wanted) else {
        return;
    };
    for (name, value) in wanted {
        match old.iter_mut().find(|(member, _)| *member == name) {
            Some((_, old)) => *old = value,
            None => old.push((name, value)),
        }
    }
}
