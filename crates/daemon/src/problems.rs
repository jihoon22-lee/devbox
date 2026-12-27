use super::state::Services;
use devbox_observe::{ObserveError, ProblemRun, ProblemsQuery, ProblemsResult};
use devbox_protocol::{Fail, Internal};
use notify::{RecursiveMode, Watcher};
use std::{path::PathBuf, sync::Arc};
type R<T> = Result<T, Fail<ObserveError>>;

pub(super) async fn query(s: Arc<Services>, p: ProblemsQuery) -> R<ProblemsResult> {
    if p.limit.is_some_and(|limit| limit == 0 || limit > 100) {
        return Err(ObserveError::InvalidInput.into());
    }
    register(&s, &p.project_id).await?;
    refresh(&s, Some(&p.project_id)).await?;
    s.observe.problem_result(p)
}
pub(super) async fn register(s: &Arc<Services>, project: &str) -> R<()> {
    let projects = s
        .projects
        .list(devbox_projects::ListProjects {})
        .await
        .map_err(|e| Fail::Internal(format!("read problem projects: {e:?}")))?;
    if !projects.items.iter().any(|p| p.id == project) {
        return Err(ObserveError::ProjectNotFound.into());
    }
    let guard = s.observe.problem_refresh_lock().await;
    if let Some(evicted) = s.observe.register_problem_project(project)? {
        s.observe.discard_problem_project(&evicted).await;
    }
    drop(guard);
    let weak = Arc::downgrade(s);
    let observe = s.observe.clone();
    let hub = s.hub.clone();
    let root = s.paths.data_dir.clone();
    let stop = observe.cancellation();
    let (ready, started) = tokio::sync::oneshot::channel();
    let launched = s.observe.start_problem_watch(async move {
        let (send, mut events) = tokio::sync::mpsc::channel(1);
        let logs = root.join("runs");
        let watched_logs = logs.clone();
        let mut watcher =
            match notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.as_ref().is_ok_and(|e| {
                    !e.kind.is_access() && e.paths.iter().any(|p| p.starts_with(&logs))
                }) {
                    let _ = send.try_send(());
                }
            }) {
                Ok(w) => w,
                Err(e) => {
                    tracing::debug!(?e, "problem watcher unavailable");
                    let _ = ready.send(Err(ObserveError::SourceUnavailable));
                    return;
                }
            };
        if let Err(e) = watcher.watch(&root, RecursiveMode::NonRecursive) {
            tracing::debug!(?e, "problem log watch unavailable");
            let _ = ready.send(Err(ObserveError::SourceUnavailable));
            return;
        }
        let mut watching_runs = false;
        if watched_logs.is_dir() {
            if let Err(e) = watcher.watch(&watched_logs, RecursiveMode::NonRecursive) {
                tracing::debug!(?e, "problem run directory watch unavailable");
                let _ = ready.send(Err(ObserveError::SourceUnavailable));
                return;
            }
            watching_runs = true;
        }
        let mut runtime = hub.subscribe("runtime.changed");
        let _ = ready.send(Ok(()));
        loop {
            tokio::select! {
                _=stop.cancelled()=>break,
                _=events.recv()=>{},
                _=runtime.recv()=>{},
                _=observe.problem_wake()=>{},
            }
            if !watched_logs.is_dir() {
                watching_runs = false;
            }
            if !watching_runs && watched_logs.is_dir() {
                if let Err(e) = watcher.watch(&watched_logs, RecursiveMode::NonRecursive) {
                    tracing::debug!(?e, "watch new run directory");
                    continue;
                }
                watching_runs = true;
            }
            let Some(s) = weak.upgrade() else {
                break;
            };
            let outcome =
                tokio::select! {_=stop.cancelled()=>break,result=refresh(&s, None)=>result};
            if let Err(e) = outcome {
                tracing::debug!(?e, "problem log refresh failed");
            }
        }
    });
    if launched {
        started.await.internal("start problem log watcher")??;
    }
    Ok(())
}
async fn refresh(s: &Services, requested: Option<&str>) -> R<()> {
    let _guard = s.observe.problem_refresh_lock().await;
    let projects = s
        .projects
        .list(devbox_projects::ListProjects {})
        .await
        .map_err(|e| Fail::Internal(format!("read problem roots: {e:?}")))?;
    // A direct request waits only for its project. Background refreshes try
    // all registered projects even if one of their logs cannot be opened.
    if let Some(id) = requested {
        let project = projects
            .items
            .iter()
            .find(|p| p.id == id)
            .ok_or(ObserveError::ProjectNotFound)?;
        // The registry may have evicted this project while the caller
        // waited for the file watch to start. Reclaim under the same gate.
        if !s
            .observe
            .problem_projects()
            .iter()
            .any(|registered| registered == id)
            && let Some(evicted) = s.observe.register_problem_project(id)?
        {
            s.observe.discard_problem_project(&evicted).await;
        }
        return refresh_project(s, id, &project.path).await;
    }
    for id in s.observe.problem_projects() {
        let Some(project) = projects.items.iter().find(|p| p.id == id) else {
            continue;
        };
        if refresh_project(s, &id, &project.path).await.is_err() {
            tracing::debug!("problem refresh unavailable for one project");
        }
    }
    Ok(())
}
async fn refresh_project(s: &Services, id: &str, root: &str) -> R<()> {
    let mut page = s
        .runs
        .problem_runs(id)
        .await
        .map_err(|e| Fail::Internal(format!("read problem history: {e:?}")))?;
    if page.truncated {
        s.observe.mark_problem_history_truncated(id, &s.hub);
    }
    for run_id in s.observe.explicit_problem_runs(id) {
        if !page.items.iter().any(|r| r.run_id == run_id) {
            page.items.push(
                s.runs
                    .run_log_metadata(&run_id)
                    .await
                    .map_err(|e| Fail::Internal(format!("read explicitly observed run: {e:?}")))?,
            );
        }
    }
    let keep = page.items.iter().map(|r| r.run_id.as_str()).collect();
    s.observe.retain_problem_runs(id, &keep, &s.hub).await;
    for initial in page.items {
        // Problems are a project's; a run never changes its owner.
        if initial.project_id.as_deref() != Some(id) {
            return Err(ObserveError::StateChanged.into());
        }
        let mut meta = initial;
        let mut stable = false;
        for _ in 0..3 {
            let run = ProblemRun {
                run_id: meta.run_id.clone(),
                project_id: id.into(),
                root: PathBuf::from(root),
                source_cwd: meta.source_cwd.clone(),
                windows_directory: meta.windows_directory.clone(),
                path: meta.path.clone(),
                attempt_id: meta.attempt_id.clone(),
                started_ms: meta.started_ms,
            };
            let batch = s.observe.read_problem_batch(&run).await?;
            let current = s
                .runs
                .run_log_metadata(&meta.run_id)
                .await
                .map_err(|e| Fail::Internal(format!("validate problem invocation: {e:?}")))?;
            if current.project_id != meta.project_id {
                return Err(ObserveError::StateChanged.into());
            }
            if current.attempt_id != meta.attempt_id || current.started_ms != meta.started_ms {
                s.observe.discard_problem_reader(&meta.run_id).await;
                meta = current;
                continue;
            }
            s.observe
                .commit_problem_batch(run, batch, current.live, &s.hub)
                .await?;
            stable = true;
            break;
        }
        if !stable {
            return Err(ObserveError::StateChanged.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_missing_explicit_run_cannot_stop_another_projects_diagnostics() {
        let home = tempfile::tempdir().expect("owned home");
        let s = crate::build_services_for_test(home.path());
        let mut ids = vec![];
        for name in ["broken", "intact"] {
            let path = home.path().join(name);
            std::fs::create_dir(&path).expect("project");
            let p = s
                .projects
                .add(devbox_projects::AddProject {
                    path: path.to_string_lossy().into_owned(),
                })
                .await
                .expect("add project");
            ids.push(p.id);
        }
        s.observe
            .register_problem_project(&ids[0])
            .expect("register");
        s.observe
            .register_problem_run("missing", &ids[0])
            .expect("selected");
        let read = |id: &str| {
            query(
                s.clone(),
                ProblemsQuery {
                    project_id: id.into(),
                    limit: None,
                    cursor: None,
                },
            )
        };
        assert!(read(&ids[0]).await.is_err());
        assert!(read(&ids[1]).await.expect("other project").items.is_empty());
        assert!(read(&ids[0]).await.is_err());
        // Simulate concurrent registrations between register and refresh.
        for i in 0..8 {
            s.observe
                .register_problem_project(&format!("lru-{i}"))
                .expect("eviction");
        }
        assert!(!s.observe.problem_projects().contains(&ids[1]));
        refresh(&s, Some(&ids[1])).await.expect("register again");
        assert!(s.observe.problem_projects().contains(&ids[1]));
        s.observe.shutdown().await;
    }
}
