//! Resolve clicked log locations without opening a shell or interpreting a URL.
use super::state::Services;
use devbox_observe::{FileLocation, LogSource, ObserveError, ResolveFileLocation};
use devbox_protocol::Fail;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
type R<T> = Result<T, Fail<ObserveError>>;

pub(super) async fn resolve(s: Arc<Services>, p: ResolveFileLocation) -> R<FileLocation> {
    if p.line == 0
        || p.column == Some(0)
        || p.path.len() > 4096
        || p.path.chars().any(char::is_control)
    {
        return Err(ObserveError::InvalidInput.into());
    }
    // The recorded source of the line decides the project, never the one on screen.
    let (base, windows, allowed) = match p.source {
        LogSource::Run { run_id, attempt_id } => {
            let context = s
                .runs
                .attempt_location(&run_id, attempt_id.as_deref())
                .await
                .map_err(|_| ObserveError::RunNotFound)?;
            // A personal run opens files of the folder it ran in and nothing else.
            let root = match context.project_id.as_deref() {
                Some(id) => {
                    let project = s
                        .projects
                        .get(id)
                        .await
                        .map_err(|e| Fail::Internal(format!("resolve location project: {e:?}")))?
                        .ok_or(ObserveError::ProjectNotFound)?;
                    Some(PathBuf::from(project.path))
                }
                None => None,
            };
            let cwd = match (context.cwd, &root) {
                (Some(cwd), _) => PathBuf::from(cwd),
                // Old records predate cwd capture. Absolute Linux paths remain
                // unambiguous; never guess a relative file in the project root.
                (None, Some(root)) if Path::new(&p.path).is_absolute() => root.clone(),
                (None, _) => return Err(ObserveError::SourceUnavailable.into()),
            };
            let windows = context.windows.map(|w| w.directory);
            (cwd, windows, root.into_iter().collect())
        }
        LogSource::File { path } => {
            let source = tokio::fs::canonicalize(path)
                .await
                .map_err(|_| ObserveError::SourceUnavailable)?;
            let mut allowed = vec![];
            for log_root in super::logs::roots(&s).await? {
                if let Ok(log_root) = tokio::fs::canonicalize(log_root).await {
                    allowed.push(log_root);
                }
            }
            if !allowed.iter().any(|root| source.starts_with(root)) || !source.is_file() {
                return Err(ObserveError::FileOutsideRoots.into());
            }
            let folder = source.parent().ok_or(ObserveError::SourceUnavailable)?;
            (folder.to_path_buf(), None, allowed)
        }
        LogSource::Container { id } => {
            let root = container_folder(&s, &id).await?;
            (root.clone(), None, vec![root])
        }
    };
    let target = location_path(&base, windows.as_deref(), &p.path)?;
    let canonical = tokio::fs::canonicalize(target)
        .await
        .map_err(|_| ObserveError::SourceUnavailable)?;
    // Run cwd may be an owned worktree outside the registered main directory.
    if !allowed.iter().any(|root| canonical.starts_with(root)) && !canonical.starts_with(&base) {
        return Err(ObserveError::FileOutsideRoots.into());
    }
    if !canonical.is_file() {
        return Err(ObserveError::SourceUnavailable.into());
    }
    Ok(FileLocation {
        path: canonical.to_str().ok_or(ObserveError::InvalidInput)?.into(),
        line: p.line,
        column: p.column.unwrap_or(1),
    })
}

/// The folder of the project the container belongs to. A read that failed is never taken for
/// "belongs to none".
async fn container_folder(s: &Services, source: &str) -> R<PathBuf> {
    let roots = super::observe::roots_or_none(s, "log location without projects")
        .await
        .ok_or(ObserveError::SourceUnavailable)?;
    let id = s
        .containers
        .log_project(source, &roots)
        .await
        .map_err(|_| ObserveError::SourceUnavailable)?
        .ok_or(ObserveError::SourceWithoutProject)?;
    roots
        .into_iter()
        .find(|root| root.id == id)
        .map(|root| root.path)
        .ok_or_else(|| ObserveError::SourceUnavailable.into())
}

fn location_path(base: &Path, windows: Option<&str>, text: &str) -> R<PathBuf> {
    if text.is_empty() || text.contains("://") {
        return Err(ObserveError::InvalidInput.into());
    }
    let bytes = text.as_bytes();
    let relative = if bytes.len() > 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let windows = windows.ok_or(ObserveError::InvalidInput)?;
        // Match only a directory boundary, never C:\\repo-other for C:\\repo.
        let normalized = text.replace('\\', "/");
        let prefix = format!("{}/", windows.replace('\\', "/").trim_end_matches('/'));
        if !normalized
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
        {
            return Err(ObserveError::FileOutsideRoots.into());
        }
        normalized[prefix.len()..].to_owned()
    } else {
        text.replace('\\', "/")
    };
    if relative.contains(':') {
        return Err(ObserveError::InvalidInput.into());
    }
    Ok(base.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_locations_resolve_relative_absolute_and_windows_copy_paths() {
        let base = Path::new("/owned/repo/src");
        assert_eq!(
            location_path(base, None, "file name.rs").expect("fixture result"),
            base.join("file name.rs")
        );
        assert_eq!(
            location_path(base, None, "/owned/repo/main.rs").expect("fixture result"),
            PathBuf::from("/owned/repo/main.rs")
        );
        assert_eq!(
            location_path(
                base,
                Some(r"C:\dev\repo\src"),
                r"C:\dev\repo\src\file name.rs"
            )
            .expect("fixture result"),
            base.join("file name.rs")
        );
        assert!(location_path(base, Some(r"C:\dev\repo"), r"C:\dev\repo-other\file.rs").is_err());
        assert!(
            location_path(
                base,
                Some("C:/dev/İİ/"),
                "C:/dev/i\u{0307}i\u{0307}/file.rs"
            )
            .is_err()
        );
        assert!(location_path(base, None, "https://example.com/x.rs").is_err());
        assert!(location_path(base, None, r"C:\dev\repo\file.rs").is_err());
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    #[tokio::test]
    async fn file_location_query_uses_file_parent_and_rejects_escape_and_missing_run() {
        let home = tempfile::tempdir().expect("fixture result");
        let repo = home.path().join("repo");
        std::fs::create_dir_all(repo.join("logs")).expect("fixture result");
        std::fs::write(repo.join("logs/output.log"), b"owned").expect("fixture result");
        std::fs::write(repo.join("source.rs"), b"owned").expect("fixture result");
        std::fs::write(home.path().join("outside.rs"), b"owned outside").expect("fixture result");
        let services = crate::build_services_for_test(home.path());
        services
            .projects
            .add(devbox_projects::AddProject {
                path: repo.display().to_string(),
            })
            .await
            .expect("fixture result");
        let request = |path: &str| ResolveFileLocation {
            source: LogSource::File {
                path: repo.join("logs/output.log").display().to_string(),
            },
            path: path.into(),
            line: 12,
            column: Some(3),
        };
        let location = resolve(services.clone(), request("../source.rs"))
            .await
            .expect("fixture result");
        assert_eq!(location.path, repo.join("source.rs").display().to_string());
        assert_eq!((location.line, location.column), (12, 3));
        assert!(matches!(
            resolve(services.clone(), request("../../outside.rs")).await,
            Err(Fail::Domain(ObserveError::FileOutsideRoots))
        ));
        assert!(matches!(
            resolve(services.clone(), request("missing.rs")).await,
            Err(Fail::Domain(ObserveError::SourceUnavailable))
        ));
        let mut missing = request("source.rs");
        missing.source = LogSource::Run {
            attempt_id: None,
            run_id: "missing".into(),
        };
        assert!(matches!(
            resolve(services, missing).await,
            Err(Fail::Domain(ObserveError::RunNotFound))
        ));
    }
    #[tokio::test]
    async fn merged_run_location_uses_original_source_project_cwd_and_windows_mapping() {
        let home = tempfile::tempdir().expect("fixture result");
        let repo = home.path().join("source");
        let other = home.path().join("selected");
        std::fs::create_dir_all(repo.join("old")).expect("fixture result");
        std::fs::create_dir_all(repo.join("new")).expect("fixture result");
        std::fs::create_dir_all(&other).expect("fixture result");
        for dir in ["old", "new"] {
            std::fs::write(repo.join(dir).join("source.rs"), dir).expect("fixture result");
        }
        let services = crate::build_services_for_test(home.path());
        let project = services
            .projects
            .add(devbox_projects::AddProject {
                path: repo.display().to_string(),
            })
            .await
            .expect("fixture result");
        // A second project: the line's own source must win over any other.
        services
            .projects
            .add(devbox_projects::AddProject {
                path: other.display().to_string(),
            })
            .await
            .expect("fixture result");
        let project_id = project.id.clone();
        let original = repo.join("old").display().to_string();
        services.db.write(move |tx| {
            let run = devbox_runtime::Run {
                id: "old-run".into(), project_id: Some(project_id.clone()), def_id: "task".into(),
                kind: devbox_runtime::RunKind::Task, state: devbox_runtime::RunState::Exited,
                exit: None, started_ms: 1, ended_ms: Some(2), restarts: 0, unit: "owned-fixture.service".into(),
                ready: false, pid: None, port: None, attempt_id: None, graph_fingerprint: None,
                agent_id: None, windows: Some(devbox_runtime::WindowsRun { directory: r"C:\dev\source\old".into(), notice: "owned fixture".into() }),
            };
            let body = serde_json::json!({ "run": run, "source_cwd": original, "restart": "no", "start_limit": null, "worktree": null, "start_limit_notified": false }).to_string();
            tx.execute("INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES('old-run','project:'||?1,?1,1,?2)", [&project_id, &body])?;
            Ok(())
        }).await.expect("fixture result");
        services
            .runs
            .define(devbox_runtime::DefineRun {
                expected: None,
                owner: None,
                expect: None,
                project_id: Some(project.id),
                save_to: devbox_runtime::SaveTo::ThisPc,
                def: devbox_runtime::RunDef::Task(devbox_runtime::TaskDef {
                    id: "task".into(),
                    command: "true".into(),
                    cwd: Some("new".into()),
                    ..Default::default()
                }),
            })
            .await
            .expect("fixture result");
        for path in ["source.rs", r"C:\dev\source\old\source.rs"] {
            let location = resolve(
                services.clone(),
                ResolveFileLocation {
                    source: LogSource::Run {
                        attempt_id: None,
                        run_id: "old-run".into(),
                    },
                    path: path.into(),
                    line: 1,
                    column: None,
                },
            )
            .await
            .expect("fixture result");
            assert_eq!(
                location.path,
                repo.join("old/source.rs").display().to_string()
            );
        }
        services.db.write(|tx| {
            tx.execute("UPDATE runtime_runs SET body=json_remove(body,'$.source_cwd') WHERE id='old-run'", [])?;
            Ok(())
        }).await.expect("fixture result");
        assert!(matches!(
            resolve(
                services,
                ResolveFileLocation {
                    source: LogSource::Run {
                        attempt_id: None,
                        run_id: "old-run".into()
                    },
                    path: "source.rs".into(),
                    line: 1,
                    column: None,
                }
            )
            .await,
            Err(Fail::Domain(ObserveError::SourceUnavailable))
        ));
    }
    /// A registered project with `source.rs` in it, which says whose it is.
    async fn project_with_source(
        services: &Arc<Services>,
        home: &Path,
        name: &str,
    ) -> devbox_projects::Project {
        let repo = home.join(name);
        std::fs::create_dir_all(&repo).expect("fixture result");
        std::fs::write(repo.join("source.rs"), name).expect("fixture result");
        services
            .projects
            .add(devbox_projects::AddProject {
                path: repo.display().to_string(),
            })
            .await
            .expect("fixture result")
    }
    /// A new fake `docker` that lists `home/rows`, with nothing kept from earlier reads.
    fn fake_docker(services: &mut Arc<Services>, home: &Path, body: &str) {
        let program = home.join("fake-docker");
        devbox_test_support::write_executable(
            &program,
            &format!("#!/bin/sh\ncd -- \"${{0%/*}}\" || exit 91\n{body}\n"),
        );
        Arc::get_mut(services).expect("owned fixture").containers =
            devbox_runtime::DockerContainers::new(program);
    }
    fn rows(home: &Path, containers: &[(&str, &str, Option<&devbox_projects::Project>)]) {
        let rows: String = containers
            .iter()
            .map(|(id, name, project)| {
                let labels = project.map_or(String::new(), |p| {
                    format!("com.docker.compose.project.working_dir={}", p.path)
                });
                let row = serde_json::json!({"ID": id, "Names": name, "Image": "fake",
                    "State": "running", "Status": "Up", "Ports": "", "Labels": labels});
                format!("{row}\n")
            })
            .collect();
        std::fs::write(home.join("rows"), rows).expect("fixture rows");
    }
    async fn open_from_container(services: &Arc<Services>, container: &str) -> R<String> {
        let request = ResolveFileLocation {
            source: LogSource::Container {
                id: container.into(),
            },
            path: "source.rs".into(),
            line: 1,
            column: None,
        };
        Ok(resolve(services.clone(), request).await?.path)
    }
    fn source_of(project: &devbox_projects::Project) -> String {
        format!("{}/source.rs", project.path)
    }
    #[tokio::test]
    async fn review_retained_line_refuses_replacement_and_unknown_owners() {
        let home = tempfile::tempdir().expect("fixture");
        let mut services = crate::build_services_for_test(home.path());
        let b = project_with_source(&services, home.path(), "b").await;
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        let prefix = "fedcba987654";
        let prior = format!("{prefix}{}", "a".repeat(52));
        let replacement = format!("{prefix}{}", "b".repeat(52));
        rows(home.path(), &[(&replacement, "db", Some(&b))]);
        for source in ["db", prefix, &prior] {
            assert!(matches!(
                open_from_container(&services, source).await,
                Err(Fail::Domain(ObserveError::SourceUnavailable))
            ));
        }
    }
    #[tokio::test]
    async fn a_container_line_opens_a_file_of_its_own_project() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        let a = project_with_source(&services, home.path(), "a").await;
        let b = project_with_source(&services, home.path(), "b").await;
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        let id = "b".repeat(64);
        rows(home.path(), &[(&id, "web", Some(&b))]);
        assert_eq!(
            open_from_container(&services, &id)
                .await
                .expect("original owner"),
            source_of(&b)
        );
        // A replacement with that name (or even named like the ID) cannot own this line.
        rows(home.path(), &[(&"a".repeat(64), &id, Some(&a))]);
        assert!(matches!(
            open_from_container(&services, &id).await,
            Err(Fail::Domain(ObserveError::SourceUnavailable))
        ));
    }
    #[tokio::test]
    async fn a_container_without_a_project_is_refused() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        project_with_source(&services, home.path(), "a").await;
        let id = "a".repeat(64);
        rows(home.path(), &[(&id, "loose", None)]);
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        assert!(matches!(
            open_from_container(&services, &id).await,
            Err(Fail::Domain(ObserveError::SourceWithoutProject))
        ));
        // Not found out is not "belongs to none".
        for body in ["exit 1", "echo nonsense"] {
            fake_docker(&mut services, home.path(), body);
            assert!(
                matches!(
                    open_from_container(&services, &id).await,
                    Err(Fail::Domain(ObserveError::SourceUnavailable))
                ),
                "{body}"
            );
        }
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        services
            .db
            .write(|tx| tx.execute("ALTER TABLE projects_projects RENAME TO gone", []))
            .await
            .expect("owned fixture");
        assert!(matches!(
            open_from_container(&services, &id).await,
            Err(Fail::Domain(ObserveError::SourceUnavailable))
        ));
    }
    #[tokio::test]
    async fn a_file_line_needs_no_project() {
        let home = tempfile::tempdir().expect("fixture result");
        let services = crate::build_services_for_test(home.path());
        let vault = services.notes_vault().expect("notes vault").to_path_buf();
        assert!(vault.starts_with(home.path()), "an owned vault");
        std::fs::create_dir_all(vault.join("logs")).expect("fixture result");
        std::fs::write(vault.join("logs/output.log"), b"owned").expect("fixture result");
        std::fs::write(vault.join("logs/beside.rs"), b"owned").expect("fixture result");
        std::fs::write(vault.join("above.rs"), b"owned").expect("fixture result");
        for (path, file) in [("beside.rs", "logs/beside.rs"), ("../above.rs", "above.rs")] {
            let request = ResolveFileLocation {
                source: LogSource::File {
                    path: vault.join("logs/output.log").display().to_string(),
                },
                path: path.into(),
                line: 1,
                column: None,
            };
            let location = resolve(services.clone(), request)
                .await
                .expect("fixture result");
            assert_eq!(location.path, vault.join(file).display().to_string());
        }
    }
}
