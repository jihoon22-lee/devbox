use super::state::Services;
use devbox_observe::{
    ContainerFreshness, ContainerPorts, ContainerReadState, ObserveError, PortInfo, PortList,
    PortListQuery, ProcessInfo, ProcessesQuery, ProjectRoot, PublishedPorts, UnitRun,
};
use devbox_protocol::{Fail, Internal};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
type R<T> = Result<T, Fail<ObserveError>>;

/// Tracks the last warning cause per polling route so repeated 3-5s polls log only on state transitions.
#[derive(Default)]
pub(super) struct WarnDedupe(Mutex<HashMap<&'static str, String>>);
impl WarnDedupe {
    pub(super) fn should_warn(&self, key: &'static str, cause: &str) -> bool {
        let mut map = self.0.lock().expect("observe warn dedupe");
        if map.get(key).map(String::as_str) == Some(cause) {
            return false;
        }
        map.insert(key, cause.to_owned());
        true
    }
    pub(super) fn clear(&self, key: &'static str) {
        self.0.lock().expect("observe warn dedupe").remove(key);
    }
}
/// Registered project folders: the composition input of every project attribution.
async fn read_roots(
    s: &Services,
) -> Result<Vec<ProjectRoot>, Fail<devbox_projects::ProjectsError>> {
    let projects = s.projects.list(devbox_projects::ListProjects {}).await?;
    Ok(projects
        .items
        .into_iter()
        .map(|p| ProjectRoot {
            id: p.id,
            path: p.path.into(),
        })
        .collect())
}
async fn project_roots(s: &Services) -> R<Vec<ProjectRoot>> {
    read_roots(s)
        .await
        .map_err(|e| Fail::Internal(format!("read observation projects: {e:?}")))
}
/// Roots for a listing that projects only group: a failed read costs the grouping, not the
/// listing, and is logged on state transitions by its cause.
pub(super) async fn roots_or_none(s: &Services, message: &'static str) -> Option<Vec<ProjectRoot>> {
    match read_roots(s).await {
        Ok(roots) => {
            s.observe_warnings.clear(message);
            Some(roots)
        }
        Err(error) => {
            let reason = cause(&error);
            if s.observe_warnings.should_warn(message, &reason) {
                tracing::warn!(cause = %reason, "{message}");
            }
            None
        }
    }
}
/// What a degraded listing logs about a failed projects read: the error's code. The text of
/// an internal error is free-form and may hold a path, so it is named only by its kind.
fn cause(error: &Fail<devbox_projects::ProjectsError>) -> String {
    match error {
        Fail::Domain(error) => error.to_string(),
        Fail::Internal(_) => "internal".into(),
    }
}
async fn context(s: &Services) -> R<(Vec<ProjectRoot>, Vec<UnitRun>)> {
    Ok((project_roots(s).await?, unit_runs(s).await?))
}
async fn unit_runs(s: &Services) -> R<Vec<UnitRun>> {
    let runs = s
        .runs
        .live_unit_runs()
        .await
        .map_err(|e| Fail::Internal(format!("read observation runs: {e:?}")))?;
    Ok(runs
        .into_iter()
        .map(|r| UnitRun {
            unit: r.unit,
            run_id: r.run_id,
            project_id: r.project_id,
            def_id: r.def_id,
        })
        .collect())
}
pub(super) async fn containers(
    s: Arc<Services>,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<devbox_runtime::ContainersResult, Fail<devbox_runtime::ContainerError>> {
    // Attribution only groups the list: without projects the containers are still listed.
    let projects = roots_or_none(&s, "containers listed without projects").await;
    let mut result = s
        .containers
        .list(projects.as_deref().unwrap_or_default(), cancel)
        .await?;
    result.projects_unavailable = projects.is_none();
    Ok(result)
}
/// The user's own systemd user units. Like containers, they are listed without attribution
/// when the projects cannot be read.
pub(super) async fn units(s: Arc<Services>) -> R<devbox_observe::UnitsResult> {
    let projects = roots_or_none(&s, "user units listed without projects").await;
    let unit_dir = s.paths.xdg_config_home.join("systemd/user");
    let unavailable = projects.is_none();
    let mut result = s
        .observe
        .units(projects.unwrap_or_default(), unit_dir)
        .await?;
    result.projects_unavailable = unavailable;
    Ok(result)
}
/// Every listener, and why the container rows may be missing.
pub(super) async fn port_list(s: Arc<Services>, p: PortListQuery) -> R<PortList> {
    let projects = roots_or_none(&s, "ports listed without projects").await;
    let runs = unit_runs(&s).await?;
    let age = match p.containers {
        ContainerFreshness::Recent => devbox_runtime::ReadAge::Recent,
        ContainerFreshness::Now => devbox_runtime::ReadAge::Now,
    };
    let projects_unavailable = projects.is_none();
    let (items, containers) = port_rows(&s, projects.unwrap_or_default(), runs, age).await?;
    Ok(PortList {
        items,
        projects_unavailable,
        containers,
    })
}
/// Host listeners and the one shared Docker read, started together and merged.
async fn port_rows(
    s: &Services,
    projects: Vec<ProjectRoot>,
    runs: Vec<UnitRun>,
    age: devbox_runtime::ReadAge,
) -> R<(Vec<PortInfo>, ContainerPorts)> {
    use devbox_runtime::DockerUnread;
    let (host, read) = tokio::join!(
        s.observe.ports(projects.clone(), runs),
        s.containers.read(age)
    );
    let mut read_ms = read.read_ms;
    let (published, state) = match read.containers(&projects) {
        Ok(rows) => {
            // The states whose containers hold their ports: what `docker ps` without `-a` shows.
            let holding: Vec<_> = rows
                .into_iter()
                .filter(|row| matches!(row.state.as_str(), "running" | "paused" | "restarting"))
                .map(|row| PublishedPorts {
                    container_id: row.id,
                    name: row.name,
                    ports: row.ports,
                    project_id: row.project_id,
                })
                .collect();
            match devbox_observe::docker_ports::parse(&holding) {
                Some(published) => (published, ContainerReadState::Read),
                // Not read as ports, so that answer is not a good read of them.
                None => {
                    read_ms = None;
                    (vec![], ContainerReadState::Unreadable)
                }
            }
        }
        Err(unread) => (
            vec![],
            match unread {
                DockerUnread::NotInstalled => ContainerReadState::NotInstalled,
                DockerUnread::NotAnswering => ContainerReadState::NotAnswering,
                DockerUnread::TooSlow => ContainerReadState::TooSlow,
                DockerUnread::Unreadable => ContainerReadState::Unreadable,
            },
        ),
    };
    let (items, complete) = devbox_observe::docker_ports::merge(host?, published)?;
    if !complete {
        return Ok((
            items,
            ContainerPorts {
                state: ContainerReadState::Unreadable,
                read_ms: None,
            },
        ));
    }
    Ok((items, ContainerPorts { state, read_ms }))
}
pub(super) async fn processes(s: Arc<Services>, p: ProcessesQuery) -> R<Vec<ProcessInfo>> {
    let (projects, runs) = context(&s).await?;
    s.observe.processes(p, projects, runs).await
}
/// Production composition is shared by the daemon and its owned-service integration tests.
pub fn readiness() -> devbox_runtime::Readiness {
    Arc::new(|check| {
        Box::pin(async move {
            if check.ports.is_empty() {
                return true;
            }
            tokio::task::spawn_blocking(move || {
                devbox_observe::run_ports_listening_in(
                    std::path::Path::new("/proc"),
                    &check.ports,
                    &check.unit,
                    check.pid,
                )
            })
            .await
            .internal::<ObserveError>("read readiness ports")
            .unwrap_or(false)
        })
    })
}
#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    #[test]
    fn a_failed_projects_read_is_logged_by_its_code_without_its_text() {
        use devbox_projects::ProjectsError;
        use devbox_protocol::Fail;
        assert_eq!(
            super::cause(&Fail::Domain(ProjectsError::PathInvalid {
                path: "/home/u/projects/app".into()
            })),
            "projects.path_invalid"
        );
        assert_eq!(
            super::cause(&Fail::Internal(
                "list projects: /home/u/projects/app".into()
            )),
            "internal"
        );
    }

    #[test]
    fn warn_dedupe_fires_only_on_state_transition() {
        let dedupe = super::WarnDedupe::default();
        assert!(dedupe.should_warn("containers", "internal"));
        assert!(!dedupe.should_warn("containers", "internal"));
        assert!(dedupe.should_warn("containers", "projects.path_invalid"));
        dedupe.clear("containers");
        assert!(dedupe.should_warn("containers", "internal"));
    }

    /// A fake CLI that prints one Compose container whose working directory is `dir`.
    fn fake_docker(home: &std::path::Path, dir: &str) -> devbox_runtime::DockerContainers {
        let path = home.join("fake-docker");
        devbox_test_support::write_executable(
            &path,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' '{{\"ID\":\"abc\",\"Names\":\"app-web-1\",\"Image\":\"fake\",\"State\":\"running\",\"Status\":\"Up\",\"Ports\":\"\",\"Labels\":\"com.docker.compose.project.working_dir={dir}\"}}'\n"
            ),
        );
        devbox_runtime::DockerContainers::new(path)
    }
    /// A fake `systemctl` with one user unit file whose working directory is `dir`, next to a
    /// packaged unit and Devbox's own. The real one is never run by a test.
    fn fake_systemctl(home: &std::path::Path, unit_dir: &std::path::Path, dir: &str) -> PathBuf {
        let path = home.join("fake-systemctl");
        let unit_dir = unit_dir.display();
        devbox_test_support::write_executable(
            &path,
            &format!(
                r#"#!/bin/sh
case "$*" in
  '--user list-units --type=service,timer --all --no-pager --output=json')
    printf '%s' '[{{"unit":"app-web.service"}},{{"unit":"dbus.service"}},{{"unit":"devbox@test-r.service"}}]' ;;
  '--user show --no-pager --property=Id,Description,LoadState,ActiveState,SubState,FragmentPath,WorkingDirectory,NextElapseUSecRealtime,NextElapseUSecMonotonic,Triggers -- app-web.service dbus.service')
    printf '%s\n' 'Id=app-web.service' 'Description=App web server' 'LoadState=loaded' 'ActiveState=active' 'SubState=running' 'FragmentPath={unit_dir}/app-web.service' 'WorkingDirectory={dir}/web' '' 'Id=dbus.service' 'LoadState=loaded' 'FragmentPath=/usr/lib/systemd/user/dbus.service' ;;
  *) exit 9 ;;
esac
"#
            ),
        );
        path
    }
    #[tokio::test]
    async fn user_units_are_listed_read_only_with_the_project_of_their_working_directory() {
        let temp = tempfile::tempdir().expect("owned fixture");
        let folder = temp.path().join("app");
        std::fs::create_dir(&folder).expect("owned fixture");
        let mut services = crate::build_services_for_test(temp.path());
        let project = services
            .projects
            .add(devbox_projects::AddProject {
                path: folder.to_string_lossy().into_owned(),
            })
            .await
            .expect("owned fixture");
        let unit_dir = services.paths.xdg_config_home.join("systemd/user");
        let systemctl = fake_systemctl(temp.path(), &unit_dir, &project.path);
        Arc::get_mut(&mut services).expect("owned fixture").observe =
            Arc::new(devbox_observe::ObserveService::default().with_systemctl(systemctl));
        let listed = super::units(services.clone()).await.expect("listing");
        assert!(listed.available && listed.reason.is_none() && !listed.truncated);
        assert_eq!(listed.items.len(), 1, "only the user's own unit file");
        assert_eq!(listed.items[0].name, "app-web.service");
        assert_eq!(
            serde_json::to_value(&listed).expect("serialize listing")["projectsUnavailable"],
            false
        );
        assert_eq!(
            listed.items[0].project_id.as_deref(),
            Some(project.id.as_str())
        );
        // Without a readable projects table the units are still listed.
        services
            .db
            .write(|tx| tx.execute("ALTER TABLE projects_projects RENAME TO gone", []))
            .await
            .expect("owned fixture");
        let listed = super::units(services.clone()).await.expect("listing");
        assert_eq!(listed.items.len(), 1);
        assert_eq!(listed.items[0].project_id, None);
        assert_eq!(
            serde_json::to_value(&listed).expect("serialize listing")["projectsUnavailable"],
            true
        );
        // No systemctl: a typed reason, not an error.
        Arc::get_mut(&mut services).expect("owned fixture").observe = Arc::new(
            devbox_observe::ObserveService::default().with_systemctl(temp.path().join("missing")),
        );
        let listed = super::units(services).await.expect("typed");
        assert!(!listed.available && listed.items.is_empty());
        assert_eq!(
            listed.reason,
            Some(devbox_observe::UnitsUnavailableReason::CliMissing)
        );
    }
    #[tokio::test]
    async fn containers_are_listed_without_attribution_when_projects_cannot_be_read() {
        let temp = tempfile::tempdir().expect("owned fixture");
        let folder = temp.path().join("app");
        std::fs::create_dir(&folder).expect("owned fixture");
        let mut services = crate::build_services_for_test(temp.path());
        let project = services
            .projects
            .add(devbox_projects::AddProject {
                path: folder.to_string_lossy().into_owned(),
            })
            .await
            .expect("owned fixture");
        Arc::get_mut(&mut services)
            .expect("owned fixture")
            .containers = fake_docker(temp.path(), &project.path);
        let list = || super::containers(services.clone(), Default::default());
        let listed = list().await.expect("listing with projects");
        assert_eq!(
            serde_json::to_value(&listed).expect("serialize listing")["projectsUnavailable"],
            false
        );
        assert_eq!(
            listed.items[0].project_id.as_deref(),
            Some(project.id.as_str())
        );
        // The projects read now fails; the Docker listing itself is unaffected.
        services
            .db
            .write(|tx| tx.execute("ALTER TABLE projects_projects RENAME TO gone", []))
            .await
            .expect("owned fixture");
        assert!(
            services
                .projects
                .list(devbox_projects::ListProjects {})
                .await
                .is_err()
        );
        let ports = super::port_list(
            services.clone(),
            devbox_observe::PortListQuery {
                containers: devbox_observe::ContainerFreshness::Now,
            },
        )
        .await
        .expect("ports are listed without the projects");
        assert!(ports.projects_unavailable);
        assert!(matches!(
            super::processes(services.clone(), Default::default()).await,
            Err(devbox_protocol::Fail::Internal(_))
        ));
        let listed = list().await.expect("the listing survives the failed read");
        assert!(listed.available && listed.reason.is_none());
        assert_eq!(listed.items.len(), 1);
        assert_eq!(listed.items[0].name, "app-web-1");
        assert_eq!(listed.items[0].project_id, None);
        assert_eq!(
            serde_json::to_value(&listed).expect("serialize listing")["projectsUnavailable"],
            true
        );
    }
}
#[cfg(test)]
#[path = "observe_port_tests.rs"]
mod port_tests;
