//! `runtime.overview`: the runs of every project, in pages of one snapshot.
use crate::{
    overview_read::{Call, Listing},
    service::{PAGE_BYTES, PAGE_ROWS, json_bytes, project_error},
    *,
};
use devbox_projects::{ListProjects, Project};
use devbox_protocol::Internal;
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

const SNAPSHOTS: usize = 4;
const SNAPSHOT_IDLE: Duration = Duration::from_secs(30);

/// One sorted result that did not fit on one page.
struct Snapshot {
    id: String,
    /// The conditions it was made with, without a cursor.
    query: OverviewQuery,
    area: u64,
    projects: Vec<Project>,
    rev: String,
    read_ms: i64,
    listing: Arc<Listing>,
    used: Instant,
}

/// The snapshots that open cursors point into.
#[derive(Default)]
pub(crate) struct Pages(Mutex<Vec<Snapshot>>);

impl Pages {
    /// Lets a test reach the idle limit without waiting for it.
    #[cfg(test)]
    pub(crate) fn age(&self, by: Duration) {
        for snapshot in self.0.lock().expect("overview snapshots").iter_mut() {
            snapshot.used = snapshot.used.checked_sub(by).expect("an older mark");
        }
    }

    fn keep(&self, snapshot: Snapshot) {
        let mut kept = self.0.lock().expect("overview snapshots");
        kept.retain(|s| s.used.elapsed() < SNAPSHOT_IDLE);
        while kept.len() >= SNAPSHOTS {
            let oldest = kept
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.used)
                .map_or(0, |(index, _)| index);
            kept.remove(oldest);
        }
        kept.push(snapshot);
    }

    /// The page a cursor names, while nothing it was made from has changed.
    fn next(
        &self,
        cursor: &OverviewCursor,
        query: &OverviewQuery,
        area: u64,
        projects: &[Project],
    ) -> R<Overview> {
        let mut kept = self.0.lock().expect("overview snapshots");
        kept.retain(|s| s.used.elapsed() < SNAPSHOT_IDLE);
        let offset = cursor.offset as usize;
        let snapshot = kept
            .iter_mut()
            .find(|s| s.id == cursor.snapshot)
            .filter(|s| {
                s.query == *query
                    && s.area == area
                    && same_projects(&s.projects, projects)
                    && offset < s.listing.rows.len()
            })
            .ok_or(RuntimeError::InvalidCursor)?;
        snapshot.used = Instant::now();
        page(
            &snapshot.id,
            snapshot.rev.clone(),
            snapshot.read_ms,
            &snapshot.listing,
            offset,
        )
    }
}

/// The ID, name and folder of each: a new favourite changes no row.
fn same_projects(a: &[Project], b: &[Project]) -> bool {
    let key = |p: &Project| (p.id.clone(), p.name.clone(), p.path.clone());
    a.iter().map(key).eq(b.iter().map(key))
}

/// At most 256 rows and 768 KiB from `offset`; always at least one row.
fn page(
    snapshot: &str,
    rev: String,
    read_ms: i64,
    listing: &Listing,
    offset: usize,
) -> R<Overview> {
    let cursor = |offset| OverviewCursor {
        snapshot: snapshot.into(),
        offset,
    };
    let mut page = Overview {
        rev,
        read_ms,
        rows: Vec::new(),
        unavailable: listing.unavailable.clone(),
        next_cursor: Some(cursor(u32::MAX)),
    };
    let mut bytes = json_bytes(&page)?;
    for row in listing.rows.iter().skip(offset).take(PAGE_ROWS) {
        bytes += json_bytes(row)? + usize::from(!page.rows.is_empty());
        if bytes > PAGE_BYTES && !page.rows.is_empty() {
            break;
        }
        page.rows.push(row.clone());
    }
    let end = offset + page.rows.len();
    page.next_cursor = (end < listing.rows.len())
        .then(|| u32::try_from(end).internal("page the overview"))
        .transpose()?
        .map(cursor);
    Ok(page)
}

impl RuntimeService {
    pub async fn overview(self: &Arc<Self>, mut query: OverviewQuery) -> R<Overview> {
        // The area mark precedes every read, so a change during one is never missed.
        let started = tokio::time::Instant::now();
        let area = self.area_rev.load(Ordering::SeqCst);
        let read_ms = chrono::Utc::now().timestamp_millis();
        let list = self
            .projects
            .list(ListProjects {})
            .await
            .map_err(project_error)?;
        // Only a read that begins from here on is sure to see what `rev` covers.
        let listed = tokio::time::Instant::now();
        let rev: u64 = list.rev.parse().internal("read the revision")?;
        let mut projects = list.items;
        projects.sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
        self.reads.keep(&projects);
        let scoped: Vec<Project> = match &query.scope {
            OverviewScope::All => projects.clone(),
            OverviewScope::Unlinked => Vec::new(),
            OverviewScope::Project { id } => {
                let project = projects.iter().find(|p| p.id == *id).cloned();
                match project {
                    Some(project) => vec![project],
                    None => return Err(RuntimeError::ProjectNotFound { id: id.clone() }.into()),
                }
            }
        };
        if let Some(cursor) = query.cursor.take() {
            return self.pages.next(&cursor, &query, area, &projects);
        }
        let call = Call {
            rev,
            read_ms,
            started,
            listed,
        };
        let listing = self
            .overview_listing(&query, &scoped, &projects, call)
            .await?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let first = page(&id, list.rev.clone(), read_ms, &listing, 0)?;
        if first.next_cursor.is_some() {
            self.pages.keep(Snapshot {
                id,
                query,
                area,
                projects,
                rev: list.rev,
                read_ms,
                listing: Arc::new(listing),
                used: Instant::now(),
            });
        }
        Ok(first)
    }
}
