use devbox_core::{Db, Hub, Paths};
use devbox_projects::ProjectsService;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long `system.info` waits for the disk of the vault: new terminals and the startup
/// check wait for it.
const VAULT_REAL_WAIT: Duration = Duration::from_secs(1);

pub struct Services {
    pub(super) windows: Arc<super::windows_broker::WindowsBroker>,
    pub(super) doctor: Arc<super::doctor::gate::DoctorGate>,
    pub(super) startup: super::startup::Startup,
    pub(super) observe_warnings: super::observe::WarnDedupe,
    pub version: &'static str,
    pub daemon_id: String,
    pub paths: Paths,
    pub started: Instant,
    pub started_ms: i64,
    pub db: Db,
    pub hub: Arc<Hub>,
    pub projects: Arc<ProjectsService>,
    pub terminal: Arc<devbox_terminal::TerminalService>,
    pub agents: Arc<devbox_agents::AgentsService>,
    pub folders: Arc<devbox_folders::FoldersService>,
    pub observe: Arc<devbox_observe::ObserveService>,
    pub git: Arc<devbox_git::service::GitService>,
    pub deps: Arc<devbox_deps::service::DepsService>,
    pub lsp: Arc<devbox_lsp::LspService>,
    pub containers: devbox_runtime::DockerContainers,
    pub secrets: Arc<devbox_secrets::SecretsService>,
    pub documents: Arc<devbox_documents::DocumentsService>,
    pub notes: Arc<devbox_notes::NotesService>,
    /// The vault's real folder as last seen, for a disk that does not answer in time.
    pub(super) vault_real: Arc<Mutex<Option<String>>>,
    pub search: Arc<devbox_search::SearchService>,
    pub activity: Arc<devbox_activity::ActivityService>,
    pub runs: Arc<devbox_runtime::RuntimeService>,
    pub index: devbox_core::IndexDb,
    pub webhooks: Arc<devbox_webhooks::WebhooksService>,
    pub api: Arc<devbox_api::ApiService>,
    pub api_collections: Arc<devbox_api::CollectionsService>,
}

impl Services {
    /// The notes vault, or `None` while notes are off because `[notes]` did not load: the
    /// default vault never stands in for it (log roots, support bundles).
    pub(super) fn notes_vault(&self) -> Option<&std::path::Path> {
        (!self.startup.disabled.notes).then(|| self.notes.vault())
    }

    /// [`Self::notes_vault`] with symbolic links followed; `None` when it is not found.
    pub(super) async fn notes_vault_real(&self) -> Option<String> {
        let vault = self.notes_vault()?.to_path_buf();
        let seen = self.vault_real.clone();
        let stall = test_stall(&self.paths);
        let look = tokio::task::spawn_blocking(move || {
            while stall.as_deref().is_some_and(Path::exists) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let real = std::fs::canonicalize(vault).ok();
            let real = real.map(|path| path.display().to_string());
            // Kept here, so a look that outlasts the wait is still remembered.
            seen.lock().expect("vault").clone_from(&real);
            real
        });
        match tokio::time::timeout(VAULT_REAL_WAIT, look).await {
            Ok(real) => real.ok().flatten(),
            Err(_) => self.vault_real.lock().expect("vault").clone(),
        }
    }
}

/// Debug builds of test instances may keep that look from answering while the file named
/// by `DEVBOX_TEST_VAULT_REAL_STALL` exists (daemon integration tests).
fn test_stall(paths: &Paths) -> Option<PathBuf> {
    if !cfg!(debug_assertions) || !paths.instance.is_test() {
        return None;
    }
    std::env::var_os("DEVBOX_TEST_VAULT_REAL_STALL").map(PathBuf::from)
}
