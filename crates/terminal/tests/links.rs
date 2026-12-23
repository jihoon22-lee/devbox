mod support;
use devbox_core::{Db, HubMessage};
use devbox_projects::{AddProject, ProjectsError, RemoveProject};
use devbox_protocol::Fail;
use devbox_terminal::*;
use support::Harness;
use ts_rs::TS;

async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), future)
        .await
        .expect("test deadline")
}
async fn project(h: &Harness, name: &str) -> String {
    let path = h.home.path().join(name);
    std::fs::create_dir_all(&path).expect("project directory");
    h.projects
        .add(AddProject {
            path: path.display().to_string(),
        })
        .await
        .expect("register project")
        .id
}
fn shell(h: &Harness, project_id: Option<&str>) -> CreateSession {
    CreateSession {
        project_id: project_id.map(str::to_owned),
        cwd: Some(h.home.path().display().to_string()),
        title: None,
        command: Some("bash --norc --noprofile".into()),
        attach_zellij: None,
    }
}
/// A session created through the path that records no origin.
async fn internal(h: &Harness, kind: SessionKind, project_id: &str) -> TerminalSession {
    h.terminal
        .create_internal(
            kind,
            Some(project_id.into()),
            h.home.path().into(),
            "internal".into(),
            "bash --norc --noprofile".into(),
            &[],
        )
        .await
        .expect("internal session")
}
fn link(
    session: &str,
    expect: Option<&str>,
    project_id: Option<&str>,
    confirmed: bool,
) -> SetSessionProject {
    SetSessionProject {
        id: session.into(),
        project_id: project_id.map(str::to_owned),
        expect: SessionLink {
            project_id: expect.map(str::to_owned),
        },
        confirmed,
    }
}
async fn listed(h: &Harness, id: &str) -> TerminalSession {
    h.terminal
        .list(ListSessions {
            project_id: None,
            after_id: None,
        })
        .await
        .expect("list")
        .items
        .into_iter()
        .find(|session| session.id == id)
        .expect("listed session")
}
async fn rejected(h: &Harness, params: SetSessionProject) -> TerminalError {
    let id = params.id.clone();
    let rows = || async {
        h.terminal
            .all_sessions(None)
            .await
            .expect("rows")
            .into_iter()
            .map(|s| (s.id, s.project_id, s.origin))
            .collect::<Vec<_>>()
    };
    let (before, rev) = (rows().await, h.db.rev());
    let error = match h.terminal.set_project(params).await {
        Err(Fail::Domain(error)) => error,
        other => panic!("expected a rejection for {id}: {other:?}"),
    };
    assert_eq!(rows().await, before);
    assert_eq!(h.db.rev(), rev);
    error
}
async fn pane(h: &Harness, id: &str) -> String {
    h.terminal
        .tmux()
        .run(&[
            "display-message",
            "-p",
            "-t",
            &format!("={id}:"),
            "#{pane_pid} #{pane_current_command} #{pane_current_path}",
        ])
        .await
        .expect("pane")
}

#[tokio::test]
async fn link_change_keeps_the_process_command_and_folder() {
    let h = Harness::new();
    let a = project(&h, "a").await;
    let b = project(&h, "b").await;
    let session = h
        .terminal
        .create(shell(&h, Some(&a)))
        .await
        .expect("create");
    assert_eq!(session.origin, Some(SessionOrigin::Direct));
    let moved = h.home.path().join("moved");
    std::fs::create_dir(&moved).expect("folder");
    let target = format!("={}:", session.id);
    for keys in [["-l", "cd moved"], ["--", "Enter"]] {
        h.terminal
            .tmux()
            .run(&["send-keys", "-t", &target, keys[0], keys[1]])
            .await
            .expect("type");
    }
    let moved = moved.canonicalize().expect("folder").display().to_string();
    let before = bounded(async {
        loop {
            let now = pane(&h, &session.id).await;
            if now.trim_end().ends_with(&format!(" bash {moved}")) {
                return now;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    let row = listed(&h, &session.id).await;
    let mut events = h.hub.subscribe("terminal.changed");
    let mut current = a.clone();
    let mut rev = h.db.rev();
    for next in [None, Some(b.as_str())] {
        let expect = (!current.is_empty()).then_some(current.as_str());
        let done = h
            .terminal
            .set_project(link(&session.id, expect, next, false))
            .await
            .expect("change link");
        assert!(done.rev.parse::<u64>().expect("revision") > rev);
        rev = h.db.rev();
        assert_eq!(done.rev, rev.to_string());
        assert!(matches!(
            bounded(events.recv()).await,
            Some(HubMessage::Event { .. })
        ));
        let after = listed(&h, &session.id).await;
        assert_eq!(after.project_id.as_deref(), next);
        assert!(after.alive);
        assert_eq!(after.command, row.command);
        assert_eq!(after.cwd, row.cwd);
        assert_eq!(after.origin, Some(SessionOrigin::Direct));
        assert_eq!(pane(&h, &session.id).await, before);
        current = next.unwrap_or_default().to_owned();
    }
}

#[tokio::test]
async fn launched_and_agent_terminals_keep_their_project() {
    let h = Harness::new();
    let a = project(&h, "a").await;
    let launched = h
        .terminal
        .create_launched(shell(&h, Some(&a)))
        .await
        .expect("launched");
    assert_eq!(
        listed(&h, &launched.id).await.origin,
        Some(SessionOrigin::Launch)
    );
    let agent = internal(&h, SessionKind::Agent, &a).await;
    assert_eq!(agent.origin, None);
    // A stale view does not change which owner answers.
    for expect in [Some(a.as_str()), None] {
        assert_eq!(
            rejected(&h, link(&launched.id, expect, None, true)).await,
            TerminalError::LaunchOwned
        );
        assert_eq!(
            rejected(&h, link(&agent.id, expect, None, true)).await,
            TerminalError::AgentOwned
        );
    }
}

#[tokio::test]
async fn an_unknown_origin_needs_confirmation_and_stays_unknown() {
    let h = Harness::new();
    let a = project(&h, "a").await;
    let session = internal(&h, SessionKind::Shell, &a).await;
    assert_eq!(session.origin, None);
    assert_eq!(
        rejected(&h, link(&session.id, Some(&a), None, false)).await,
        TerminalError::OriginUnconfirmed
    );
    assert_eq!(
        rejected(&h, link(&session.id, None, None, false)).await,
        TerminalError::StateChanged {
            project_id: Some(a.clone())
        }
    );
    assert_eq!(
        rejected(&h, link(&session.id, Some(&a), Some("missing"), false)).await,
        TerminalError::OriginUnconfirmed
    );
    h.terminal
        .set_project(link(&session.id, Some(&a), None, true))
        .await
        .expect("confirmed change");
    let after = listed(&h, &session.id).await;
    assert_eq!(after.project_id, None);
    assert_eq!(after.origin, None);
    assert_eq!(
        rejected(&h, link(&session.id, None, Some(&a), false)).await,
        TerminalError::OriginUnconfirmed
    );
}

#[tokio::test]
async fn a_stale_view_a_missing_project_and_a_missing_session_change_nothing() {
    let h = Harness::new();
    let a = project(&h, "a").await;
    let session = h
        .terminal
        .create(shell(&h, Some(&a)))
        .await
        .expect("create");
    assert_eq!(
        rejected(&h, link(&session.id, None, None, false)).await,
        TerminalError::StateChanged {
            project_id: Some(a.clone())
        }
    );
    assert_eq!(
        rejected(&h, link(&session.id, Some(&a), Some("missing"), false)).await,
        TerminalError::ProjectNotFound {
            id: "missing".into()
        }
    );
    assert_eq!(
        rejected(&h, link("tmissing", None, None, false)).await,
        TerminalError::NotFound {
            id: "tmissing".into()
        }
    );
}

#[tokio::test]
async fn link_change_and_project_removal_have_one_winner() {
    let h = Harness::new();
    let session = h.terminal.create(shell(&h, None)).await.expect("create");
    let (mut linked, mut removed) = (0, 0);
    for round in 0..20 {
        let a = project(&h, "a").await;
        let change = h
            .terminal
            .set_project(link(&session.id, None, Some(&a), false));
        let remove = h.projects.remove(RemoveProject { id: a.clone() });
        // Writes queue in first-poll order, so alternate which side is polled first.
        let (change, remove) = if round % 2 == 0 {
            tokio::join!(change, remove)
        } else {
            let (remove, change) = tokio::join!(remove, change);
            (change, remove)
        };
        match (change, remove) {
            (Ok(_), Err(Fail::Domain(ProjectsError::InUse { .. }))) => {
                linked += 1;
                h.terminal
                    .set_project(link(&session.id, Some(&a), None, false))
                    .await
                    .expect("unlink");
                h.projects
                    .remove(RemoveProject { id: a })
                    .await
                    .expect("remove unlinked project");
            }
            (Err(Fail::Domain(TerminalError::ProjectNotFound { .. })), Ok(_)) => removed += 1,
            other => panic!("round {round} needs exactly one winner: {other:?}"),
        }
        assert_eq!(listed(&h, &session.id).await.project_id, None);
    }
    assert!(
        linked > 0 && removed > 0,
        "{linked} linked, {removed} removed"
    );
}

#[tokio::test]
async fn sessions_from_schema_one_keep_everything_and_have_no_origin() {
    let t = tempfile::tempdir().expect("owned fixture");
    let path = t.path().join("devbox.db");
    let backups = t.path().join("backups");
    let old_migrations = [
        devbox_projects::MIGRATIONS,
        &devbox_terminal::MIGRATIONS[..1],
    ]
    .concat();
    let old = Db::open(&path, &backups, "1.0.0-dev", &old_migrations).expect("old database");
    old.write(|tx| {
        tx.execute_batch("INSERT INTO terminal_sessions(id,project_id,title,cwd,kind,command,created_ms) VALUES('t1','p','한글 제목','/tmp/a','shell','bash -l',1),('t2',NULL,'agent','/tmp/b','agent','claude;',2)")
    })
    .await
    .expect("old rows");
    drop(old);
    type Row = (String, Option<String>, String, String, String, String, i64);
    fn rows(conn: &rusqlite::Connection) -> Vec<Row> {
        conn.prepare("SELECT id,project_id,title,cwd,kind,command,created_ms FROM terminal_sessions ORDER BY id")
            .expect("rows query")
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })
            .expect("rows")
            .collect::<rusqlite::Result<_>>()
            .expect("row")
    }
    fn number(conn: &rusqlite::Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).expect("number")
    }
    const VERSION: &str = "SELECT version FROM schema_versions WHERE domain='terminal'";
    const ORIGIN_COLUMNS: &str =
        "SELECT COUNT(*) FROM pragma_table_info('terminal_sessions') WHERE name='origin'";
    let original = rows(&rusqlite::Connection::open(&path).expect("old file"));
    assert_eq!(original.len(), 2);

    let migrations = [devbox_projects::MIGRATIONS, devbox_terminal::MIGRATIONS].concat();
    drop(Db::open(&path, &backups, "1.1.0-dev", &migrations).expect("migrated database"));
    let new = rusqlite::Connection::open(&path).expect("new file");
    assert_eq!(rows(&new), original);
    assert_eq!(number(&new, VERSION), 2);
    assert_eq!(number(&new, ORIGIN_COLUMNS), 1);
    assert_eq!(
        number(
            &new,
            "SELECT COUNT(*) FROM terminal_sessions WHERE origin IS NULL"
        ),
        2
    );
    assert_eq!(
        number(&new, "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
    let backup =
        rusqlite::Connection::open(backups.join("devbox-pre-1.1.0-dev.db")).expect("backup");
    assert_eq!(number(&backup, VERSION), 1);
    assert_eq!(number(&backup, ORIGIN_COLUMNS), 0);
    assert_eq!(rows(&backup), original);
    drop(new);
    assert!(Db::open(&path, &backups, "1.0.0-dev", &old_migrations).is_err());
}

#[test]
fn the_wire_omits_an_unknown_origin_and_lets_confirmed_be_left_out() {
    let mut session = TerminalSession {
        id: "t1".into(),
        project_id: None,
        title: "shell".into(),
        cwd: "/tmp".into(),
        kind: SessionKind::Shell,
        alive: true,
        command: "bash".into(),
        created_ms: 1,
        origin: None,
    };
    let wire = serde_json::to_value(&session).expect("session");
    assert!(wire.get("origin").is_none(), "{wire}");
    for (origin, name) in [
        (SessionOrigin::Direct, "direct"),
        (SessionOrigin::Launch, "launch"),
    ] {
        session.origin = Some(origin);
        assert_eq!(
            serde_json::to_value(&session).expect("session")["origin"],
            name
        );
    }
    let params: SetSessionProject = serde_json::from_value(serde_json::json!({
        "id": "t1", "projectId": "b", "expect": {"projectId": null}
    }))
    .expect("params");
    assert!(!params.confirmed);
    assert_eq!(params.project_id.as_deref(), Some("b"));
    assert_eq!(params.expect.project_id, None);
    assert_eq!(
        serde_json::to_value(TerminalError::StateChanged {
            project_id: Some("a".into())
        })
        .expect("error"),
        serde_json::json!({"code": "terminal.state_changed", "detail": {"project_id": "a"}})
    );
    let config = ts_rs::Config::new();
    let session = TerminalSession::decl(&config);
    assert!(session.contains("origin?: SessionOrigin"), "{session}");
    let params = SetSessionProject::decl(&config);
    assert!(params.contains("confirmed: boolean"), "{params}");
}
