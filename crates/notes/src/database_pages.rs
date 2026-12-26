//! The pages of a view: the order kept for the next ones, their cursors, and how many
//! rows fit into one answer.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::database_index::IndexedRow;
use crate::database_model::{DatabaseView, Row, RowGroup};
use crate::database_query::{TypedRow, arrange};
use crate::database_view::type_row;
use crate::definition::{Definition, Field, View};
use crate::service::{MAX_ROWS, NotesService};
use crate::tree::{PAGE_BYTES, TTL_MS};
use crate::{NotesError, R};
use devbox_protocol::Internal;

/// Orders kept for the pages of views.
const KEEP: usize = 8;

/// What an order was made of.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    rev: u64,
    path: String,
    definition: String,
    view: String,
}

/// The paths of each group of one view, in order.
type Groups = Arc<Vec<(Option<String>, Vec<String>)>>;

struct Order {
    key: Key,
    made_ms: u64,
    groups: Groups,
}

#[derive(Default)]
pub(crate) struct Orders(VecDeque<Order>);

impl Orders {
    fn put(&mut self, order: Order) {
        self.0.retain(|kept| kept.key != order.key);
        self.0.push_back(order);
        while self.0.len() > KEEP {
            self.0.pop_front();
        }
    }
    fn get(&mut self, key: &Key, now: u64) -> Option<Groups> {
        self.0
            .retain(|order| now.saturating_sub(order.made_ms) <= TTL_MS);
        let found = self.0.iter().find(|order| order.key == *key);
        found.map(|order| order.groups.clone())
    }
}

/// Where the next page of a group starts. The app does not read it.
pub(crate) struct Cursor {
    pub rev: u64,
    definition: String,
    view: String,
    group: usize,
    offset: usize,
}

impl Cursor {
    fn text(rev: u64, definition: &str, view: &str, group: usize, offset: usize) -> String {
        format!("{rev}:{definition}:{view}:{group}:{offset}")
    }
    /// No ID has a colon.
    pub(crate) fn read(cursor: &str) -> Option<Self> {
        let mut parts = cursor.split(':');
        let read = Cursor {
            rev: parts.next()?.parse().ok()?,
            definition: parts.next()?.to_owned(),
            view: parts.next()?.to_owned(),
            group: parts.next()?.parse().ok()?,
            offset: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(read)
    }
}

/// The row as it is sent, with the cells of `shown` only.
pub(crate) fn wire(row: TypedRow, shown: Option<&BTreeSet<&str>>) -> Row {
    let cells = row.cells.into_iter();
    let cells = cells
        .filter(|(key, _)| shown.is_none_or(|shown| shown.contains(key.as_str())))
        .map(|(key, (cell, _))| (key, cell))
        .collect();
    Row {
        rev: row.rev,
        path: row.path,
        id: row.id,
        title: row.title,
        cells,
        problem: row.problem,
    }
}

fn size<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_string(value).map_or(0, |json| json.len())
}

/// Takes up to `limit` rows while they fit into `left` bytes. `must` takes the first
/// one anyway, so that a page always goes on. The second value is the row that was
/// taken from `rows` and did not fit.
fn page(
    rows: &mut dyn Iterator<Item = TypedRow>,
    shown: &BTreeSet<&str>,
    limit: usize,
    left: &mut usize,
    must: bool,
) -> (Vec<Row>, Option<Row>) {
    let mut page = Vec::new();
    for row in rows.take(limit) {
        let row = wire(row, Some(shown));
        let bytes = size(&row) + 1;
        if bytes > *left && !(must && page.is_empty()) {
            return (page, Some(row));
        }
        *left = left.saturating_sub(bytes);
        page.push(row);
    }
    (page, None)
}

/// The properties a view reads: those it shows, and those of its filters and sorts.
fn used<'a>(definition: &'a Definition, view: &'a View) -> (Vec<&'a Field>, BTreeSet<&'a str>) {
    let shown: BTreeSet<&str> = view
        .columns
        .iter()
        .chain(&view.group_by)
        .map(String::as_str)
        .collect();
    let others = view.filters.iter().map(|f| f.key.as_str());
    let others: BTreeSet<&str> = others
        .chain(view.sort.iter().map(|s| s.key.as_str()))
        .collect();
    let fields = definition.fields.iter();
    let fields = fields.filter(|f| shown.contains(f.key.as_str()) || others.contains(&*f.key));
    (fields.collect(), shown)
}

impl NotesService {
    async fn page_rows(
        &self,
        answer: &mut DatabaseView,
        definition: &Definition,
        fields: &[&Field],
        paths: Option<Vec<String>>,
    ) -> R<Vec<IndexedRow>> {
        let keys = fields.iter().map(|f| f.key.clone()).collect();
        let templates = &self.s.settings.templates_folder;
        let (total, rows) = self
            .s
            .index
            .view_rows(templates, definition.id.clone(), keys, paths)
            .await
            .internal("read note index")?;
        answer.total = total;
        Ok(rows)
    }
    pub(crate) async fn first_page(
        &self,
        answer: &mut DatabaseView,
        rev: u64,
        definition: &Definition,
        view: &View,
    ) -> R<()> {
        let (fields, shown) = used(definition, view);
        let rows = self.page_rows(answer, definition, &fields, None).await?;
        let rows = rows.into_iter().map(|row| type_row(&fields, row)).collect();
        let groups = arrange(definition, view, rows);
        answer.count = groups.iter().map(|(_, rows)| rows.len() as u32).sum();
        let cursor = |group, offset| Cursor::text(rev, &definition.rev, &view.id, group, offset);
        answer.groups = groups
            .iter()
            .enumerate()
            .map(|(n, (option, rows))| RowGroup {
                option: option.clone(),
                count: rows.len() as u32,
                rows: Vec::new(),
                next_cursor: (!rows.is_empty()).then(|| cursor(n, rows.len())),
            })
            .collect();
        // What the definition and the groups take is not there for rows.
        let Some(mut left) = PAGE_BYTES.checked_sub(size(answer)) else {
            too_large(answer);
            return Ok(());
        };
        let limit = (MAX_ROWS / groups.len().max(1)).max(1);
        let (mut full, mut any, mut more) = (false, false, false);
        // What a group did not send, for the order.
        let mut after = Vec::new();
        for ((n, (option, rows)), group) in groups.into_iter().enumerate().zip(&mut answer.groups) {
            let all = rows.len();
            let mut rows = rows.into_iter();
            let mut unfit = None;
            if !full {
                (group.rows, unfit) = page(&mut rows, &shown, limit, &mut left, !any);
                full = unfit.is_some();
                any |= !group.rows.is_empty();
            }
            let taken = group.rows.len();
            group.next_cursor = (taken < all).then(|| cursor(n, taken));
            more |= taken < all;
            after.push((option, unfit, rows));
        }
        finish(answer);
        if answer.problem.is_some() {
            return Ok(());
        }
        if more {
            let key = Key {
                rev,
                path: answer.path.clone(),
                definition: definition.rev.clone(),
                view: view.id.clone(),
            };
            let made_ms = (self.s.clock)();
            let order = after.into_iter().zip(&answer.groups);
            let groups = order.map(|((option, unfit, rows), group)| {
                let sent = group.rows.iter().map(|row| row.path.clone());
                let unfit = unfit.map(|row| row.path);
                let paths = sent.chain(unfit).chain(rows.map(|row| row.path));
                (option, paths.collect())
            });
            let groups = Arc::new(groups.collect());
            self.s.pages.lock().expect("pages").put(Order {
                key,
                made_ms,
                groups,
            });
        }
        Ok(())
    }

    pub(crate) async fn next_page(
        &self,
        answer: &mut DatabaseView,
        cursor: Cursor,
        definition: &Definition,
        view: &View,
    ) -> R<()> {
        if cursor.definition != definition.rev || cursor.view != view.id {
            return Err(NotesError::StaleCursor.into());
        }
        let key = Key {
            rev: cursor.rev,
            path: answer.path.clone(),
            definition: cursor.definition,
            view: cursor.view,
        };
        let now = (self.s.clock)();
        let order = self.s.pages.lock().expect("pages").get(&key, now);
        let order = order.ok_or(NotesError::StaleCursor)?;
        let (option, paths) = order.get(cursor.group).ok_or(NotesError::InvalidInput)?;
        let rest = paths.get(cursor.offset..).ok_or(NotesError::InvalidInput)?;
        answer.count = order.iter().map(|(_, paths)| paths.len() as u32).sum();

        let (fields, shown) = used(definition, view);
        let wanted = rest.iter().take(MAX_ROWS).cloned().collect();
        let rows = self
            .page_rows(answer, definition, &fields, Some(wanted))
            .await?;
        let mut by_path: BTreeMap<String, IndexedRow> = rows
            .into_iter()
            .map(|row| (row.path.clone(), row))
            .collect();
        let found: Option<Vec<IndexedRow>> = rest
            .iter()
            .take(MAX_ROWS)
            .map(|path| by_path.remove(path))
            .collect();
        // A row left the index, or changed in it, before the notice about it: the page
        // must still be what the order was made of.
        let found = found.ok_or(NotesError::StaleCursor)?;
        let found = found
            .into_iter()
            .map(|row| type_row(&fields, row))
            .collect();
        let mut again = arrange(definition, view, found);
        let found = match cursor.group < again.len() {
            true => again.swap_remove(cursor.group).1,
            false => Vec::new(),
        };
        let kept = found.iter().map(|row| &row.path);
        if !kept.eq(rest.iter().take(MAX_ROWS)) {
            return Err(NotesError::StaleCursor.into());
        }
        let text = |offset| Cursor::text(key.rev, &key.definition, &key.view, cursor.group, offset);
        answer.groups = vec![RowGroup {
            option: option.clone(),
            count: paths.len() as u32,
            rows: Vec::new(),
            next_cursor: Some(text(paths.len())),
        }];
        let Some(mut left) = PAGE_BYTES.checked_sub(size(answer)) else {
            too_large(answer);
            return Ok(());
        };
        let mut found = found.into_iter();
        let (rows, _) = page(&mut found, &shown, MAX_ROWS, &mut left, true);
        let taken = cursor.offset + rows.len();
        let group = &mut answer.groups[0];
        group.rows = rows;
        group.next_cursor = (taken < paths.len()).then(|| text(taken));
        finish(answer);
        Ok(())
    }
}

/// A header with its groups and even one row must fit in the response.
pub(crate) fn finish(answer: &mut DatabaseView) {
    if size(answer) > PAGE_BYTES {
        too_large(answer);
    }
}

fn too_large(answer: &mut DatabaseView) {
    answer.definition = None;
    answer.view = None;
    answer.groups.clear();
    answer.count = 0;
    answer.problem = Some(crate::definition::page_limit(None));
    // Titles come from handwritten front matter, not the bounded file name.
    if answer.title.len() > crate::vault::MAX_TITLE_BYTES {
        answer.title.truncate(
            answer
                .title
                .floor_char_boundary(crate::vault::MAX_TITLE_BYTES),
        );
        answer.title.push('…');
    }
}
