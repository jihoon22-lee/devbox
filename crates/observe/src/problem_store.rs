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
    pub(crate) fn needs_eviction(&self, project: &str) -> bool {
        self.projects.len() >= MAX_PROJECTS && !self.projects.iter().any(|id| id == project)
    }
    pub(crate) fn register(&mut self, project: &str, selected: Option<&str>) -> Option<String> {
        let mut evicted = None;
        if let Some(pos) = self.projects.iter().position(|p| p == project) {
            let existing = self.projects.remove(pos);
            self.projects.push(existing);
        } else {
            if self.projects.len() >= MAX_PROJECTS {
                let removed = self.projects.remove(0);
                let prev_rows = self.rows.len();
                self.rows.retain(|(p, _)| p != &removed);
                let removed_trunc = self.truncated.remove(&removed);
                if self.rows.len() != prev_rows || removed_trunc {
                    self.rev += 1;
                }
                self.sources.retain(|_, r| r.project_id != removed);
                let sources = &self.sources;
                self.live.retain(|id| sources.contains_key(id));
                self.completed.retain(|id, _| sources.contains_key(id));
                self.explicit.retain(|_, p| p != &removed);
                let remaining = &self.explicit;
                self.explicit_order.retain(|id| remaining.contains_key(id));
                evicted = Some(removed);
            }
            self.projects.push(project.into());
        }
        if let Some(run) = selected {
            self.select_run(run, project);
        }
        evicted
    }
    fn select_run(&mut self, run: &str, project: &str) {
        if let Some(pos) = self.explicit_order.iter().position(|id| id == run) {
            self.explicit_order.remove(pos);
        } else if self.explicit.len() >= MAX_EXPLICIT_RUNS && !self.explicit_order.is_empty() {
            let evicted = self.explicit_order.remove(0);
            self.explicit.remove(&evicted);
        }
        self.explicit.insert(run.into(), project.into());
        self.explicit_order.push(run.into());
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
        let mut readers = self.problems.readers.lock().await;
        let mut state = self.problems.state.lock().expect("problem state");
        // Log search can select a run after the refresh captured its page.
        let retained =
            |id: &str| keep.contains(id) || state.explicit.get(id).is_some_and(|p| p == project);
        readers.retain(|id, reader| reader.run.project_id != project || retained(id));
        let removed: Vec<_> = state
            .sources
            .values()
            .filter(|run| run.project_id == project && !retained(&run.run_id))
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
        service.register_problem_project("p", Some("pin")).await;
        service.register_problem_project("other", None).await;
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
            let id = format!("p-{i}");
            let selected = (i == 1).then_some("r-1-live");
            assert_eq!(service.register_problem_project(&id, selected).await, None);
        }
        for (r, live) in [(&live_p1, true), (&done_p1, false)] {
            let batch = service.read_problem_batch(r).await.expect("ingest");
            service
                .commit_problem_batch(r.clone(), batch, live, &hub)
                .await
                .expect("commit");
        }
        let rev_before = service.problem_rev();
        let gate = service.problem_refresh_lock().await;
        let mut ninth = std::pin::pin!(service.register_problem_project("p-8", None));
        let mut select = std::pin::pin!(service.register_problem_project("p-0", Some("r-0")));
        // The pending eviction must respect a selection made during that scan.
        std::future::poll_fn(|cx| {
            assert!(ninth.as_mut().poll(cx).is_pending());
            assert_eq!(select.as_mut().poll(cx), std::task::Poll::Ready(None));
            std::task::Poll::Ready(())
        })
        .await;
        drop(gate);
        let evicted = ninth.await;
        assert!(service.explicit_problem_runs("p-1").is_empty());
        assert_eq!(service.explicit_problem_runs("p-0"), ["r-0"]);
        assert_eq!(evicted.as_deref(), Some("p-1"));
        assert!(service.problem_rev() > rev_before);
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
        service.register_problem_project("p-1", None).await;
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
        // A selection newer than the captured page also protects the live reader.
        service
            .register_problem_project("p-1", Some("r-1-live"))
            .await;
        service
            .retain_problem_runs("p-1", &HashSet::new(), &hub)
            .await;
        assert!(service.has_problem_source("r-1-live"));
        assert!(
            service
                .problems
                .readers
                .lock()
                .await
                .contains_key("r-1-live")
        );
        for i in 0..40 {
            service
                .register_problem_project("p-0", Some(&format!("exp-{i}")))
                .await;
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
