//! Resolve clicked log locations without opening a shell or interpreting a URL.
use super::state::Services;
use devbox_observe::{FileLocation, LogSource, ObserveError, ResolveFileLocation};
use devbox_protocol::Fail;
use devbox_runtime::{ContainerInfo, ReadAge};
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
        LogSource::Run { run_id } => {
            let context = s
                .runs
                .location_context(&run_id)
                .await
                .map_err(|_| ObserveError::RunNotFound)?;
            let project = s
                .projects
                .get(&context.project_id)
                .await
                .map_err(|error| Fail::Internal(format!("resolve location project: {error:?}")))?
                .ok_or(ObserveError::ProjectNotFound)?;
            let root = PathBuf::from(project.path);
            let cwd = match context.cwd {
                Some(cwd) => PathBuf::from(cwd),
                // Old records predate cwd capture. Absolute Linux paths remain
                // unambiguous; never guess a relative file in the project root.
                None if Path::new(&p.path).is_absolute() => root.clone(),
                None => return Err(ObserveError::SourceUnavailable.into()),
            };
            (cwd, context.windows.map(|w| w.directory), vec![root])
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
    // The kept list first, then once more for a container it does not have, and for a name:
    // a name can pass to another container while the list is kept, an ID cannot.
    for age in [ReadAge::Recent, ReadAge::Now] {
        let Ok(rows) = s.containers.read(age).await.containers(&roots) else {
            continue;
        };
        if let Some(container) = find_container(&rows, source) {
            if matches!(age, ReadAge::Recent) && container.name == source {
                continue;
            }
            let id = container
                .project_id
                .as_deref()
                .ok_or(ObserveError::SourceWithoutProject)?;
            let root = roots.iter().find(|root| root.id == id);
            return Ok(root.ok_or(ObserveError::SourceUnavailable)?.path.clone());
        }
    }
    Err(ObserveError::SourceUnavailable.into())
}

/// A source is an ID picked from the list, or a name or an ID written by hand.
fn find_container<'a>(rows: &'a [ContainerInfo], source: &str) -> Option<&'a ContainerInfo> {
    let exact = rows
        .iter()
        .find(|row| row.name == source)
        .or_else(|| rows.iter().find(|row| row.id == source));
    // Only a long hex text is taken for a part of an ID: `db` may as well be a name. The list
    // has 12 characters of an ID, so a full one begins with what is listed.
    if exact.is_some() || source.len() < 12 || !source.bytes().all(|b| b.is_ascii_hexdigit()) {
        return exact;
    }
    let mut found = rows.iter().filter(|row| {
        row.id.len() >= 12 && (source.starts_with(&row.id) || row.id.starts_with(source))
    });
    found.next().filter(|_| found.next().is_none())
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
                id: "old-run".into(), project_id: project_id.clone(), def_id: "task".into(),
                kind: devbox_runtime::RunKind::Task, state: devbox_runtime::RunState::Exited,
                exit: None, started_ms: 1, ended_ms: Some(2), restarts: 0, unit: "owned-fixture.service".into(),
                ready: false, pid: None, port: None, attempt_id: None,
                agent_id: None, windows: Some(devbox_runtime::WindowsRun { directory: r"C:\dev\source\old".into(), notice: "owned fixture".into() }),
            };
            let body = serde_json::json!({ "run": run, "source_cwd": original, "restart": "no", "start_limit": null, "worktree": null, "start_limit_notified": false }).to_string();
            tx.execute("INSERT INTO runtime_runs(id,project_id,started_ms,body) VALUES('old-run',?1,1,?2)", [&project_id, &body])?;
            Ok(())
        }).await.expect("fixture result");
        services
            .runs
            .define(devbox_runtime::DefineRun {
                project_id: project.id,
                expect: None,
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
    async fn a_container_line_opens_a_file_of_its_own_project() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        let a = project_with_source(&services, home.path(), "a").await;
        let b = project_with_source(&services, home.path(), "b").await;
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        rows(home.path(), &[("0123456789ab", "web", Some(&b))]);
        let opened = open_from_container(&services, "0123456789ab")
            .await
            .expect("the container's file");
        assert_eq!(opened, source_of(&b));
        // One that started after the kept read is found by reading again.
        rows(home.path(), &[("ba9876543210", "later", Some(&a))]);
        tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
        let opened = open_from_container(&services, "later")
            .await
            .expect("a new container");
        assert_eq!(opened, source_of(&a));
    }
    #[tokio::test]
    async fn a_container_name_is_not_the_start_of_an_id() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        let a = project_with_source(&services, home.path(), "a").await;
        let b = project_with_source(&services, home.path(), "b").await;
        // The other one comes first: the order of the list decides nothing.
        let other = ("db0123456789", "other", Some(&a));
        rows(home.path(), &[other, ("fedcba987654", "db", Some(&b))]);
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        let opened = open_from_container(&services, "db")
            .await
            .expect("the container of that name");
        assert_eq!(opened, source_of(&b));
        let full = format!("fedcba987654{}", "0".repeat(52));
        for id in ["fedcba987654", full.as_str()] {
            let opened = open_from_container(&services, id)
                .await
                .expect("the container of that ID");
            assert_eq!(opened, source_of(&b), "{id}");
        }
        rows(home.path(), &[other]);
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        for text in ["db", "db012345678", "fedcba987654"] {
            assert!(
                matches!(
                    open_from_container(&services, text).await,
                    Err(Fail::Domain(ObserveError::SourceUnavailable))
                ),
                "{text}"
            );
        }
    }
    #[tokio::test]
    async fn a_name_typed_by_hand_is_read_anew_and_comes_before_an_id() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        let a = project_with_source(&services, home.path(), "a").await;
        let b = project_with_source(&services, home.path(), "b").await;
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        rows(home.path(), &[("0123456789ab", "web", Some(&b))]);
        let opened = open_from_container(&services, "web").await.expect("first");
        assert_eq!(opened, source_of(&b));
        // The name passed to a container of another project within the kept read's time.
        rows(home.path(), &[("ba9876543210", "web", Some(&a))]);
        // `Now` accepts a read under two seconds old.
        tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
        let opened = open_from_container(&services, "web").await.expect("anew");
        assert_eq!(opened, source_of(&a));

        // One container is named like the ID of another: the name wins.
        rows(
            home.path(),
            &[
                ("fedcba987654", "other", Some(&a)),
                ("111111111111", "fedcba987654", Some(&b)),
            ],
        );
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        let opened = open_from_container(&services, "fedcba987654")
            .await
            .expect("the container of that name");
        assert_eq!(opened, source_of(&b));
    }
    #[tokio::test]
    async fn a_container_without_a_project_is_refused() {
        let home = tempfile::tempdir().expect("fixture result");
        let mut services = crate::build_services_for_test(home.path());
        project_with_source(&services, home.path(), "a").await;
        rows(home.path(), &[("0123456789ab", "loose", None)]);
        fake_docker(&mut services, home.path(), "exec /bin/cat rows");
        assert!(matches!(
            open_from_container(&services, "loose").await,
            Err(Fail::Domain(ObserveError::SourceWithoutProject))
        ));
        // Not found out is not "belongs to none".
        for body in ["exit 1", "echo nonsense"] {
            fake_docker(&mut services, home.path(), body);
            assert!(
                matches!(
                    open_from_container(&services, "loose").await,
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
            open_from_container(&services, "loose").await,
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
