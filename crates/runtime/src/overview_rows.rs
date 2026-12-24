//! The rows of an overview, built from what was read.
use crate::{
    overview_read::{Known, Stored},
    run_store::StoredRun,
    schedule_service::upcoming,
    *,
};
use devbox_protocol::Internal;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const OTHERS: usize = 20;

/// Rows with the position of their owner.
pub(crate) fn rows(
    known: Vec<Known>,
    mut stored: Stored,
    roots: &[PathBuf],
    now: i64,
) -> R<Vec<(usize, OverviewRow)>> {
    let mut live: HashMap<RunOwner, Vec<StoredRun>> = HashMap::new();
    for run in std::mem::take(&mut stored.live) {
        let owner = RunOwner::of(run.run.project_id.as_deref());
        live.entry(owner).or_default().push(run);
    }
    let mut rows = Vec::new();
    for (index, known) in known.into_iter().enumerate() {
        let row = |group, id: String, definition| OverviewRow {
            owner: known.owner.clone(),
            group,
            id,
            definition,
            run: None,
            others: Vec::new(),
            other_count: 0,
            schedule: None,
        };
        // Agent tests never belong to a definition; the others do by its ID.
        let (tests, runs): (Vec<_>, Vec<_>) = live
            .remove(&known.owner)
            .unwrap_or_default()
            .into_iter()
            .partition(|s| s.run.kind == RunKind::AgentTest);
        let mut by_definition: HashMap<String, Vec<StoredRun>> = HashMap::new();
        for run in runs {
            by_definition
                .entry(run.run.def_id.clone())
                .or_default()
                .push(run);
        }
        for def in known.defs.iter().flat_map(|defs| defs.iter()) {
            let key = (known.owner.clone(), def.id.clone());
            let definition = DefinitionState::Known {
                source: def.source,
                needs_approval: def.needs_approval,
            };
            let mut found = row(def.group, def.id.clone(), definition);
            if let Some((schedule, encoded)) = &def.schedule {
                let (state, last) = stored.schedules.remove(&key).unwrap_or_default();
                let consent = def
                    .digest
                    .as_ref()
                    .map(|digest| ScheduleUse::of(state.as_ref(), digest));
                // An expression without a next time shows none.
                let next_ms = known
                    .current
                    .then(|| {
                        upcoming(schedule, encoded, state, consent, now)
                            .ok()
                            .flatten()
                    })
                    .flatten();
                found.schedule = Some(OverviewSchedule {
                    task: schedule.task.clone(),
                    cron: schedule.cron.clone(),
                    next_ms,
                    last: last.map(|(at_ms, result, run_id)| OverviewScheduleLast {
                        at_ms,
                        result,
                        run_id,
                    }),
                    consent,
                });
            } else {
                let mut mine = by_definition
                    .remove(&def.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| view(s, roots));
                found.run = mine
                    .next()
                    .or_else(|| stored.newest.remove(&key).map(|s| view(s, roots)));
                let rest: Vec<_> = mine.collect();
                found.other_count = u32::try_from(rest.len()).internal("count live runs")?;
                found.others = rest.into_iter().take(OTHERS).collect();
            }
            rows.push((index, found));
        }
        // What is left: one row per run.
        let read = known.defs.is_some();
        for run in by_definition.into_values().flatten().chain(tests) {
            // Without definitions nothing says whether this run's one is gone.
            let (group, definition) = match run.run.kind {
                RunKind::Service if !read => (OverviewGroup::Service, DefinitionState::Unknown),
                RunKind::Task | RunKind::Scheduled if !read => {
                    (OverviewGroup::Task, DefinitionState::Unknown)
                }
                _ => (OverviewGroup::NoDefinition, DefinitionState::Gone),
            };
            let mut found = row(group, run.run.def_id.clone(), definition);
            found.run = Some(view(run, roots));
            rows.push((index, found));
        }
    }
    Ok(rows)
}

fn view(stored: StoredRun, roots: &[PathBuf]) -> OverviewRun {
    let folder = folder(&stored, roots);
    let mut run = stored.run;
    // The Windows copy is outside every registered folder.
    if let Some(windows) = &mut run.windows {
        windows.directory.clear();
    }
    OverviewRun { run, folder }
}

fn folder(stored: &StoredRun, roots: &[PathBuf]) -> Option<RunFolder> {
    if stored.windows.is_some() || stored.run.windows.is_some() {
        return None;
    }
    let cwd = stored.source_cwd.as_ref()?;
    Some(
        if roots.iter().any(|root| Path::new(cwd).starts_with(root)) {
            RunFolder::Project { path: cwd.clone() }
        } else {
            match stored.worktree.as_deref() {
                Some(id) if id != "main" => RunFolder::Agent { id: id.into() },
                _ => RunFolder::Outside,
            }
        },
    )
}

/// The same rule as the app's `failedRun`.
pub(crate) fn state(row: &OverviewRow) -> OverviewState {
    if let Some(schedule) = &row.schedule {
        return match schedule.last.as_ref().map(|last| last.result) {
            Some(ScheduleOutcome::Claimed | ScheduleOutcome::Running) => OverviewState::Live,
            Some(ScheduleOutcome::Failed) => OverviewState::Failed,
            _ => OverviewState::Other,
        };
    }
    match row.run.as_ref().map(|r| &r.run) {
        Some(run) if run.state.is_live() => OverviewState::Live,
        Some(run)
            if run.state == RunState::Failed
                || run
                    .exit
                    .as_ref()
                    .and_then(|e| e.code)
                    .is_some_and(|c| c != 0) =>
        {
            OverviewState::Failed
        }
        _ => OverviewState::Other,
    }
}
