//! The log of a personal run: it opens without a project, and its lines lead only into its folder.
use crate::{locations, logs, state::Services};
use devbox_observe::{LogSource, ObserveError, ResolveFileLocation, SearchLogs};
use devbox_protocol::{Ctx, Fail};
use devbox_runtime::exit_record::ExitStore;
use std::{path::Path, sync::Arc};

/// A recorded personal run of `folder` whose log has one line.
async fn recorded(services: &Arc<Services>, folder: &Path) {
    let store = ExitStore::new(&services.paths.data_dir.join("runs"), "own").expect("store");
    store.begin("attempt").expect("attempt");
    std::fs::write(
        store.log_path(),
        format!(
            "1\ts\t{}\n2\to\towned line\n",
            devbox_core::run_log::attempt_marker("attempt")
        ),
    )
    .expect("owned log");
    let body = serde_json::json!({"run":{"id":"own","projectId":null,"defId":"web","kind":"task",
        "state":"exited","exit":null,"startedMs":1,"endedMs":2,"restarts":0,
        "unit":"devbox-test-own.service","ready":false,"pid":null,"port":null,"attemptId":"attempt"},
        "source_cwd":folder.display().to_string(),"restart":"no","start_limit":null,
        "worktree":null,"start_limit_notified":false})
    .to_string();
    services
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES('own','personal',NULL,1,?1)",
                [&body],
            )
        })
        .await
        .expect("recorded run");
}

fn source() -> LogSource {
    LogSource::Run {
        attempt_id: None,
        run_id: "own".into(),
    }
}

#[tokio::test]
async fn a_personal_log_opens_without_a_problem_list() {
    let home = tempfile::tempdir().expect("owned home");
    let services = crate::build_services_for_test(home.path());
    recorded(&services, home.path()).await;
    let ctx = Ctx {
        channel: 1,
        cancel: tokio_util::sync::CancellationToken::new(),
        streams: None,
    };
    let found = logs::search(
        services.clone(),
        ctx,
        SearchLogs {
            sources: vec![source()],
            query: "owned".into(),
            regex: false,
            before: None,
            limit: 10,
        },
    )
    .await
    .expect("the log of a personal run");
    assert_eq!(found.items.len(), 1);
    assert!(services.observe.problem_projects().is_empty());
}

#[tokio::test]
async fn a_personal_log_line_opens_a_file_of_its_folder() {
    let home = tempfile::tempdir().expect("owned home");
    let root = home.path().canonicalize().expect("fixture folder");
    let folder = root.join("work");
    std::fs::create_dir(&folder).expect("owned folder");
    std::fs::write(folder.join("source.rs"), "owned").expect("owned file");
    std::fs::write(root.join("outside.rs"), "owned").expect("owned file");
    std::os::unix::fs::symlink(root.join("outside.rs"), folder.join("link.rs")).expect("link");
    let services = crate::build_services_for_test(home.path());
    recorded(&services, &folder).await;
    let open = |path: String| {
        locations::resolve(
            services.clone(),
            ResolveFileLocation {
                source: source(),
                path,
                line: 3,
                column: None,
            },
        )
    };
    let inside = folder.join("source.rs").display().to_string();
    for path in ["source.rs".to_owned(), inside.clone()] {
        assert_eq!(open(path).await.expect("a file of the folder").path, inside);
    }
    let outside = root.join("outside.rs").display().to_string();
    for path in ["../outside.rs".to_owned(), "link.rs".to_owned(), outside] {
        assert!(
            matches!(
                open(path.clone()).await,
                Err(Fail::Domain(ObserveError::FileOutsideRoots))
            ),
            "{path}"
        );
    }
}

#[tokio::test]
async fn matching_names_in_two_attempts_open_the_recorded_folder() {
    let home = tempfile::tempdir().expect("owned home");
    let services = crate::build_services_for_test(home.path());
    let root = home.path().canonicalize().expect("root");
    let runs = services.paths.data_dir.join("runs");
    let first = root.join("first");
    let second = root.join("second");
    recorded(&services, &second).await;
    for folder in [&first, &second] {
        std::fs::create_dir(folder).expect("folder");
        std::fs::write(folder.join("source.rs"), "").expect("source");
    }
    for (id, folder) in [("a", &first), ("b", &second)] {
        let context = devbox_runtime::RunLocationContext {
            project_id: None,
            cwd: Some(folder.display().to_string()),
            windows: None,
        };
        std::fs::write(
            runs.join(format!("own.{id}.location")),
            serde_json::to_vec(&context).expect("context"),
        )
        .expect("location");
    }
    std::fs::write(runs.join("own.replaced"), "").expect("restart");
    let open = |id: Option<&str>| {
        locations::resolve(
            services.clone(),
            ResolveFileLocation {
                source: LogSource::Run {
                    run_id: "own".into(),
                    attempt_id: id.map(str::to_owned),
                },
                path: "source.rs".into(),
                line: 1,
                column: None,
            },
        )
    };
    assert_eq!(
        open(Some("a")).await.expect("old").path,
        first.join("source.rs").display().to_string()
    );
    assert_eq!(
        open(Some("b")).await.expect("new").path,
        second.join("source.rs").display().to_string()
    );
    assert!(open(None).await.is_err());
    assert!(open(Some("unknown")).await.is_err());
}
