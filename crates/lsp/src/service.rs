use crate::actor::{Command, Handle};
use crate::adapters::{DocumentAccess, InstallAdapter, RestartSink};
use crate::*;
use std::{
    collections::HashMap,
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};
use tokio::sync::{Mutex, oneshot};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
type R<T> = Result<T, devbox_protocol::Fail<LspError>>;
pub enum DiagnosticEvent {
    Generation {
        generation: u64,
        active: bool,
    },
    Publish {
        generation: u64,
        diagnostics: diagnostics::Diagnostics,
    },
}
pub type DiagnosticSink = Arc<dyn Fn(DiagnosticEvent) -> Result<(), LspError> + Send + Sync>;
#[derive(Clone)]
pub struct ProjectContext {
    pub project_id: String,
    pub root: PathBuf,
    pub access: DocumentAccess,
    pub capture: crate::adapters::CaptureAccess,
    pub diagnostics: DiagnosticSink,
    pub restarted: RestartSink,
}
pub struct LspService {
    path: OsString,
    specs: Vec<servers::ServerSpec>,
    handles: Mutex<HashMap<(String, Language), Handle>>,
    generations: Arc<AtomicU64>,
    stop: CancellationToken,
    tasks: TaskTracker,
}
impl Default for LspService {
    fn default() -> Self {
        Self::with_specs(
            std::env::var_os("PATH").unwrap_or_default(),
            servers::catalog(),
        )
    }
}
impl Drop for LspService {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
impl LspService {
    pub fn with_specs(path: OsString, specs: Vec<servers::ServerSpec>) -> Self {
        Self {
            path,
            specs,
            handles: Mutex::default(),
            generations: Arc::default(),
            stop: CancellationToken::new(),
            tasks: TaskTracker::new(),
        }
    }
    async fn handle(&self, p: &OpenLsp, project: ProjectContext) -> R<Handle> {
        if self.stop.is_cancelled() {
            return Err(LspError::Failed.into());
        }
        if p.project_id != project.project_id || p.project_id.is_empty() || p.project_id.len() > 128
        {
            return Err(LspError::InvalidInput.into());
        }
        let root = tokio::fs::canonicalize(&project.root)
            .await
            .map_err(|_| LspError::OutsideProject)?;
        if root != project.root || !root.is_dir() || crate::uri::file_uri(&root).is_none() {
            return Err(LspError::OutsideProject.into());
        }
        let (spec, executable) = servers::detect_in(&self.specs, p.language, Some(&self.path))
            .ok_or(LspError::InvalidInput)?;
        let executable = executable.ok_or(LspError::MissingServer)?;
        let key = (p.project_id.clone(), p.language);
        for _ in 0..8 {
            let stale = {
                let mut handles = self.handles.lock().await;
                if self.stop.is_cancelled() {
                    return Err(LspError::Failed.into());
                }
                handles.retain(|_, handle| !handle.done.is_cancelled());
                if let Some(handle) = handles.get(&key) {
                    if handle.root == root {
                        return Ok(handle.clone());
                    }
                    handles.remove(&key)
                } else if handles.len() >= 64 {
                    let idle_key = handles
                        .iter()
                        .find(|(_, handle)| {
                            let status = handle.status.lock().expect("status");
                            status.clients == 0 && status.state == ServerState::IdleStopped
                        })
                        .map(|(k, _)| k.clone());
                    match idle_key {
                        Some(evict) => handles.remove(&evict),
                        None => return Err(LspError::LimitExceeded.into()),
                    }
                } else {
                    let handle = crate::actor::spawn(
                        project,
                        spec,
                        executable,
                        self.generations.clone(),
                        self.stop.child_token(),
                        &self.tasks,
                    );
                    handles.insert(key, handle.clone());
                    return Ok(handle);
                }
            };
            if let Some(old) = stale {
                old.stop.cancel();
                tokio::time::timeout(Duration::from_secs(5), old.done.cancelled())
                    .await
                    .map_err(|_| LspError::Failed)?;
            }
        }
        Err(LspError::Failed.into())
    }
    pub async fn open(
        &self,
        ctx: devbox_protocol::Ctx,
        p: OpenLsp,
        project: ProjectContext,
    ) -> R<devbox_protocol::StreamOpened> {
        let ends = ctx.open_stream().map_err(|_| LspError::StreamUnavailable)?;
        let id = ends.id;
        let tx = ends.tx.clone();
        let handle = match self.handle(&p, project).await {
            Ok(handle) => handle,
            Err(error) => {
                let _ = tokio::time::timeout(Duration::from_millis(250), tx.finish()).await;
                return Err(error);
            }
        };
        let (reply, response) = oneshot::channel();
        if handle
            .commands
            .try_send(Command::Attach { ends, reply })
            .is_err()
        {
            let _ = tokio::time::timeout(Duration::from_millis(250), tx.finish()).await;
            return Err(LspError::LimitExceeded.into());
        }
        let result = tokio::time::timeout(Duration::from_secs(5), response).await;
        match result {
            Ok(Ok(Ok(()))) => Ok(devbox_protocol::StreamOpened { stream_id: id }),
            Ok(Ok(Err(e))) => Err(e.into()),
            _ => {
                let _ = tokio::time::timeout(Duration::from_millis(250), tx.finish()).await;
                Err(LspError::Failed.into())
            }
        }
    }
    pub fn selected(&self, language: Language) -> Option<servers::ServerSpec> {
        servers::detect_in(&self.specs, language, Some(&self.path)).map(|(spec, _)| spec)
    }
    pub(crate) fn semantic_engine(
        &self,
        language: Language,
    ) -> Option<(servers::ServerSpec, PathBuf, CancellationToken)> {
        let (spec, executable) = servers::detect_in(&self.specs, language, Some(&self.path))?;
        Some((spec, executable?, self.stop.child_token()))
    }
    pub async fn servers(&self, project: &str) -> ServersResult {
        let handles = self.handles.lock().await;
        let mut pids = vec![std::process::id()];
        for handle in handles.values() {
            if let Some(pid) = handle.status.lock().expect("status").pid {
                pids.push(pid);
            }
        }
        let mut items = Vec::new();
        for language in self.specs.iter().map(|s| s.language) {
            if items.iter().any(|s: &ServerInfo| s.language == language) {
                continue;
            }
            if let Some(handle) = handles.get(&(project.into(), language)) {
                items.push(handle.status.lock().expect("status").clone());
            } else if let Some((spec, path)) =
                servers::detect_in(&self.specs, language, Some(&self.path))
            {
                items.push(ServerInfo {
                    language,
                    command: spec.command,
                    args: spec.args,
                    install: spec.install,
                    state: if path.is_some() {
                        ServerState::IdleStopped
                    } else {
                        ServerState::Missing
                    },
                    generation: 0,
                    pid: None,
                    memory_bytes: None,
                    clients: 0,
                });
            }
        }
        drop(handles);
        for item in &mut items {
            if let Some(pid) = item.pid {
                item.memory_bytes = crate::usage::memory(pid).await;
            }
        }
        ServersResult {
            items,
            inotify: crate::usage::inotify(&pids).await,
        }
    }
    pub async fn restart(&self, p: OpenLsp, project: ProjectContext) -> R<u64> {
        let handle = self.handle(&p, project).await?;
        let (reply, response) = oneshot::channel();
        handle
            .commands
            .try_send(Command::Restart { reply })
            .map_err(|_| LspError::LimitExceeded)?;
        tokio::time::timeout(Duration::from_secs(5), response)
            .await
            .map_err(|_| LspError::Failed)?
            .map_err(|_| LspError::Failed)??;
        Ok(handle.status.lock().expect("status").generation)
    }
    /// Only the explicit install RPC calls this adapter, with the same fixed command shown by servers.
    pub async fn install(&self, p: InstallLsp, terminal: InstallAdapter) -> R<Installed> {
        let command = {
            let handles = self.handles.lock().await;
            if let Some(handle) = handles.get(&(p.project_id.clone(), p.language)) {
                handle.status.lock().expect("status").install.clone()
            } else {
                servers::detect_in(&self.specs, p.language, Some(&self.path))
                    .ok_or(LspError::InvalidInput)?
                    .0
                    .install
            }
        }
        .ok_or(LspError::InstallUnavailable)?;
        if p.expected_command != command {
            return Err(LspError::InvalidInput.into());
        }
        let terminal_id = terminal(p.project_id, command).await?;
        Ok(Installed { terminal_id })
    }
    pub async fn shutdown(&self) {
        self.stop.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn install_only_forwards_the_displayed_fixed_command_to_explicit_terminal_adapter() {
        let service =
            LspService::with_specs("/nonexistent-owned-fixture".into(), servers::catalog());
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = calls.clone();
        let adapter: InstallAdapter = Arc::new(move |project, command| {
            captured.lock().expect("calls").push((project, command));
            Box::pin(async { Ok("fixture-terminal".into()) })
        });
        let status = service.servers("p").await;
        let displayed = status
            .items
            .iter()
            .find(|s| s.language == Language::Rust)
            .expect("rust")
            .install
            .clone()
            .expect("command");
        assert!(calls.lock().expect("calls").is_empty());
        let result = service
            .install(
                InstallLsp {
                    project_id: "p".into(),
                    language: Language::Rust,
                    expected_command: displayed.clone(),
                },
                adapter.clone(),
            )
            .await
            .expect("explicit install adapter");
        assert!(
            service
                .install(
                    InstallLsp {
                        project_id: "p".into(),
                        language: Language::Rust,
                        expected_command: "not the displayed command".into()
                    },
                    adapter
                )
                .await
                .is_err()
        );
        assert_eq!(result.terminal_id, "fixture-terminal");
        assert_eq!(*calls.lock().expect("calls"), vec![("p".into(), displayed)]);
        assert!(
            service
                .servers("p")
                .await
                .items
                .iter()
                .all(|s| s.pid.is_none())
        );
        service.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn handle_drops_lock_across_teardown_and_evicts_idle_stopped_actors() {
        let dir = tempfile::tempdir().expect("owned dir");
        let root = tokio::fs::canonicalize(dir.path())
            .await
            .expect("canonical");
        let spec = servers::ServerSpec {
            language: Language::Rust,
            command: "true".into(),
            args: vec![],
            install: None,
        };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let service = Arc::new(LspService::with_specs(path, vec![spec]));
        let mk_handle = |p: &PathBuf, state: ServerState| {
            let (commands, _rx) = tokio::sync::mpsc::channel(1);
            Handle {
                root: p.clone(),
                commands,
                status: Arc::new(std::sync::Mutex::new(ServerInfo {
                    language: Language::Rust,
                    command: "true".into(),
                    args: vec![],
                    install: None,
                    state,
                    generation: 0,
                    pid: None,
                    memory_bytes: None,
                    clients: 0,
                })),
                stop: CancellationToken::new(),
                done: CancellationToken::new(),
            }
        };
        // Fill 64 handles: 63 Ready + 1 IdleStopped.
        let mut idle_done = None;
        let mut idle_stop = None;
        {
            let mut map = service.handles.lock().await;
            for i in 0..64 {
                let state = if i == 0 {
                    ServerState::IdleStopped
                } else {
                    ServerState::Ready
                };
                let h = mk_handle(&root, state);
                if i == 0 {
                    idle_stop = Some(h.stop.clone());
                    idle_done = Some(h.done.clone());
                }
                map.insert((format!("p{i}"), Language::Rust), h);
            }
        }
        let project = ProjectContext {
            project_id: "p64".into(),
            root: root.clone(),
            access: Arc::new(|_, _| Box::pin(async { Err(LspError::OutsideProject) })),
            capture: Arc::new(|_, _| Box::pin(async { Err(LspError::OutsideProject) })),
            diagnostics: Arc::new(|_| Ok(())),
            restarted: Arc::new(|_| {}),
        };
        let svc = service.clone();
        let opener = tokio::spawn(async move {
            svc.handle(
                &OpenLsp {
                    project_id: "p64".into(),
                    language: Language::Rust,
                },
                project,
            )
            .await
        });
        // Wait for handle() to cancel the evicted idle actor, then verify `servers()` is NOT blocked.
        let stop = idle_stop.expect("idle stop");
        tokio::time::timeout(Duration::from_secs(2), stop.cancelled())
            .await
            .expect("eviction cancels idle actor");
        tokio::time::timeout(Duration::from_secs(1), service.servers("p1"))
            .await
            .expect("handles lock must be dropped during async teardown");
        // Finish teardown and ensure new handle is created cleanly.
        idle_done.expect("idle done").cancel();
        let created = opener
            .await
            .expect("join")
            .expect("new handle after eviction");
        assert_eq!(created.root, root);
        service.shutdown().await;
    }
}
