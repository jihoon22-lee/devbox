mod support;
use devbox_notes::{
    CellValue, CreateDatabase, CreateNote, CreateRow, DailyParams, DatabaseAt, InsertSummary,
    NotePath, NotesBacklinks, NotesChanged, NotesCreate, NotesDaily, NotesDatabaseCreate,
    NotesDatabaseView, NotesInsertSummary, NotesRename, NotesRenameStatus, NotesRow,
    NotesRowCreate, RenameNote, RenameOp, RenameState, RowAt, RowParams, ShownDatabase, ViewParams,
};
use std::time::{Duration, Instant};
use support::TestDaemon;

fn with_config(text: &str) -> TestDaemon {
    let d = TestDaemon::fixture();
    std::fs::create_dir_all(&d.paths.config_dir).expect("create owned config");
    std::fs::write(d.paths.config_dir.join("config.toml"), text).expect("write owned config");
    d
}

#[tokio::test]
async fn configured_vault_is_used_for_documents_and_logs() {
    let mut d = with_config("[notes]\nvault = \"~/n2\"\n");
    d.launch();
    let home = d.home.path().to_path_buf();
    let client = d.client().await;
    let created = support::bounded(client.call::<NotesCreate>(&CreateNote {
        folder: "".into(),
        title: "hello".into(),
        template: None,
    }))
    .await
    .expect("notes.create");
    assert_eq!(created.path, "hello.md");
    assert_eq!(
        std::fs::read_to_string(home.join("n2/hello.md")).expect("note in the configured vault"),
        "# hello\n"
    );
    assert!(
        !home.join("notes").exists(),
        "the default vault is not used"
    );
    // The configured vault did not exist, so the daemon created it with `.trash/` ignored.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !home.join("n2/.gitignore").exists() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        std::fs::read(home.join("n2/.gitignore")).expect("new vault .gitignore"),
        b".trash/\n"
    );
    let read = client
        .raw_call(
            "documents.read",
            serde_json::json!({"key": {"root": "vault", "path": "hello.md"}}),
            None,
        )
        .await
        .expect("documents use the configured vault");
    assert!(read.contains("# hello"), "{read}");

    std::fs::write(home.join("n2/x.log"), "inside\n").expect("fixture log");
    std::fs::create_dir_all(home.join("notes")).expect("fixture default folder");
    std::fs::write(home.join("notes/x.log"), "outside\n").expect("fixture log");
    let search = |path: std::path::PathBuf| {
        let client = &client;
        async move {
            client
                .raw_call(
                    "logs.search",
                    serde_json::json!({
                        "sources": [{"kind": "file", "path": path}],
                        "query": "", "regex": false, "limit": 1
                    }),
                    None,
                )
                .await
        }
    };
    search(home.join("n2/x.log"))
        .await
        .expect("logs inside the configured vault are allowed");
    let error = search(home.join("notes/x.log"))
        .await
        .expect_err("the default vault is no longer a log root");
    assert!(
        format!("{error:?}").contains("observe.file_outside_roots"),
        "{error:?}"
    );
    d.stop();
}

/// Invalid `[notes]`/`[search]` turn those features off with a reported problem; the
/// daemon still starts and never falls back to the default `~/notes` vault.
#[tokio::test]
async fn invalid_notes_and_search_settings_turn_those_features_off() {
    let mut d = with_config("[notes]\nvault = 'relative'\n[search]\nexclud = []\n");
    d.launch();
    let client = d.client().await;
    let refused = |result: Result<String, devbox_cli::client::ClientError>| match result {
        Err(devbox_cli::client::ClientError::Rpc { code, .. }) => code,
        other => panic!("expected a refusal, got {other:?}"),
    };
    let empty = serde_json::json!({});
    assert_eq!(
        refused(client.raw_call("notes.tags", &empty, None).await),
        "notes.disabled"
    );
    assert_eq!(
        refused(
            client
                .raw_call("notes.read", serde_json::json!({ "path": "a.md" }), None)
                .await
        ),
        "notes.disabled"
    );
    assert_eq!(
        refused(client.raw_call("search.saved", &empty, None).await),
        "search.disabled"
    );
    assert_eq!(
        refused(
            client
                .raw_call(
                    "documents.read",
                    serde_json::json!({ "key": { "root": "vault", "path": "a.md" } }),
                    None
                )
                .await
        ),
        "documents.out_of_scope"
    );
    let info: serde_json::Value = serde_json::from_str(
        &client
            .raw_call("system.info", &empty, None)
            .await
            .expect("system.info"),
    )
    .expect("system.info JSON");
    // With notes off no vault is named, not even the default one.
    assert_eq!(info.get("notesVault"), None, "{info}");
    assert_eq!(info.get("notesVaultReal"), None, "{info}");
    let tagged = serde_json::json!({ "tag": "a", "cursor": null });
    assert_eq!(
        refused(client.raw_call("notes.with_tag", &tagged, None).await),
        "notes.disabled"
    );
    assert_eq!(
        info["homeDir"],
        d.home.path().display().to_string().as_str()
    );
    let file = d.paths.config_dir.join("config.toml").display().to_string();
    let sections: Vec<_> = info["startupProblems"]
        .as_array()
        .expect("startup problems")
        .iter()
        .map(|p| {
            assert_eq!(p["kind"], "configSection", "{p}");
            assert_eq!(p["file"], file.as_str(), "{p}");
            p["section"].as_str().expect("section").to_owned()
        })
        .collect();
    assert_eq!(sections, ["notes", "search"]);
    assert!(!d.home.path().join("notes").exists());
    // Nor is the default vault a log root while notes are off.
    let log = d.home.path().join("notes/x.log");
    std::fs::create_dir_all(log.parent().expect("fixture folder")).expect("fixture folder");
    std::fs::write(&log, "outside\n").expect("fixture log");
    assert_eq!(
        refused(
            client
                .raw_call(
                    "logs.search",
                    serde_json::json!({
                        "sources": [{"kind": "file", "path": log}],
                        "query": "", "regex": false, "limit": 1
                    }),
                    None,
                )
                .await
        ),
        "observe.file_outside_roots"
    );
}

/// A domain section is checked in each file: a valid `config.local.toml` copy does not
/// rescue an invalid `config.toml` one.
#[tokio::test]
async fn a_valid_local_notes_section_does_not_rescue_an_invalid_shared_one() {
    let mut d = with_config("[notes]\nvault = 'relative'\n");
    std::fs::write(
        d.paths.config_dir.join("config.local.toml"),
        "[notes]\nvault = '~/n'\n",
    )
    .expect("write owned local config");
    d.launch();
    let client = d.client().await;
    let empty = serde_json::json!({});
    match client.raw_call("notes.tags", &empty, None).await {
        Err(devbox_cli::client::ClientError::Rpc { code, .. }) => {
            assert_eq!(code, "notes.disabled")
        }
        other => panic!("expected notes to be off, got {other:?}"),
    }
    let info: serde_json::Value = serde_json::from_str(
        &client
            .raw_call("system.info", &empty, None)
            .await
            .expect("system.info"),
    )
    .expect("system.info JSON");
    let problems = info["startupProblems"]
        .as_array()
        .expect("startup problems");
    assert_eq!(problems.len(), 1, "{problems:?}");
    let file = d.paths.config_dir.join("config.toml").display().to_string();
    assert_eq!(problems[0]["kind"], "configSection");
    assert_eq!(problems[0]["file"], file.as_str());
    assert_eq!(problems[0]["section"], "notes");
    assert!(
        problems[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("vault")),
        "{problems:?}"
    );
    assert!(!d.home.path().join("n").exists());
}

/// The app files its favorites under the vault's real folder, however the settings spell it.
#[tokio::test]
async fn system_info_names_the_real_folder_of_the_vault() {
    let mut d = with_config("[notes]\nvault = \"~/link\"\n");
    let home = d.home.path().to_path_buf();
    let (link, real) = (home.join("link"), home.join("real"));
    std::fs::create_dir(&real).expect("fixture vault");
    std::os::unix::fs::symlink(&real, &link).expect("fixture link");
    // Test hook: `canonicalize` does not answer while this file exists.
    let stall = home.join("stall");
    d.extra_env.push((
        "DEVBOX_TEST_VAULT_REAL_STALL".into(),
        stall.display().to_string(),
    ));
    d.launch();
    let client = d.client().await;
    let info = || async {
        let answer = support::bounded(client.raw_call("system.info", serde_json::json!({}), None))
            .await
            .expect("system.info");
        serde_json::from_str::<serde_json::Value>(&answer).expect("system.info JSON")
    };
    let real = real.canonicalize().expect("real vault");
    let real_text = real.display().to_string();

    let first = info().await;
    assert_eq!(first["notesVault"], link.display().to_string().as_str());
    assert_eq!(first["notesVaultReal"], real_text.as_str());

    std::fs::write(&stall, "").expect("stall");
    let asked = Instant::now();
    let stalled = info().await;
    let waited = asked.elapsed();
    std::fs::remove_file(&stall).expect("release");
    assert_eq!(stalled["notesVaultReal"], real_text.as_str(), "{stalled}");
    // One second in the daemon, and room for a loaded machine.
    assert!(
        (Duration::from_millis(900)..Duration::from_secs(4)).contains(&waited),
        "{waited:?}"
    );

    std::fs::remove_dir_all(&real).expect("remove the fixture vault");
    // The released look may still be on its way, with the folder it saw.
    let deadline = Instant::now() + Duration::from_secs(5);
    let gone = loop {
        let answer = info().await;
        if answer.get("notesVaultReal").is_none() {
            break answer;
        }
        assert!(Instant::now() < deadline, "{answer}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(gone["notesVault"], link.display().to_string().as_str());
    d.stop();
}

/// AR-D01 through the real daemon: it stops right after moving the note (test hook,
/// debug test instances only), is stopped, and the next start finishes the rewrites.
#[tokio::test]
async fn rename_resumes_after_daemon_restart() {
    let mut d = TestDaemon::fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("fixture vault");
    for (rel, text) in [
        ("a.md", "x\n"),
        ("b.md", "[[a]]\n"),
        ("c.md", "[a](a.md)\n"),
    ] {
        std::fs::write(vault.join(rel), text).expect("fixture note");
    }
    d.extra_env
        .push(("DEVBOX_TEST_NOTES_STOP".into(), "after_move".into()));
    d.launch();
    let client = d.client().await;
    // The first scan runs in the background; rename plans from the index.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let back = support::bounded(client.call::<NotesBacklinks>(&NotePath {
            path: "a.md".into(),
        }))
        .await
        .expect("notes.backlinks");
        if back.items.len() == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "first scan indexes both links");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let started = support::bounded(client.call::<NotesRename>(&RenameNote {
        path: "a.md".into(),
        new_path: "z/a2.md".into(),
        rewrite_links: true,
    }))
    .await
    .expect("notes.rename");
    assert!(vault.join("z/a2.md").exists() && !vault.join("a.md").exists());
    assert_eq!(
        std::fs::read_to_string(vault.join("b.md")).expect("b"),
        "[[a]]\n"
    );
    drop(client);
    d.stop();
    let journals = d.paths.data_dir.join("notes-rename");
    assert_eq!(
        std::fs::read_dir(&journals)
            .expect("journal folder")
            .count(),
        1
    );

    d.extra_env.retain(|(k, _)| k != "DEVBOX_TEST_NOTES_STOP");
    d.launch();
    let client = d.client().await;
    let op = RenameOp {
        op_id: started.op_id,
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = support::bounded(client.call::<NotesRenameStatus>(&op)).await;
        if matches!(&status, Ok(s) if s.state != RenameState::Running) {
            assert_eq!(status.expect("status").state, RenameState::Done);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "resumed rename finishes: {status:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        std::fs::read_to_string(vault.join("b.md")).expect("b"),
        "[[a2]]\n"
    );
    assert_eq!(
        std::fs::read_to_string(vault.join("c.md")).expect("c"),
        "[a](z/a2.md)\n"
    );
    assert_eq!(
        std::fs::read_dir(&journals)
            .expect("journal folder")
            .count(),
        0
    );
    d.stop();
}

/// Task 6 through the real daemon: `notes.daily` creates once, `devbox note add
/// --daily` appends at the end, and the summary lands under this PC's heading.
#[tokio::test]
async fn daily_and_append_round_trip() {
    let mut d = with_config("[pc]\nname = \"pc-a\"\n");
    d.launch();
    let client = d.client().await;
    let first = support::bounded(client.call::<NotesDaily>(&DailyParams { date: None }))
        .await
        .expect("notes.daily");
    let again = support::bounded(client.call::<NotesDaily>(&DailyParams { date: None }))
        .await
        .expect("notes.daily again");
    assert_eq!((first.created, again.created), (true, false));
    assert_eq!(first.path, again.path);
    assert!(first.path.starts_with("daily/") && first.path.ends_with(".md"));
    let file = d.home.path().join("notes").join(&first.path);

    let mut add = d.environment(env!("CARGO_BIN_EXE_devbox"));
    add.args(["note", "add", "--daily", "hi"]);
    let status = add.status().expect("run devbox note add");
    assert!(status.success(), "devbox note add --daily hi");
    let text = std::fs::read_to_string(&file).expect("daily note");
    assert!(text.ends_with("\nhi\n"), "{text}");

    let inserted =
        support::bounded(client.call::<NotesInsertSummary>(&InsertSummary { date: None }))
            .await
            .expect("notes.insert_summary");
    assert_eq!(inserted.path, first.path);
    let text = std::fs::read_to_string(&file).expect("daily note");
    assert!(
        text.contains("\nhi\n\n## pc-a\n<!-- devbox:summary:pc-a -->\n### 오늘 한 일\n"),
        "{text}"
    );
    assert!(text.ends_with("<!-- /devbox:summary -->\n"), "{text}");
    d.stop();
}

#[tokio::test]
async fn markdown_subpage_of_a_hash_name_resolves_and_links_back_over_rpc() {
    use devbox_notes::{LinkKind, NotesResolve, ResolveLink};
    let mut d = TestDaemon::fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(vault.join("C#")).expect("fixture vault");
    std::fs::write(vault.join("C#.md"), "[Plan](C%23/Plan.md)").expect("parent");
    std::fs::write(vault.join("C#/Plan.md"), "child").expect("child");
    d.launch();
    let client = d.client().await;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let result = support::bounded(client.call::<NotesResolve>(&ResolveLink {
            from: Some("C#.md".into()),
            target: "C%23/Plan.md".into(),
            kind: LinkKind::Md,
        }))
        .await
        .expect("notes.resolve");
        let back = support::bounded(client.call::<NotesBacklinks>(&NotePath {
            path: "C#/Plan.md".into(),
        }))
        .await
        .expect("notes.backlinks");
        if !result.paths.is_empty() && !back.items.is_empty() {
            assert_eq!(result.paths, ["C#/Plan.md"]);
            assert_eq!(back.items.len(), 1);
            assert_eq!(back.items[0].src, "C#.md");
            break;
        }
        assert!(
            Instant::now() < until,
            "first scan did not resolve the child and parent"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_database_view_and_a_row_come_from_a_running_daemon() {
    let page = "```devbox-db\n{\"version\":1,\"id\":\"ops\",\"fields\":[],\"views\":[{\"id\":\"all\",\"name\":\"전체\",\"type\":\"table\",\"columns\":[],\"filters\":[],\"sort\":[]}]}\n```\n";
    let mut d = TestDaemon::fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("owned fixture");
    std::fs::write(vault.join("db.md"), page).expect("owned fixture");
    std::fs::write(vault.join("row.md"), "---\ndevbox-row: ops/a1\n---\n").expect("owned fixture");
    d.launch();
    let client = d.client().await;
    let asked = ViewParams {
        at: DatabaseAt::Path {
            path: "db.md".into(),
        },
        view: None,
        cursor: None,
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let view = loop {
        let view = support::bounded(client.call::<NotesDatabaseView>(&asked))
            .await
            .expect("notes.database_view");
        if view.total == 1 || Instant::now() >= deadline {
            break view;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!((view.view.as_deref(), view.total), (Some("all"), 1));
    // The row is indexed now, so its definition is found.
    let row = support::bounded(client.call::<NotesRow>(&RowParams {
        at: RowAt::Path {
            path: "row.md".into(),
        },
    }))
    .await
    .expect("notes.row");
    assert_eq!(row.database.as_deref(), Some("ops"));
    d.stop();

    let mut d = with_config("[notes]\nvault = 'relative'\n");
    d.launch();
    let client = d.client().await;
    for (method, params) in [
        (
            "notes.database_view",
            serde_json::json!({"at": {"by": "path", "path": "db.md"}, "view": null, "cursor": null}),
        ),
        (
            "notes.row",
            serde_json::json!({"at": {"by": "path", "path": "row.md"}}),
        ),
    ] {
        match client.raw_call(method, params, None).await {
            Err(devbox_cli::client::ClientError::Rpc { code, .. }) => {
                assert_eq!(code, "notes.disabled", "{method}")
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }
    d.stop();
}

/// The user edits a row in another editor.
#[tokio::test]
async fn every_external_change_reaches_the_view() {
    external_changes().await;
}

/// Run on a quiet host to measure the one-second target separately from correctness.
#[tokio::test]
#[ignore = "latency measurement on a quiet host"]
async fn a_value_changed_outside_is_in_the_view_within_a_second() {
    let elapsed = external_changes().await;
    for (status, delay) in &elapsed {
        assert!(*delay <= Duration::from_secs(1), "{status}: {elapsed:?}");
    }
}

async fn external_changes() -> Vec<(&'static str, Duration)> {
    let mut d = TestDaemon::fixture();
    d.launch();
    let client = d.client().await;
    let wanted = CreateDatabase {
        folder: "".into(),
        name: "운영 점검".into(),
        id: "ops".into(),
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let made = loop {
        match support::bounded(client.call::<NotesDatabaseCreate>(&wanted)).await {
            Ok(made) => break made,
            Err(devbox_cli::client::ClientError::Rpc { code, .. })
                if code == "notes.scanning" && Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error:?}"),
        }
    };
    let asked = ViewParams {
        at: DatabaseAt::Path { path: made.path },
        view: None,
        cursor: None,
    };
    let view = || support::bounded(client.call::<NotesDatabaseView>(&asked));
    let shown = view().await.expect("notes.database_view");
    let definition = shown.definition.expect("the definition");
    let wanted = CreateRow {
        database: ShownDatabase {
            path: shown.path,
            id: definition.id,
            fields_rev: definition.fields_rev,
        },
        id: "check".into(),
        title: "로그 점검".into(),
    };
    let row = support::bounded(client.call::<NotesRowCreate>(&wanted));
    let row = row.await.expect("notes.row_create");
    let mut changed = support::bounded(client.subscribe("notes.changed"))
        .await
        .expect("subscribe");

    let file = d.home.path().join("notes").join(&row.path);
    let text = std::fs::read_to_string(&file).expect("the row");
    let mut elapsed = Vec::new();
    for status in ["todo", "doing", "done"] {
        let new = text.replace("ops/check\n", &format!("ops/check\nstatus: {status}\n"));
        std::fs::write(&file, new).expect("edit the row");
        let start = Instant::now();
        loop {
            let event = support::bounded(changed.next_event()).await;
            let event = event.expect("a notice");
            let notice: NotesChanged = serde_json::from_str(&event.payload).expect("notice");
            if !notice.databases {
                continue;
            }
            let view = view().await.expect("notes.database_view");
            let cell = view.groups[0].rows[0].cells.get("status");
            if cell.and_then(|cell| cell.value.clone()) == Some(CellValue::Text(status.into())) {
                break;
            }
        }
        elapsed.push((status, start.elapsed()));
    }
    d.stop();
    elapsed
}
