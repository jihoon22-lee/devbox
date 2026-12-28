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
    register(&s, &p.project_id, None).await?;
    // A concurrent registration must not evict this project before we copy its rows.
    let _guard = refresh(&s, Some(&p.project_id)).await?;
    s.observe.problem_result(p)
}
pub(super) async fn register(s: &Arc<Services>, project: &str, selected: Option<&str>) -> R<()> {
    let projects = s
        .projects
        .list(devbox_projects::ListProjects {})
        .await
        .map_err(|e| Fail::Internal(format!("read problem projects: {e:?}")))?;
    if !projects.items.iter().any(|p| p.id == project) {
        return Err(ObserveError::ProjectNotFound.into());
    }
    s.observe.register_problem_project(project, selected).await;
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
            let outcome = tokio::select! {
                _ = stop.cancelled() => break,
                result = refresh(&s, None) => result.map(drop),
            };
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
async fn refresh<'a>(
    s: &'a Services,
    requested: Option<&str>,
) -> R<tokio::sync::MutexGuard<'a, ()>> {
    let guard = s.observe.problem_refresh_lock().await;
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
        {
            s.observe.register_problem_project_locked(id, None).await;
        }
        refresh_project(s, id, &project.path).await?;
        return Ok(guard);
    }
    for id in s.observe.problem_projects() {
        let Some(project) = projects.items.iter().find(|p| p.id == id) else {
            continue;
        };
        if refresh_project(s, &id, &project.path).await.is_err() {
            tracing::debug!("problem refresh unavailable for one project");
        }
    }
    Ok(guard)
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
            .register_problem_project(&ids[0], Some("missing"))
            .await;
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
                .register_problem_project(&format!("lru-{i}"), None)
                .await;
        }
        assert!(!s.observe.problem_projects().contains(&ids[1]));
        let guard = refresh(&s, Some(&ids[1])).await.expect("register again");
        assert!(s.observe.problem_projects().contains(&ids[1]));
        drop(guard);
        s.observe.shutdown().await;
    }

    #[tokio::test]
    async fn direct_refresh_keeps_the_project_until_its_result_is_copied() {
        let home = tempfile::tempdir().expect("owned home");
        let s = crate::build_services_for_test(home.path());
        let path = home.path().join("selected");
        std::fs::create_dir(&path).expect("project");
        let id = s
            .projects
            .add(devbox_projects::AddProject {
                path: path.to_string_lossy().into_owned(),
            })
            .await
            .expect("register project")
            .id;
        let others: Vec<_> = (0..7).map(|i| format!("other-{i}")).collect();
        for other in &others {
            s.observe.register_problem_project(other, None).await;
        }
        s.observe.register_problem_project(&id, None).await;
        s.observe.mark_problem_history_truncated(&id, &s.hub);

        let mut ninth = std::pin::pin!(s.observe.register_problem_project("ninth", None));
        let snapshot = {
            let _guard = refresh(&s, Some(&id)).await.expect("direct refresh");
            // Other log selections can make the requested project the oldest.
            for other in &others {
                s.observe.register_problem_project(other, None).await;
            }
            std::future::poll_fn(|cx| {
                assert!(ninth.as_mut().poll(cx).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            s.observe
                .problem_result(ProblemsQuery {
                    project_id: id.clone(),
                    limit: None,
                    cursor: None,
                })
                .expect("snapshot")
        };
        assert_eq!(ninth.await, Some(id));
        assert!(snapshot.truncated);
        s.observe.shutdown().await;
    }

    #[tokio::test]
    async fn log_search_registers_existing_and_new_projects_during_problem_refresh() {
        use devbox_observe::{LogSource, SearchLogs};
        use devbox_runtime::exit_record::ExitStore;
        let home = tempfile::tempdir().expect("owned home");
        let s = crate::build_services_for_test(home.path());
        let mut projects = Vec::new();
        let mut sources = Vec::new();
        for id in ["existing", "new"] {
            let path = home.path().join(id);
            std::fs::create_dir(&path).expect("project");
            let project = s
                .projects
                .add(devbox_projects::AddProject {
                    path: path.to_string_lossy().into_owned(),
                })
                .await
                .expect("register project")
                .id;
            projects.push(project.clone());
            let store = ExitStore::new(&s.paths.data_dir.join("runs"), id).expect("store");
            store.begin("attempt").expect("attempt");
            std::fs::write(store.log_path(), "1\to\towned line\n").expect("run log");
            let body = serde_json::json!({
                "run": {"id":id,"projectId":project,"defId":"task","kind":"task",
                    "state":"exited","startedMs":1,"endedMs":2,"restarts":0,
                    "unit":"fixture.service","ready":false,"attemptId":"attempt"},
                "restart":"no","start_limit_notified":false
            })
            .to_string();
            s.db.write(move |tx| {
                tx.execute(
                    "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body)
                     VALUES(?1,'project:'||?2,?2,1,?3)",
                    (id, project, body),
                )
            })
            .await
            .expect("record run");
            sources.push(LogSource::Run {
                run_id: id.into(),
                attempt_id: None,
            });
        }
        s.observe.register_problem_project(&projects[0], None).await;
        let guard = s.observe.problem_refresh_lock().await;
        let search = crate::logs::search(
            s.clone(),
            devbox_protocol::Ctx {
                channel: 1,
                cancel: tokio_util::sync::CancellationToken::new(),
                streams: None,
            },
            SearchLogs {
                sources,
                query: "owned".into(),
                regex: false,
                before: None,
                limit: 10,
            },
        );
        let page = tokio::time::timeout(std::time::Duration::from_secs(3), search)
            .await
            .expect("ordinary log registration must not wait for the refresh gate")
            .expect("search both logs");
        assert_eq!(page.items.len(), 2);
        assert_eq!(s.observe.problem_projects(), projects);
        assert_eq!(s.observe.explicit_problem_runs(&projects[0]), ["existing"]);
        assert_eq!(s.observe.explicit_problem_runs(&projects[1]), ["new"]);
        drop(guard);
        s.observe.shutdown().await;
    }
}
