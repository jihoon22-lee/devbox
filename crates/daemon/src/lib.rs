mod agent_test;
mod app_only;
mod check_routes;
mod connections;
mod debug;
mod dedupe;
mod distro;
pub mod doctor;
pub mod env_file;
mod exe;
mod folders;
mod hostname;
mod insert_note;
mod knowledge;
mod knowledge_routes;
mod launch;
mod locations;
mod logs;
mod lsp;
pub mod observe;
mod older_client;
pub mod outbox;
#[cfg(test)]
mod personal_log_tests;
mod problems;
mod quote;
mod response_note;
pub mod routes;
mod secret_routes;
mod semantic;
pub mod server;
mod socket;
mod source_deps;
mod source_external;
mod source_git;
mod source_routes;
mod startup;
pub mod state;
pub mod streams;
mod summary;
mod summary_sources;
mod support_bundle;
mod system;
mod task_resources;
#[cfg(test)]
mod test_repo;
mod tools_routes;
mod trust;
#[cfg(test)]
mod upgrade_tests;
mod vault_real;
mod windows_broker;
pub mod windows_observation;
mod windows_observe;
mod windows_routes;
mod work_routes;
mod workflows;
mod workspaces;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

use devbox_core::{Db, Hub, Paths, log};
use state::Services;
use std::sync::Arc;
use std::time::Instant;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Ordered migrations for the daemon's main database. Callers reopening
/// a daemon database, including integration fixtures, need every domain.
pub fn migrations() -> Vec<devbox_core::Migration> {
    [
        devbox_projects::MIGRATIONS,
        devbox_terminal::MIGRATIONS,
        devbox_agents::MIGRATIONS,
        devbox_runtime::MIGRATIONS,
        devbox_workflows::MIGRATIONS,
        devbox_secrets::MIGRATIONS,
        devbox_api::MIGRATIONS,
        devbox_webhooks::MIGRATIONS,
        devbox_search::MIGRATIONS,
        devbox_activity::MIGRATIONS,
    ]
    .concat()
}

#[cfg(test)]
async fn delegation_stores() -> (
    devbox_agents::service::Mask,
    devbox_agents::service::Mask,
    tempfile::TempDir,
) {
    let home = tempfile::tempdir().expect("test home");
    let services = build_services_for_test(home.path());
    let store = devbox_secrets::SecretsService::with_key(
        services.db.clone(),
        services.paths.clone(),
        devbox_secrets::crypto::Key::random(),
    )
    .await
    .expect("unlocked store");
    store
        .set(devbox_secrets::SetSecret {
            name: "DELEGATE_TEST".into(),
            value: "stored-sparrow".into(),
        })
        .await
        .expect("save secret");
    (
        delegate_mask(Arc::new(store)),
        delegate_mask(services.secrets.clone()),
        home,
    )
}

#[cfg(test)]
#[tokio::test]
async fn delegation_masks_nothing_and_withholds_the_answer_when_locked() {
    let (_unlocked, locked, _home) = delegation_stores().await;
    assert!(locked("before stored-sparrow after".into()).await.is_none());
}

#[cfg(test)]
#[tokio::test]
async fn delegation_masks_an_answer_only_with_an_unlocked_store() {
    let (unlocked, _locked, _home) = delegation_stores().await;
    assert!(unlocked("stored-\0sparrow".into()).await.is_none());
    let masked = unlocked("before stored-sparrow after".into()).await;
    assert_eq!(masked.as_deref(), Some("before [REDACTED] after"));
}

pub fn build_services(paths: Paths) -> anyhow::Result<Arc<Services>> {
    build_services_with_runtime(paths, system::Runtime::new(false))
}

fn delegate_mask(secrets: Arc<devbox_secrets::SecretsService>) -> devbox_agents::service::Mask {
    Arc::new(move |text| {
        let secrets = secrets.clone();
        Box::pin(async move {
            // Control sequences can hide a stored value from the matcher.
            if text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
            {
                return None;
            }
            secrets
                .mask_known(&text)
                .await
                .ok()
                .map(|masked| masked.text)
        })
    })
}

fn build_services_with_runtime(
    paths: Paths,
    runtime: system::Runtime,
) -> anyhow::Result<Arc<Services>> {
    paths.ensure_dirs()?;
    // A setting that does not load turns off only its feature, reported by `system.info`.
    let mut load = devbox_core::config::load_lenient(&paths);
    let notes = load.section("notes", |table| {
        devbox_notes::NotesSettings::from_table(table, &paths.home)
    });
    let search = load.section("search", devbox_search::SearchSettings::from_table);
    let activity = load
        .section("activity", |table| {
            devbox_activity::ActivitySettings::try_from_table(table)
                .map_err(|error| error.message().to_owned())
        })
        .unwrap_or_else(devbox_activity::ActivitySettings::unreadable);
    let local = paths.config_dir.join("config.local.toml");
    let activity_rules = startup::activity_rules(&load, &activity, &local);
    // One that was not read must not end anything.
    let conversations = load
        .section(
            "conversations",
            devbox_agents::ConversationSettings::from_table,
        )
        .unwrap_or(devbox_agents::ConversationSettings {
            idle_stop_minutes: 0,
        });
    let test_tools = paths.instance.is_test() || paths.instance.as_str() == "accept";
    let (profiles, invalid_profiles) =
        devbox_agents::profile::configured_lenient(&load.config.agents, test_tools);
    load.problems.extend(invalid_profiles);
    let windows_invalid = load
        .disabled
        .windows
        .then(|| startup::windows_reason(&load.problems, &local));
    let devbox_core::config::ConfigLoad {
        config,
        disabled,
        problems,
        ..
    } = load;
    let db = Db::open(
        &paths.db_path,
        &paths.backups_dir,
        crate::VERSION,
        &migrations(),
    )?;
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(devbox_projects::ProjectsService::new(
        db.clone(),
        hub.clone(),
        paths.home.clone(),
        config.projects.roots.clone(),
    ));
    let terminal = Arc::new(devbox_terminal::TerminalService::new(
        db.clone(),
        hub.clone(),
        paths.clone(),
        projects.clone(),
        config.terminal,
    ));
    // Debug builds of test instances may pin the path hooks run, so a daemon test can
    // change it across restarts the way an update does.
    let executable = match std::env::var_os("DEVBOX_TEST_BIN") {
        Some(path) if cfg!(debug_assertions) && paths.instance.is_test() => path.into(),
        _ => exe::stable_devbox_path(&std::env::current_exe()?),
    };
    let devbox_bin = executable
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("executable path is not UTF-8"))?
        .to_owned();
    let use_scope = std::env::var_os("DEVBOX_NO_SCOPE").is_none();
    let secrets = Arc::new(devbox_secrets::SecretsService::new(
        db.clone(),
        paths.clone(),
    ));
    let agents = Arc::new(devbox_agents::AgentsService::new(
        db.clone(),
        hub.clone(),
        paths.clone(),
        projects.clone(),
        terminal.clone(),
        profiles,
        devbox_agents::AgentRuntime {
            mask: delegate_mask(secrets.clone()),
            devbox_bin,
            use_scope,
            cleanup_after_close: config.agents.cleanup_after_close.unwrap_or(true),
            shell: Arc::new(devbox_agents::command_path::InteractiveShell),
            // The environment check refreshes this same cache, so the next start uses its look.
            lookups: devbox_agents::command_path::LookupCache::shared(),
            conversations,
        },
    ));
    let windows = Arc::new(windows_broker::WindowsBroker::default());
    let mut execution = devbox_runtime::ExecutionConfig::new(paths.clone());
    windows_observe::configure(&mut execution, windows.clone(), runtime.shutdown.clone());
    execution.readiness = observe::readiness();
    execution.windows_root = config.windows.root.clone();
    execution.windows_config_invalid = windows_invalid;
    execution.slice = std::env::var("DEVBOX_TEST_SLICE").ok().filter(|slice| {
        paths.instance.is_test() && slice.starts_with("devbox-test-") && slice.ends_with(".slice")
    });
    let worktree_agents = agents.clone();
    execution.worktree = Some(Arc::new(move |project_id, agent_id| {
        let agents = worktree_agents.clone();
        Box::pin(async move {
            agents
                .run_worktree(&project_id, &agent_id)
                .await
                .map(|(path, port)| devbox_runtime::WorktreeLocation { path, port })
                .map_err(|_| {
                    devbox_protocol::Fail::Domain(devbox_runtime::RuntimeError::DefInvalid {
                        id: agent_id,
                        reason: "agent worktree is unavailable or does not belong to this project"
                            .into(),
                    })
                })
        })
    }));
    let (index, (knowledge, api)) = devbox_core::IndexDb::open_with_domains(
        &paths.index_db_path,
        |index| -> anyhow::Result<_> {
            let knowledge = knowledge::build(
                &paths,
                (
                    notes.clone(),
                    search.clone().unwrap_or_default(),
                    config.pc.name.clone(),
                ),
                &db,
                index,
                &hub,
                &projects,
            )?;
            // API starts its background writer immediately, so construct it last.
            let api = Arc::new(devbox_api::ApiService::new(
                db.clone(),
                index.clone(),
                paths.clone(),
                projects.clone(),
                secrets.clone(),
            )?);
            Ok((knowledge, api))
        },
    )?;
    if let Some(settings) = notes.as_ref() {
        let vault = settings.vault.clone();
        agents.use_pin_index(index.clone(), move || {
            devbox_documents::vault_identity(&vault)
        });
    }
    let webhooks = Arc::new(devbox_webhooks::WebhooksService::new(
        db.clone(),
        hub.clone(),
        paths.data_dir.join("webhooks"),
    ));
    let api_collections = Arc::new(devbox_api::CollectionsService::new(
        db.clone(),
        hub.clone(),
        paths.clone(),
        projects.clone(),
    ));
    let runs = Arc::new(
        devbox_runtime::RuntimeService::new(db.clone(), hub.clone(), projects.clone())
            .with_execution(execution)
            .with_secrets(secrets.clone()),
    );
    let activity = knowledge::activity(&paths, activity, &db, &hub, &projects);
    let folders = devbox_folders::FoldersService::new(paths.private_dirs());
    let git = source_git::service(&hub);
    let deps = source_deps::service(&hub);
    let doctor = Arc::new(doctor::gate::DoctorGate::for_daemon(
        &paths,
        terminal.tmux(),
        &runtime,
    ));
    let connections = Arc::new(devbox_api::connections::Connections::new(
        db.clone(),
        hub.clone(),
        secrets.clone(),
        secret_routes::mask_plain,
    ));
    Ok(Arc::new(Services {
        workflows: workflows::Coordinator::new(db.clone(), hub.clone()),
        connections,
        windows,
        doctor,
        startup: startup::Startup::new(disabled, problems, activity_rules),
        observe_warnings: observe::WarnDedupe::default(),
        version: crate::VERSION,
        daemon_id: uuid::Uuid::new_v4().simple().to_string(),
        started: Instant::now(),
        started_ms: now_ms(),
        paths,
        db,
        hub,
        projects,
        terminal,
        agents,
        runs,
        secrets,
        index,
        api,
        api_collections,
        webhooks,
        containers: devbox_runtime::DockerContainers::default(),
        folders,
        observe: Arc::new(devbox_observe::ObserveService::default()),
        lsp: Arc::new(devbox_lsp::LspService::default()),
        git,
        deps,
        documents: knowledge.documents,
        notes: knowledge.notes,
        vault_real: Default::default(),
        search: knowledge.search,
        activity,
    }))
}

#[cfg(test)]
pub fn build_services_for_test(home: &std::path::Path) -> Arc<Services> {
    struct E(String);
    impl devbox_core::Env for E {
        fn var(&self, k: &str) -> Option<String> {
            (k == "HOME").then(|| self.0.clone())
        }
        fn uid(&self) -> u32 {
            1000
        }
    }
    let paths = Paths::resolve(
        devbox_core::Instance::parse("test-r").expect("parse fixture instance"),
        &E(home.display().to_string()),
    )
    .expect("parse fixture instance");
    build_services(paths).expect("build fixture services")
}

pub async fn run(paths: Paths, foreground: bool) -> anyhow::Result<()> {
    let _lease = socket::database_lease(&paths.data_dir)?;
    let socket = socket::Socket::acquire(&paths.socket)?;
    paths.ensure_dirs()?;
    let _guard = log::init_logging(&paths, foreground)?;
    log::install_panic_hook(&paths, crate::VERSION);
    let runtime = system::Runtime::new(!foreground);
    let shutdown = runtime.shutdown.clone();
    let services = build_services_with_runtime(paths.clone(), runtime.clone())?;
    let connections = services.connections.clone();
    tokio::spawn(async move {
        if connections.recover().await.is_err() {
            tracing::warn!("external receipts require reconciliation");
        }
    });
    // Before the notes write their own index: this waits its turn behind them. It is filled in the
    // background, and without it only the search for past tasks fails.
    if let Err(error) = services.agents.start_history(services.index.clone()) {
        tracing::warn!(?error, "past tasks cannot be searched");
    }
    services.agents.start_upkeep();
    // A tmux server that outlived an update never re-reads tmux.conf, so Shift+Enter would stay
    // Enter in its sessions. Give it the key options once, off the startup path: no server is
    // fine, and nothing here may delay or fail the start.
    let tmux = services.terminal.tmux().clone();
    tokio::spawn(async move {
        if let Err(error) = tmux.apply_extended_keys().await {
            tracing::warn!(%error, "tmux extended keys were not applied to the running server");
        }
    });
    // Notes first: it creates a missing vault before documents starts watching it. Notes
    // whose settings did not load never start, so no default vault is created.
    let _notes_startup = (!services.startup.disabled.notes).then(|| services.notes.start());
    let _documents_startup = services.documents.start();
    let _activity_writer = services.activity.start();
    let activity = services.activity.clone();
    let lsp = services.lsp.clone();
    socket::notify_ready()?;
    tracing::info!(instance = paths.instance.as_str(), "daemon ready");
    let s2 = shutdown.clone();
    tokio::spawn(async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("sigterm");
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
        s2.cancel();
    });
    let git = services.git.clone();
    let served = server::serve(socket.listener, services, shutdown).await;
    lsp.shutdown().await;
    git.shutdown().await;
    activity.shutdown().await;
    served?;
    tracing::info!("daemon stopped");
    if runtime.restart_requested() {
        anyhow::bail!("intentional daemon restart after environment refresh");
    }
    Ok(())
}

#[cfg(test)]
mod quote_tests;

#[cfg(test)]
mod insert_note_tests;

#[cfg(test)]
mod response_note_tests;

#[cfg(test)]
mod support_bundle_tests;
