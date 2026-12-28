use crate::*;
use devbox_core::Hub;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Mutex,
};

pub(crate) const MAX_PROBLEMS: usize = 2048;
const HISTORY_PER_PROJECT: usize = 128;
pub(crate) const MAX_RUNS: usize = 2048;
pub(crate) const MAX_LIVE_READERS: usize = 128;
pub(crate) const MAX_PROJECTS: usize = 8;
pub(crate) const MAX_EXPLICIT_RUNS: usize = 32;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemRun {
    pub run_id: String,
    pub project_id: String,
    pub root: PathBuf,
    pub source_cwd: Option<PathBuf>,
    pub windows_directory: Option<String>,
    pub path: PathBuf,
    pub attempt_id: Option<String>,
    pub started_ms: u64,
}
#[derive(Default)]
pub(crate) struct ProblemState {
    pub rev: u64,
    projects: Vec<String>,
    pub(crate) sources: HashMap<String, ProblemRun>,
    live: HashSet<String>,
    pub(crate) completed: HashMap<String, crate::problem_ingest::Scanned>,
    explicit: HashMap<String, String>,
    explicit_order: Vec<String>,
    pub(crate) rows: Vec<(String, Problem)>,
    pub(crate) lsp: std::collections::BTreeMap<(String, String), crate::problem_lsp::LspSource>,
    truncated: HashSet<String>,
}
#[derive(Default)]
pub(crate) struct ProblemCollection {
    pub state: Mutex<ProblemState>,
    pub gate: tokio::sync::Mutex<()>,
    pub readers: tokio::sync::Mutex<HashMap<String, crate::problem_ingest::ProblemReader>>,
    pub wake: tokio::sync::Notify,
    pub watching: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl ProblemState {
    pub(crate) fn remaining(&self, project: &str) -> usize {
        let logs = self.rows.iter().filter(|(p, _)| p == project).count();
        let diagnostics: usize = self
            .lsp
            .iter()
            .filter(|((p, _), _)| p == project)
            .map(|(_, source)| source.rows.values().map(Vec::len).sum::<usize>())
            .sum();
        MAX_PROBLEMS.saturating_sub(logs + diagnostics)
    }

    fn changed(&mut self, project: &str, hub: &Hub) {
        self.rev += 1;
        hub.publish::<ObserveProblemsChanged>(
            self.rev,
            &ProblemsChange {
                rev: self.rev.to_string(),
                project_id: project.into(),
            },
        );
    }
    /// Forget observations only. Other providers (including LSP) own their rows.
    fn forget(&mut self, ids: &HashSet<&str>) -> bool {
        if ids.is_empty() {
            return false;
        }
        for id in ids {
            self.sources.remove(*id);
            self.live.remove(*id);
            self.completed.remove(*id);
        }
        let old = self.rows.len();
        self.rows.retain(|(_, p)| {
            !p.source
                .strip_prefix("run:")
                .is_some_and(|id| ids.contains(id))
        });
        old != self.rows.len()
    }

    /// The daemon normally supplies the exact page before replaying batches.
    /// A live command can finish during that replay, and individual batches
    /// can arrive without a new page. Use the same order as runtime's SQL.
    fn overflow(&self, incoming: &ProblemRun) -> Option<String> {
        let id = &incoming.run_id;
        if self.sources.len() < HISTORY_PER_PROJECT
            || self.explicit.contains_key(id)
            || self.sources.contains_key(id) && !self.live.contains(id)
        {
            return None;
        }
        let mut count = 0;
        let mut oldest = incoming;
        for run in self.sources.values().filter(|r| {
            r.project_id == incoming.project_id
                && !self.live.contains(&r.run_id)
                && !self.explicit.contains_key(&r.run_id)
        }) {
            count += 1;
            if run.started_ms < oldest.started_ms
                || (run.started_ms == oldest.started_ms && run.run_id > oldest.run_id)
            {
                oldest = run;
            }
        }
        (count >= HISTORY_PER_PROJECT).then(|| oldest.run_id.clone())
    }
}
impl ObserveService {
    pub(crate) fn has_problem_source(&self, run_id: &str) -> bool {
        self.problems
            .state
            .lock()
            .expect("problem state")
            .sources
            .contains_key(run_id)
    }
    pub fn problem_rev(&self) -> u64 {
        self.problems.state.lock().expect("problem state").rev
    }
    pub fn problem_projects(&self) -> Vec<String> {
        self.problems
            .state
            .lock()
            .expect("problem state")
            .projects
            .clone()
    }
    pub fn register_problem_project(&self, project: &str) -> R<Option<String>> {
        let mut guard = self.problems.state.lock().expect("problem state");
        let state = &mut *guard;
        let mut evicted = None;
        if let Some(pos) = state.projects.iter().position(|p| p == project) {
            let existing = state.projects.remove(pos);
            state.projects.push(existing);
        } else {
            if state.projects.len() >= MAX_PROJECTS {
                let removed = state.projects.remove(0);
                let prev_rows = state.rows.len();
                state.rows.retain(|(p, _)| p != &removed);
                let removed_trunc = state.truncated.remove(&removed);
                if state.rows.len() != prev_rows || removed_trunc {
                    state.rev += 1;
                }
                state.sources.retain(|_, r| r.project_id != removed);
                let sources = &state.sources;
                state.live.retain(|id| sources.contains_key(id));
                state.completed.retain(|id, _| sources.contains_key(id));
                state.explicit.retain(|_, p| p != &removed);
                let remaining = &state.explicit;
                state.explicit_order.retain(|id| remaining.contains_key(id));
                evicted = Some(removed);
            }
            state.projects.push(project.into());
        }
        self.problems.wake.notify_one();
        Ok(evicted)
    }
    pub fn register_problem_run(&self, run: &str, project: &str) -> R<()> {
        let mut state = self.problems.state.lock().expect("problem state");
        if let Some(pos) = state.explicit_order.iter().position(|id| id == run) {
            state.explicit_order.remove(pos);
        } else if state.explicit.len() >= MAX_EXPLICIT_RUNS && !state.explicit_order.is_empty() {
            let evicted = state.explicit_order.remove(0);
            state.explicit.remove(&evicted);
        }
        state.explicit.insert(run.into(), project.into());
        state.explicit_order.push(run.into());
        self.problems.wake.notify_one();
        Ok(())
    }
    pub fn explicit_problem_runs(&self, project: &str) -> Vec<String> {
        self.problems
            .state
            .lock()
            .expect("problem state")
            .explicit
            .iter()
            .filter(|(_, p)| p.as_str() == project)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub async fn problem_refresh_lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.problems.gate.lock().await
    }
    pub fn problem_result(&self, p: ProblemsQuery) -> R<ProblemsResult> {
        let limit = p.limit.unwrap_or(100);
        if limit == 0 || limit > 100 {
            return Err(ObserveError::InvalidInput.into());
        }
        let state = self.problems.state.lock().expect("problem state");
        let rev = state.rev.to_string();
        let offset = match p.cursor {
            Some(c) if c.rev == rev => c.offset as usize,
            Some(_) => return Err(ObserveError::InvalidCursor.into()),
            None => 0,
        };
        let rows: Vec<_> = state
            .rows
            .iter()
            .map(|(project, problem)| (project, problem))
            .chain(state.lsp.iter().flat_map(|((project, _), source)| {
                source
                    .rows
                    .values()
                    .flatten()
                    .map(move |problem| (project, problem))
            }))
            .filter(|(project, _)| *project == &p.project_id)
            .collect();
        if offset > rows.len() {
            return Err(ObserveError::InvalidCursor.into());
        }
        let mut items = Vec::new();
        let mut bytes = 256; // envelope, revision and cursor
        for (_, problem) in rows.iter().skip(offset).take(limit as usize) {
            let size = serde_json::to_vec(problem)
                .expect("problem serializes")
                .len()
                + 1;
            if bytes + size > 768 * 1024 {
                break;
            }
            bytes += size;
            items.push((*problem).clone());
        }
        let next = offset + items.len();
        Ok(ProblemsResult {
            rev: rev.clone(),
            items,
            next_cursor: (next < rows.len()).then_some(ProblemsCursor {
                rev,
                offset: next as u32,
            }),
            truncated: state.truncated.contains(&p.project_id)
                || state.lsp.iter().any(|((project, _), source)| {
                    project == &p.project_id && (!source.truncated.is_empty() || source.saturated)
                }),
        })
    }
    /// The caller holds the refresh gate. Keep only the current history page,
    /// live commands and selected runs. Never touch log files or execution rows.
    pub async fn retain_problem_runs(&self, project: &str, keep: &HashSet<&str>, hub: &Hub) {
        self.retain_problem_readers(project, keep).await;
        let mut state = self.problems.state.lock().expect("problem state");
        let removed: Vec<_> = state
            .sources
            .values()
            .filter(|run| run.project_id == project && !keep.contains(run.run_id.as_str()))
            .map(|run| run.run_id.clone())
            .collect();
        if state.forget(&removed.iter().map(String::as_str).collect()) {
            state.changed(project, hub);
        }
    }
    pub fn apply_problem_batch(
        &self,
        run: ProblemRun,
        problems: Vec<Problem>,
        overflow: bool,
        hub: &Hub,
    ) -> R<()> {
        self.record_problem_batch(run, problems, overflow, false, hub)
            .map(drop)
    }
    pub(crate) fn record_problem_batch(
        &self,
        run: ProblemRun,
        problems: Vec<Problem>,
        overflow: bool,
        live: bool,
        hub: &Hub,
    ) -> R<bool> {
        let mut state = self.problems.state.lock().expect("problem state");
        let mut changed = false;
        if !live && let Some(oldest) = state.overflow(&run) {
            changed |= state.forget(&HashSet::from([oldest.as_str()]));
            changed |= state.truncated.insert(run.project_id.clone());
            if oldest == run.run_id {
                if changed {
                    state.changed(&run.project_id, hub);
                }
                return Ok(false);
            }
        }
        if !state.sources.contains_key(&run.run_id) && state.sources.len() >= MAX_RUNS {
            return Err(ObserveError::LimitExceeded.into());
        }
        if live {
            state.live.insert(run.run_id.clone());
        } else {
            state.live.remove(&run.run_id);
        }
        let source = format!("run:{}", run.run_id);
        let previous = state.sources.insert(run.run_id.clone(), run.clone());
        let restarted = previous.as_ref().is_some_and(|old| {
            old.attempt_id != run.attempt_id
                || old.started_ms != run.started_ms
                || old.root != run.root
        });
        if restarted {
            state.completed.remove(&run.run_id);
            state.rows.retain(|(_, p)| p.source != source);
            // A restart is itself a lifecycle change, including an empty previous source.
            changed = true;
        }
        if overflow && state.truncated.insert(run.project_id.clone()) {
            changed = true;
        }
        let mut room = if problems.is_empty() {
            0
        } else {
            state.remaining(&run.project_id)
        };
        let mut complete = true;
        for mut problem in problems {
            problem.source = source.clone();
            if state.rows.iter().any(|(_, p)| p == &problem) {
                continue;
            }
            if room == 0 {
                complete = false;
                changed |= state.truncated.insert(run.project_id.clone());
                break;
            }
            room -= 1;
            state.rows.push((run.project_id.clone(), problem));
            changed = true;
        }
        if changed {
            state.changed(&run.project_id, hub);
        }
        Ok(complete)
    }
    pub fn mark_problem_history_truncated(&self, project: &str, hub: &Hub) {
        let mut state = self.problems.state.lock().expect("problem state");
        if state.truncated.insert(project.into()) {
            state.changed(project, hub);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devbox_core::run_log::attempt_marker;

    fn run(root: &std::path::Path, id: &str, project_id: &str) -> ProblemRun {
        ProblemRun {
            run_id: id.into(),
            project_id: project_id.into(),
            root: root.into(),
            source_cwd: Some(root.into()),
            windows_directory: None,
            path: root.join(format!("{id}.log")),
            attempt_id: Some("one".into()),
            started_ms: 1,
        }
    }

    fn record(stream: &str, text: &str) -> String {
        format!("2026-10-20T01:02:03.004Z\t{stream}\t{text}\n")
    }

    #[tokio::test]
    async fn rotating_history_keeps_recent_problems_other_projects_and_selected_or_live_runs() {
        let temp = tempfile::tempdir().expect("fixture");
        let service = ObserveService::default();
        let hub = Hub::new();
        let sample = |line| Problem {
            file: "x.ts".into(),
            line,
            col: Some(1),
            severity: ProblemSeverity::Error,
            message: "TS1005: expected".into(),
            source: String::new(),
        };
        for project in ["p", "other"] {
            service.register_problem_project(project).expect("observe");
        }
        service.register_problem_run("pin", "p").expect("select");
        for (id, project, live) in [
            ("pin", "p", false),
            ("live", "p", true),
            ("first", "p", false),
            ("foreign", "other", false),
        ] {
            let r = run(temp.path(), id, project);
            std::fs::write(&r.path, record("s", &attempt_marker("one"))).expect("log");
            let mut batch = service.read_problem_batch(&r).await.expect("read");
            batch.problems.push(sample(1));
            service
                .commit_problem_batch(r, batch, live, &hub)
                .await
                .expect("commit");
        }
        let before = service.problem_rev();
        for i in 1..=10_000 {
            let mut r = run(temp.path(), &format!("done-{i}"), "p");
            r.started_ms = u64::from(i) + 1;
            let rows = if i % 100 == 0 {
                vec![sample(i)]
            } else {
                vec![]
            };
            service
                .apply_problem_batch(r, rows, false, &hub)
                .expect("rotate");
        }
        service
            .apply_problem_batch(
                run(temp.path(), "second", "other"),
                vec![sample(2)],
                false,
                &hub,
            )
            .expect("new project result");
        assert!(service.problem_rev() > before);
        let result = |id: &str| {
            service
                .problem_result(ProblemsQuery {
                    project_id: id.into(),
                    limit: None,
                    cursor: None,
                })
                .expect("snapshot")
        };
        assert_eq!(result("other").items.len(), 2);
        assert!(result("p").truncated);
        assert_eq!(
            result("p")
                .items
                .iter()
                .map(|p| p.source.as_str())
                .collect::<Vec<_>>(),
            ["run:pin", "run:live", "run:done-9900", "run:done-10000"]
        );
        assert_eq!(
            service.problems.state.lock().expect("state").sources.len(),
            128 + 4
        );
        assert!(!service.has_problem_source("done-9872"));
        assert!(service.has_problem_source("done-9873"));
        assert!(service.problems.readers.lock().await.contains_key("live"));
        assert!(
            !service
                .problems
                .state
                .lock()
                .expect("problem state")
                .completed
                .contains_key("first")
        );
        assert!(temp.path().join("first.log").exists());
        service.shutdown().await;
    }

    #[tokio::test]
    async fn project_and_explicit_run_registries_evict_lru_cleanup_readers_and_reset_watcher() {
        let temp = tempfile::tempdir().expect("fixture");
        let service = ObserveService::default();
        let hub = Hub::new();
        let live_p1 = run(temp.path(), "r-1-live", "p-1");
        let done_p1 = run(temp.path(), "r-1-done", "p-1");
        std::fs::write(
            &live_p1.path,
            record("s", &attempt_marker("one")) + &record("e", "x.ts(1,1): error live"),
        )
        .expect("write live");
        std::fs::write(
            &done_p1.path,
            record("s", &attempt_marker("one")) + &record("e", "x.ts(2,1): error done"),
        )
        .expect("write done");
        for i in 0..8 {
            assert!(
                service
                    .register_problem_project(&format!("p-{i}"))
                    .expect("register")
                    .is_none()
            );
        }
        for (r, live) in [(&live_p1, true), (&done_p1, false)] {
            let batch = service.read_problem_batch(r).await.expect("ingest");
            service
                .commit_problem_batch(r.clone(), batch, live, &hub)
                .await
                .expect("commit");
        }
        let rev_before = service.problem_rev();
        assert!(
            service
                .register_problem_project("p-0")
                .expect("refresh")
                .is_none()
        );
        let evicted = service.register_problem_project("p-8").expect("evict LRU");
        assert_eq!(evicted.as_deref(), Some("p-1"));
        assert!(service.problem_rev() > rev_before);
        service.discard_problem_project("p-1").await;
        assert!(
            !service
                .problems
                .readers
                .lock()
                .await
                .contains_key("r-1-live")
        );
        assert!(
            !service
                .problems
                .state
                .lock()
                .expect("problem state")
                .completed
                .contains_key("r-1-done")
        );
        // Re-registering p-1 replays both live and completed diagnostics.
        let _ = service
            .register_problem_project("p-1")
            .expect("re-register");
        for (r, live) in [(&live_p1, true), (&done_p1, false)] {
            let batch = service.read_problem_batch(r).await.expect("re-ingest");
            assert_eq!(batch.problems.len(), 1);
            service
                .commit_problem_batch(r.clone(), batch, live, &hub)
                .await
                .expect("re-commit");
        }
        assert_eq!(
            service
                .problem_result(ProblemsQuery {
                    project_id: "p-1".into(),
                    limit: Some(10),
                    cursor: None,
                })
                .expect("restored")
                .items
                .len(),
            2
        );
        for i in 0..40 {
            service
                .register_problem_run(&format!("exp-{i}"), "p-0")
                .expect("explicit LRU");
        }
        let explicit = service.explicit_problem_runs("p-0");
        assert_eq!(explicit.len(), 32);
        assert!(!explicit.contains(&"exp-0".to_owned()) && explicit.contains(&"exp-39".to_owned()));

        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        assert!(service.start_problem_watch(async move {
            let _ = done_tx.send(());
        }));
        done_rx.await.expect("first watcher ran");
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !service.start_problem_watch(async {}) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("watcher flag resets after task exits");
        service.shutdown().await;
    }
}
