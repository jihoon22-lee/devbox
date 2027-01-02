//! Resolve source, consent and every input before creating the first execution resource.
use crate::{owner::required, service::project_error, *};
use devbox_projects::trust::LaunchSnapshot;
use devbox_protocol::{Fail, Internal};
use std::path::{Path, PathBuf};

pub struct PreparedGraph {
    pub(crate) sources: std::collections::BTreeMap<String, String>,
    pub(crate) origin: crate::evidence_model::RunOrigin,
    pub(crate) workflow_request: Option<crate::execution::workflow::Admission>,
    pub(crate) workflow_branches: std::collections::BTreeMap<String, Option<(String, String)>>,
    pub(crate) previous: Option<crate::evidence_model::RecheckRun>,
    pub(crate) folder_ids: crate::folder_identity::FolderIds,
    pub(crate) agent_test: bool,
    pub(crate) owner: RunOwner,
    pub(crate) schedule: Option<crate::schedule_model::ScheduleClaim>,
    pub(crate) worktree: Option<String>,
    pub(crate) nodes: Vec<RunDef>,
    pub(crate) windows: std::collections::HashMap<String, crate::windows::PreparedCopy>,
    pub(crate) automatic_ports: std::collections::HashSet<String>,
}
impl PreparedGraph {
    pub fn ids(&self) -> Vec<&str> {
        self.nodes.iter().map(RunDef::id).collect()
    }
}
/// What a start asks for once its owner is known. `StartRun` stays on the wire.
pub(crate) struct StartTarget {
    pub owner: RunOwner,
    pub id: String,
    pub worktree: Option<String>,
}
impl StartTarget {
    fn requested(p: &StartRun) -> Result<Self, RuntimeError> {
        Ok(Self {
            owner: required(p.owner.clone(), p.project_id.clone())?,
            id: p.id.clone(),
            worktree: p.worktree.clone(),
        })
    }

    /// What only a project has: approval, work folders and Windows copies.
    fn project_id(&self) -> Result<&str, RuntimeError> {
        self.owner.project_id().ok_or(RuntimeError::OwnerRequired)
    }
}
#[derive(Debug)]
pub(crate) enum GraphFailure {
    ApprovalRequired(String),
    Other(Fail<RuntimeError>),
}

impl From<Fail<RuntimeError>> for GraphFailure {
    fn from(error: Fail<RuntimeError>) -> Self {
        Self::Other(error)
    }
}

impl From<RuntimeError> for GraphFailure {
    fn from(error: RuntimeError) -> Self {
        Self::Other(error.into())
    }
}

impl RuntimeService {
    pub async fn authorize_run_graph(&self, p: &StartRun) -> R<PreparedGraph> {
        self.authorize_target(&StartTarget::requested(p)?).await
    }

    pub(crate) async fn authorize_target(&self, p: &StartTarget) -> R<PreparedGraph> {
        if p.owner == RunOwner::Personal {
            return self.authorize_personal(p).await;
        }
        let project_id = p.project_id()?;
        self.authorize_graph(p, None)
            .await
            .map_err(|error| match error {
                GraphFailure::ApprovalRequired(_) => RuntimeError::ProjectTrustRequired {
                    id: project_id.into(),
                }
                .into(),
                GraphFailure::Other(error) => error,
            })
    }

    pub(crate) async fn authorize_schedule(
        &self,
        owner: &RunOwner,
        expected: &Definition,
    ) -> Result<PreparedGraph, GraphFailure> {
        let RunDef::Schedule(schedule) = &expected.def else {
            unreachable!()
        };
        let target = StartTarget {
            owner: owner.clone(),
            id: schedule.task.clone(),
            worktree: None,
        };
        self.authorize_graph(&target, Some(expected)).await
    }

    async fn authorize_graph(
        &self,
        p: &StartTarget,
        schedule: Option<&Definition>,
    ) -> Result<PreparedGraph, GraphFailure> {
        let project_id = p.project_id()?;
        let _guard = self.owner_lock(&p.owner).await;
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(project_error)?
            .ok_or_else(|| RuntimeError::ProjectNotFound {
                id: project_id.into(),
            })?;
        let state = self
            .projects
            .run_config_status(project_id)
            .await
            .map_err(project_error)?;
        let (local, _) = self.local(&p.owner).await?;
        let mut merged = merge(state.config.definitions(), local.clone())?;
        let order = order(&merged, &p.id)?;
        if let Some(expected) = schedule
            && !merged.defs.contains(expected)
        {
            return Err(GraphFailure::ApprovalRequired(
                state.approval_stamp.unwrap_or_default(),
            ));
        }
        if schedule.is_some_and(|s| s.source == DefinitionSource::ProjectFile)
            || merged.uses_project_file(&order)
        {
            let check = self
                .projects
                .check_run_snapshot(project_id)
                .await
                .map_err(project_error)?;
            let Some(snapshot) = check.authorized else {
                return Err(GraphFailure::ApprovalRequired(
                    check.approval_stamp.unwrap_or_default(),
                ));
            };
            if snapshot.canonical_path() != project.path {
                return Err(invalid(&p.id, "project path changed").into());
            }
            merged = merge(snapshot.config().run_config().definitions(), local)?;
            if let Some(expected) = schedule
                && !merged.defs.contains(expected)
            {
                return Err(GraphFailure::ApprovalRequired(
                    check.approval_stamp.unwrap_or_default(),
                ));
            }
        }
        prepare(self, p, &project.path, merged, std::slice::from_ref(&p.id))
            .await
            .map_err(GraphFailure::Other)
    }

    /// The launch capability owns the exact approved bytes for all launch resources.
    pub async fn prepare_with_snapshot(
        &self,
        p: &StartRun,
        snapshot: &LaunchSnapshot,
    ) -> R<PreparedGraph> {
        let p = StartTarget::requested(p)?;
        let project_id = p.project_id()?;
        if snapshot.preparation().project_id() != project_id {
            return Err(RuntimeError::ProjectTrustRequired {
                id: project_id.into(),
            }
            .into());
        }
        let _guard = self.owner_lock(&p.owner).await;
        let (local, _) = self.local(&p.owner).await?;
        let merged = merge(snapshot.run_config().definitions(), local)?;
        prepare(
            self,
            &p,
            snapshot.preparation().canonical_path(),
            merged,
            std::slice::from_ref(&p.id),
        )
        .await
    }

    pub async fn prepare_launch_snapshot(
        &self,
        snapshot: &LaunchSnapshot,
    ) -> R<Option<PreparedGraph>> {
        let roots = &snapshot.launch().services;
        let Some(id) = roots.last() else {
            return Ok(None);
        };
        let owner = RunOwner::Project {
            id: snapshot.preparation().project_id().to_owned(),
        };
        let _guard = self.owner_lock(&owner).await;
        let (local, _) = self.local(&owner).await?;
        let merged = merge(snapshot.run_config().definitions(), local)?;
        for id in roots {
            if !merged
                .defs
                .iter()
                .any(|d| d.def.id() == id && matches!(d.def, RunDef::Service(_)))
            {
                return Err(invalid(id, "launch service definition not found").into());
            }
        }
        let p = StartTarget {
            owner,
            id: id.clone(),
            worktree: None,
        };
        prepare(
            self,
            &p,
            snapshot.preparation().canonical_path(),
            merged,
            roots,
        )
        .await
        .map(Some)
    }

    pub async fn start_with_snapshot(&self, p: StartRun, snapshot: &LaunchSnapshot) -> R<Run> {
        let mut prepared = self.prepare_with_snapshot(&p, snapshot).await?;
        prepared.origin = crate::evidence_model::RunOrigin::Launch;
        self.start_prepared_graph(prepared).await
    }
}
fn order(merged: &MergedDefinitions, id: &str) -> R<Vec<String>> {
    if !merged.defs.iter().any(|d| d.def.id() == id) {
        return Err(invalid(id, "definition not found").into());
    }
    Ok(merged.order_for(id))
}
fn invalid(id: &str, reason: &str) -> RuntimeError {
    RuntimeError::DefInvalid {
        id: id.into(),
        reason: reason.into(),
    }
}
pub(crate) async fn canonical_directory(id: &str, path: &Path) -> R<PathBuf> {
    let path = tokio::fs::canonicalize(path)
        .await
        .map_err(|_| invalid(id, "working directory does not exist"))?;
    let text = path
        .to_str()
        .ok_or_else(|| invalid(id, "working directory is not UTF-8"))?;
    let is_dir = tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_dir());
    if text.chars().any(char::is_control) || !is_dir {
        return Err(invalid(id, "invalid working directory").into());
    }
    Ok(path)
}
pub(crate) async fn prepare(
    service: &RuntimeService,
    p: &StartTarget,
    project: &str,
    merged: MergedDefinitions,
    roots: &[String],
) -> R<PreparedGraph> {
    prepare_with_folders(service, p, project, merged, roots, Default::default()).await
}

pub(crate) async fn prepare_with_folders(
    service: &RuntimeService,
    p: &StartTarget,
    project: &str,
    merged: MergedDefinitions,
    roots: &[String],
    mut folder_ids: crate::folder_identity::FolderIds,
) -> R<PreparedGraph> {
    let personal = p.owner == RunOwner::Personal;
    if let Some(execution) = &service.execution {
        if !execution.paths.instance_config_dir.join("env").is_file() {
            return Err(
                invalid(&p.id, "captured instance environment is missing; run setup").into(),
            );
        }
        for (_, path) in devbox_core::systemd::path_environment(&execution.paths) {
            devbox_core::systemd::raw_unit_path(path)
                .map_err(|_| invalid(&p.id, "invalid instance environment path"))?;
        }
    }
    let mut ordered = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in roots {
        for node in order(&merged, id)? {
            if seen.insert(node.clone()) {
                ordered.push(node);
            }
        }
    }
    if personal {
        if folder_ids.is_empty() {
            // A manual service starts by name. Bind its automatic retries to today's folder.
            let restartable: Vec<_> = merged.defs.iter().map(|d| &d.def).filter(|def| {
                matches!(def, RunDef::Service(s) if s.restart != RestartPolicy::No && seen.contains(&s.id))
            }).collect();
            folder_ids = service.folder_ids(restartable.iter().copied()).await;
            for def in restartable {
                let path = crate::personal::stored_folder(def);
                if !folder_ids.contains_key(path) {
                    return Err(crate::folder_identity::changed(def.id(), path).into());
                }
            }
        }
        crate::personal::unchanged_folders(service, &folder_ids, &merged, &ordered).await?;
    }
    let root = canonical_directory(&p.id, Path::new(project)).await?;
    let sources = crate::evidence::sources(&merged, &ordered);
    let mut nodes = Vec::new();
    let mut windows = std::collections::HashMap::new();
    let mut automatic_ports = std::collections::HashSet::new();
    let mut port_guards = Vec::new();
    for id in ordered {
        let mut def = merged
            .defs
            .iter()
            .find(|d| d.def.id() == id)
            .expect("validated graph")
            .def
            .clone();
        validate_definition(&def)?;
        let port_hint = match &def {
            RunDef::Service(d) => {
                // The Windows listener probe must prove the entire set at once.
                // Reject unsupported sets before any dependency is started.
                if d.target == RunTarget::Windows {
                    let mut ports = std::collections::HashSet::new();
                    if d.ports_hint.iter().any(|port| {
                        *port == 0
                            || (ports.insert(*port)
                                && ports.len() > devbox_protocol::windows::MAX_WINDOWS_PROBE_PORTS)
                    }) {
                        return Err(invalid(&id, "invalid Windows ports_hint").into());
                    }
                }
                d.ports_hint.first().copied()
            }
            _ => None,
        };
        if personal {
            crate::personal_env::normalize(&mut def)?;
        }
        let command_secret = def.command().is_some_and(|s| s.contains("{{secret:"));
        let (cwd, worktree, target, env, secrets) = match &mut def {
            RunDef::Task(d) => (&mut d.cwd, &d.worktree, d.target, &mut d.env, &d.secrets),
            RunDef::Service(d) => (&mut d.cwd, &d.worktree, d.target, &mut d.env, &d.secrets),
            RunDef::Schedule(_) => {
                return Err(invalid(&id, "schedules are started by the scheduler").into());
            }
        };

        if command_secret {
            return Err(invalid(
                &id,
                "secret references are only supported in environment values",
            )
            .into());
        }
        if env.contains_key(launch::SAVED_FOLDER_ENV)
            || secrets.iter().any(|key| key == launch::SAVED_FOLDER_ENV)
        {
            return Err(invalid(&id, "DEVBOX_RUN_FOLDER is reserved").into());
        }
        if secrets.iter().any(|name| {
            !devbox_secrets::valid_name(name)
                || [
                    "HOME",
                    "XDG_CONFIG_HOME",
                    "XDG_DATA_HOME",
                    "XDG_STATE_HOME",
                    "XDG_RUNTIME_DIR",
                    "DEVBOX_INSTANCE",
                    "DEVBOX_RUN_ATTEMPT",
                    "DEVBOX_PORT",
                    "INVOCATION_ID",
                    "NOTIFY_SOCKET",
                    "LISTEN_FDS",
                    "LISTEN_PID",
                ]
                .contains(&name.as_str())
        }) {
            return Err(invalid(&id, "invalid secret name").into());
        }
        for (key, value) in env.iter() {
            if key.bytes().enumerate().any(|(n, c)| {
                !(c == b'_' || c.is_ascii_alphabetic() || n > 0 && c.is_ascii_digit())
            }) || [
                "HOME",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "XDG_STATE_HOME",
                "XDG_RUNTIME_DIR",
                "DEVBOX_INSTANCE",
                "DEVBOX_RUN_ATTEMPT",
                "INVOCATION_ID",
                "NOTIFY_SOCKET",
                "LISTEN_FDS",
                "LISTEN_PID",
            ]
            .contains(&key.as_str())
                || value.chars().any(char::is_control)
            {
                return Err(invalid(&id, "invalid or reserved execution environment").into());
            }
        }
        let mut agent_port = None;
        let base = if let Some(worktree) = p
            .worktree
            .as_ref()
            .or(worktree.as_ref())
            .filter(|id| id.as_str() != "main")
        {
            let resolver = service
                .execution()?
                .worktree
                .as_ref()
                .ok_or_else(|| invalid(&id, "agent worktree resolution is unavailable"))?;
            let resolved = resolver(p.project_id()?.to_owned(), worktree.clone()).await?;
            agent_port = Some(resolved.port);
            canonical_directory(&id, Path::new(&resolved.path)).await?
        } else {
            root.clone()
        };
        // A personal folder was resolved above and is used as stored.
        let requested = base.join(cwd.as_deref().unwrap_or("."));
        let selected = if personal {
            requested
        } else {
            canonical_directory(&id, &requested).await?
        };
        *cwd = Some(selected.to_string_lossy().into_owned());
        if target == RunTarget::Windows {
            if let Some(message) = service
                .execution
                .as_ref()
                .and_then(|e| e.windows_config_invalid.clone())
            {
                return Err(RuntimeError::WindowsConfigInvalid { message }.into());
            }
            if service
                .execution
                .as_ref()
                .and_then(|e| e.windows_root.as_deref())
                .is_none()
            {
                return Err(invalid(&id, "config.local.toml windows.root is required").into());
            }
            let effective = p
                .worktree
                .as_ref()
                .or(worktree.as_ref())
                .map(String::as_str)
                .unwrap_or("main");
            let identity = crate::windows_copy::CopyIdentity::new(
                service.execution()?,
                p.project_id()?,
                effective,
                &base,
            )
            .map_err(|_| invalid(&id, "invalid Windows copy identity or path"))?;
            let windows_dir = identity.directory();
            let relative = selected.strip_prefix(&base).map_err(|_| {
                invalid(&id, "Windows working directory must be inside the project")
            })?;
            if !relative.components().all(|part| match part {
                std::path::Component::Normal(name) => {
                    name.to_str().is_some_and(crate::windows::valid_component)
                }
                _ => false,
            }) {
                return Err(invalid(&id, "invalid Windows working directory name").into());
            }
            let cwd = if relative.as_os_str().is_empty() {
                windows_dir.clone()
            } else {
                format!(
                    "{}\\{}",
                    windows_dir,
                    relative.to_string_lossy().replace('/', "\\")
                )
            };
            let target = identity
                .target()
                .map_err(|_| invalid(&id, "invalid Windows copy path"))?;
            windows.insert(
                id.clone(),
                crate::windows::PreparedCopy {
                    review: None,
                    identity,
                    source: base.clone(),
                    target,
                    cwd,
                    relative_cwd: relative.to_path_buf(),
                },
            );
        }

        let explicit = env
            .get("DEVBOX_PORT")
            .map(|v| {
                v.parse::<u16>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| invalid(&id, "DEVBOX_PORT must be 1..65535"))
            })
            .transpose()?;
        if port_hint == Some(0) || matches!((explicit, port_hint), (Some(a), Some(b)) if a != b) {
            return Err(invalid(&id, "DEVBOX_PORT and ports_hint disagree").into());
        }
        let port = if let Some(port) = explicit.or(port_hint).or(agent_port) {
            port
        } else {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .internal("select execution port")?;
            let port = listener
                .local_addr()
                .internal("read selected execution port")?
                .port();
            port_guards.push(listener);
            automatic_ports.insert(id.clone());
            port
        };
        env.insert("DEVBOX_PORT".into(), port.to_string());
        let _secrets = service.secret_payload(&def).await?;
        let child = launch::child_args(&def);
        devbox_core::input::validate_command_argv(child.iter().map(|arg| arg.as_bytes()))
            .map_err(|_| invalid(&id, "complete child argv exceeds the execution input limit"))?;
        nodes.push(def);
    }
    service
        .execution
        .as_ref()
        .map(|e| e.executable.clone())
        .map(Ok)
        .unwrap_or_else(std::env::current_exe)
        .internal("resolve execution binary")?
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| invalid(&p.id, "invalid execution binary path"))?;
    Ok(PreparedGraph {
        sources,
        origin: crate::evidence_model::RunOrigin::Direct,
        workflow_request: None,
        workflow_branches: Default::default(),
        previous: None,
        folder_ids,
        agent_test: false,
        schedule: None,
        owner: p.owner.clone(),
        worktree: p.worktree.clone(),
        nodes,
        windows,
        automatic_ports,
    })
}
