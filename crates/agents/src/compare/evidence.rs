//! Successful reported edits are candidates only. Neither touching a path nor running a
//! command is evidence of an individual hunk's authorship.
use super::{ChangeRange, Contribution, identifier};
use crate::{AgentsService, StoredItem, limits::PAGE_BYTES};
use devbox_git::{
    ChangeStatus,
    compare::{Edit, hunks, plain},
};
use devbox_harness::model::{ChatFile, ChatFileChange, ChatItemBody, ItemStatus};
use rusqlite::{Transaction, params};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Reports {
    files: HashMap<String, Vec<Report>>,
}
struct Report {
    generation: u32,
    turn: String,
    status: ChangeStatus,
    old_path: Option<String>,
    edits: Vec<Edit>,
}

/// ACP and Claude often report absolute names. Match only the saved task folder and
/// never resolve the report on disk (the original worktree can already be gone).
fn relative(raw: &str, workdir: &str) -> Option<String> {
    let name = if raw.starts_with('/') {
        if !workdir.starts_with('/') {
            return None;
        }
        raw.strip_prefix(workdir.trim_end_matches('/'))?
            .strip_prefix('/')?
    } else {
        raw
    };
    (plain(name) && !name.starts_with('~')).then(|| name.to_owned())
}

impl Reports {
    fn append(&mut self, row: StoredItem, workdir: &str) {
        let StoredItem {
            generation,
            turn: Some(turn),
            item:
                ChatItemBody::Files {
                    status: ItemStatus::Done,
                    more: 0,
                    files,
                },
            ..
        } = row
        else {
            return;
        };
        if generation == 0 || !identifier(&turn) {
            return;
        }
        for ChatFile {
            path,
            change,
            diff,
            left_out,
        } in files
        {
            if left_out != 0 {
                continue;
            }
            let Some(path) = relative(&path, workdir) else {
                continue;
            };
            let Some(edits) = hunks(&diff) else { continue };
            let (path, old_path, status) = match change {
                ChatFileChange::Edit => (path, None, ChangeStatus::Modified),
                ChatFileChange::Add | ChatFileChange::Write => (path, None, ChangeStatus::Added),
                ChatFileChange::Delete => (path, None, ChangeStatus::Deleted),
                ChatFileChange::Move { to } => {
                    let Some(to) = relative(&to, workdir) else {
                        continue;
                    };
                    (to, Some(path), ChangeStatus::Renamed)
                }
            };
            self.files.entry(path).or_default().push(Report {
                generation,
                turn: turn.clone(),
                status,
                old_path,
                edits,
            });
        }
    }

    pub(super) fn range(
        &self,
        path: &str,
        old_path: Option<&str>,
        status: ChangeStatus,
        edit: &Edit,
    ) -> ChangeRange {
        let mut matches = self.files.get(path).into_iter().flatten().filter(|report| {
            report.status == status
                && report.old_path.as_deref() == old_path
                && report.edits.contains(edit)
        });
        let only = matches.next().filter(|_| matches.next().is_none());
        ChangeRange {
            old_start: edit.old_start,
            old_count: edit.old_count,
            new_start: edit.new_start,
            new_count: edit.new_count,
            contribution: if only.is_some() {
                Contribution::Ai
            } else {
                Contribution::Unknown
            },
            turn: only.map(|r| r.turn.clone()),
            generation: only.map(|r| r.generation),
        }
    }
}

const MAX_REPORTS: usize = 256;
// Read the bounded partial index in reverse position order. Never select command output.
const SQL: &str =
    "SELECT kind,CASE WHEN kind='files' AND length(CAST(body AS BLOB))<=?2 THEN body END
 FROM agents_items INDEXED BY agents_items_report_position
 WHERE chat=?1 AND kind IN ('files','command') AND turn IS NOT NULL AND open=0
 ORDER BY position DESC LIMIT ?3";

fn read(tx: &Transaction<'_>, id: &str, workdir: &str) -> rusqlite::Result<Reports> {
    let mut statement = tx.prepare_cached(SQL)?;
    let mut rows = statement.query(params![id, PAGE_BYTES, MAX_REPORTS + 1])?;
    let mut result = Reports::default();
    let mut remaining = PAGE_BYTES;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        // A truncated search cannot establish uniqueness.
        if count > MAX_REPORTS {
            return Ok(Reports::default());
        }
        if row.get::<_, String>(0)? != "files" {
            continue;
        }
        let Some(text) = row.get::<_, Option<String>>(1)? else {
            return Ok(Reports::default());
        };
        let Some(left) = remaining.checked_sub(text.len()) else {
            return Ok(Reports::default());
        };
        remaining = left;
        let Ok(item) = serde_json::from_str(&text) else {
            return Ok(Reports::default());
        };
        result.append(item, workdir);
    }
    Ok(result)
}

pub(super) async fn reports(service: &AgentsService, id: &str, workdir: &str) -> Reports {
    let id = id.to_owned();
    let workdir = workdir.to_owned();
    service
        .db
        .read(move |tx| read(tx, &id, &workdir))
        .await
        .unwrap_or_default()
}
