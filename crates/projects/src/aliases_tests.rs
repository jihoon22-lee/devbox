use super::*;
use devbox_core::HubMessage;
use rusqlite::Connection;

fn change(id: &str, expected: &[&str], next: &[&str]) -> SetActivityAliases {
    SetActivityAliases {
        id: id.into(),
        expected: expected.iter().map(|s| (*s).to_owned()).collect(),
        aliases: next.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn service(root: &std::path::Path) -> ProjectsService {
    let db = Db::open(
        &root.join("devbox.db"),
        &root.join("backup"),
        "test",
        MIGRATIONS,
    )
    .expect("migrate");
    ProjectsService::new(db, Arc::new(Hub::new()), root.to_owned(), vec![])
}

#[tokio::test]
async fn aliases_upgrade_preserves_old_rows_and_is_private_to_the_project() {
    let temp = tempfile::tempdir().expect("fixture");
    let root = temp.path();
    {
        let old = Connection::open(root.join("devbox.db")).expect("old schema");
        old.execute_batch(store::MIGRATION_1).expect("initial");
        old.execute_batch(store::MIGRATION_2).expect("trust");
        old.execute_batch(
            "CREATE TABLE schema_versions(domain TEXT PRIMARY KEY, version INTEGER NOT NULL);
             INSERT INTO schema_versions VALUES ('projects',2);
             INSERT INTO projects_projects(id,name,path,favorite,added_ms)
                VALUES('a','api','/north/api',1,1),('b','api','/south/api',0,2);",
        )
        .expect("existing projects");
    }
    let s = service(root);
    let old = Connection::open_with_flags(
        root.join("backup/devbox-pre-test.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("backup");
    assert_eq!(
        old.query_row(
            "SELECT version FROM schema_versions WHERE domain='projects'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .expect("old version"),
        2
    );
    let before = s
        .activity_profiles(ListProjects {})
        .await
        .expect("profiles");
    assert_eq!(before.items.len(), 2);
    assert!(before.items.iter().all(|item| item.aliases.is_empty()));
    let mut events = s.hub.subscribe("projects.changed");
    let saved = s
        .set_activity_aliases(change("a", &[], &["주문 처리", "North.API"]))
        .await
        .expect("save");
    assert_eq!(saved.rev, "1");
    assert!(matches!(
        events.recv().await,
        Some(HubMessage::Event { rev: 1, .. })
    ));
    drop(s);
    let s = service(root);
    let after = s.activity_profiles(ListProjects {}).await.expect("reopen");
    assert_eq!(after.rev, "1");
    assert_eq!(after.items[0].aliases, ["주문 처리", "North.API"]);
    assert_eq!(after.items[0].path, "/north/api");
    assert!(after.items[1].aliases.is_empty());
    let public = s.list(ListProjects {}).await.expect("public list");
    assert!(public.items[0].favorite);
    assert!(
        !serde_json::to_string(&public)
            .expect("list")
            .contains("North.API")
    );
    s.remove(RemoveProject { id: "a".into() })
        .await
        .expect("delete");
    assert!(matches!(
        s.set_activity_aliases(change("a", &[], &[])).await,
        Err(Fail::Domain(ProjectsError::NotFound { .. }))
    ));
    let remaining = s
        .activity_profiles(ListProjects {})
        .await
        .expect("remaining");
    assert_eq!(remaining.items.len(), 1);
    assert_eq!(remaining.items[0].id, "b");
}

#[tokio::test]
async fn aliases_validate_bounds_and_reject_stale_edits_without_advancing_revision() {
    let temp = tempfile::tempdir().expect("fixture");
    let s = service(temp.path());
    let row = s
        .add(AddProject {
            path: temp.path().display().to_string(),
        })
        .await
        .expect("add");
    let id = row.id;
    let long = "창".repeat(65);
    for names in [
        vec![""],
        vec!["  app"],
        vec!["a\nb"],
        vec!["/archive"],
        vec!["c:\\dev"],
        vec!["a", "A"],
        vec!["…"],
        vec![long.as_str()],
        vec!["1", "2", "3", "4", "5", "6", "7", "8", "9"],
    ] {
        assert!(matches!(
            s.set_activity_aliases(change(&id, &[], &names)).await,
            Err(Fail::Domain(ProjectsError::InvalidActivityAliases))
        ));
    }
    let limit = "김".repeat(64);
    let names = [limit.as_str(), "2", "3", "4", "5", "6", "7", "8"];
    let done = s
        .set_activity_aliases(change(&id, &[], &names))
        .await
        .expect("valid maximum");
    assert_eq!(done.rev, "2");
    assert!(matches!(
        s.set_activity_aliases(change(&id, &[], &["new"])).await,
        Err(Fail::Domain(ProjectsError::ActivityAliasesChanged))
    ));
    assert_eq!(
        s.activity_profiles(ListProjects {})
            .await
            .expect("retained")
            .items[0]
            .aliases,
        names
    );
    assert_eq!(
        s.set_activity_aliases(change(&id, &names, &[]))
            .await
            .expect("clear")
            .rev,
        "3"
    );
    assert!(
        s.activity_profiles(ListProjects {})
            .await
            .expect("cleared")
            .items[0]
            .aliases
            .is_empty()
    );
}
