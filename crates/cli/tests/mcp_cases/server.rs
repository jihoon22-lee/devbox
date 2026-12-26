use super::support::{TestDaemon, bounded};
use devbox_cli::daemon;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct Server {
    pub services: Arc<daemon::state::Services>,
    cancel: CancellationToken,
    task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
}
impl Server {
    pub async fn start(d: &TestDaemon, slice: Option<String>) -> Self {
        let mut services = daemon::build_services(d.paths.clone()).expect("fixture result");
        let secrets = Arc::new(
            devbox_secrets::SecretsService::with_key(
                services.db.clone(),
                d.paths.clone(),
                devbox_secrets::crypto::Key::from_bytes([7; 32]),
            )
            .await
            .expect("fixture result"),
        );
        let mut execution = devbox_runtime::ExecutionConfig::new(d.paths.clone());
        execution.executable = env!("CARGO_BIN_EXE_devbox").into();
        execution.slice = slice;
        let runs = Arc::new(
            devbox_runtime::RuntimeService::new(
                services.db.clone(),
                services.hub.clone(),
                services.projects.clone(),
            )
            .with_execution(execution)
            .with_secrets(secrets.clone()),
        );
        let inner = Arc::get_mut(&mut services).expect("fixture value");
        inner.secrets = secrets;
        inner.runs = runs;
        if d.socket.exists() {
            std::fs::remove_file(&d.socket).expect("fixture result");
        }
        let listener = tokio::net::UnixListener::bind(&d.socket).expect("fixture result");
        let cancel = CancellationToken::new();
        let task = tokio::spawn(daemon::server::serve(
            listener,
            services.clone(),
            cancel.clone(),
        ));
        Self {
            services,
            cancel,
            task: Some(task),
        }
    }
    pub async fn seed(&self, d: &TestDaemon, project: &str, id: &str, started: u64, text: &str) {
        let store = devbox_runtime::exit_record::ExitStore::new(&d.paths.data_dir.join("runs"), id)
            .expect("fixture result");
        store.begin("owned").expect("fixture result");
        std::fs::write(
            store.log_path(),
            format!(
                "2026-10-20T01:02:03.004Z\ts\t{}\n{text}",
                devbox_core::run_log::attempt_marker("owned")
            ),
        )
        .expect("fixture result");
        let row=serde_json::json!({"run":{"id":id,"projectId":project,"defId":"fixture","kind":"task","state":"stopped","exit":null,"startedMs":started,"endedMs":started+1,"restarts":0,"unit":"devbox-test-mcp.service","ready":false,"pid":null,"port":null,"attemptId":"owned"},"source_cwd":d.home.path().join("project").display().to_string(),"restart":"no","start_limit":null,"worktree":null,"start_limit_notified":false}).to_string();
        let id = id.to_owned();
        let project = project.to_owned();
        self.services
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,'project:'||?2,?2,?3,?4)",
                    (&id, &project, started, &row),
                )?;
                Ok(())
            })
            .await
            .expect("fixture result");
    }
    pub async fn stop(mut self) {
        self.cancel.cancel();
        bounded(self.task.take().expect("fixture value"))
            .await
            .expect("fixture result")
            .expect("fixture result");
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
pub fn record(text: &str) -> String {
    format!("2026-10-20T01:02:03.004Z\to\t{text}\n")
}

/// The names and their order, letter by letter: the delegation server adds nothing to this one.
#[tokio::test]
async fn the_general_server_lists_what_it_always_did() {
    use super::mcp_support::{Mcp, names};
    use super::support::chat::{Chat, call, profile, start, state};
    use serde_json::json;
    const READ: [&str; 7] = [
        "devbox_projects",
        "devbox_agents",
        "devbox_runs",
        "devbox_logs",
        "devbox_problems",
        "devbox_notes_search",
        "devbox_note_read",
    ];
    let written = [
        &READ[..],
        &["devbox_note_add", "devbox_agent_send", "devbox_run_task"],
    ]
    .concat();
    for (config, wanted) in [("", &READ[..]), ("[mcp]\nwrite=true\n", &written[..])] {
        let mut chat = Chat::new();
        chat.write_script(json!([{"on":"words"}]));
        chat.daemon
            .write_config(&format!("{config}{}", profile("synth", &chat.script)));
        let check = |d: &TestDaemon| {
            let mut mcp = Mcp::start(d);
            let list = mcp.call(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}));
            let names = names(&list);
            assert_eq!(names, wanted);
            for tool in devbox_harness::delegate::TOOLS {
                assert!(!names.iter().any(|name| name == tool.name));
            }
            mcp.finish();
        };
        check(&chat.daemon);
        chat.daemon.launch();
        let app = chat.daemon.client().await;
        let mut request = chat.request("tools");
        request["settings"] = json!({"permission":"wide"});
        // The synthetic profile runs through python3, so its child step is All even in narrow mode.
        request["delegation"] = json!([{
            "name":"worker","profile":"synth","settings":{"permission":"narrow"},
            "place":{"kind":"folder","path":chat.folder},"shared":true,"confirm":true,"step":"all"
        }]);
        let id = start(&app, request).await;
        state(&app, &id, "idle").await;
        assert_eq!(
            call(&app, "agents.children", json!({"id":id})).await["link"],
            "on"
        );
        check(&chat.daemon);
    }
}
