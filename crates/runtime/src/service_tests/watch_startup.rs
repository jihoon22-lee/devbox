use super::*;

#[tokio::test]
async fn watch_reattaches_when_the_configuration_directory_is_replaced() {
    let f = Fixture::new().await;
    f.write("[[task]]\nid='a'\ncommand='echo initial'\n");
    f.runs.initialize().await.expect("watcher");
    let mut events = f.hub.subscribe("runtime.changed");
    let directory = f
        .config_path()
        .parent()
        .expect("config directory")
        .to_owned();
    std::fs::rename(&directory, directory.with_file_name(".devbox-old"))
        .expect("owned old directory");
    f.write("[[task]]\nid='a'\ncommand='echo replaced-directory'\n");
    tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
        .await
        .expect("directory replacement observed");
    // Let notifications from the fixture's own DB commit drain before the next edit.
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    f.write("[[task]]\nid='a'\ncommand='echo subsequent-edit'\n");
    let subsequent = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv()).await;
    f.runs.shutdown().await;
    assert!(
        subsequent.is_ok(),
        "replacement directory must keep receiving config events"
    );
}

#[tokio::test]
async fn startup_watch_reports_config_changes_after_an_early_list() {
    let f = Fixture::new().await;
    let mut events = f.hub.subscribe("runtime.changed");
    let initial = f
        .runs
        .list(ListRuns {
            owner: None,
            project_id: Some(f.project.clone()),
            cursor: None,
        })
        .await
        .expect("early list");
    assert!(initial.defs.is_empty());
    f.write("[[task]]\nid='first'\ncommand='true'\n");
    f.runs.initialize().await.expect("start watcher");
    let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await;
    f.runs.shutdown().await;
    let Some(devbox_core::HubMessage::Event { payload, .. }) =
        event.expect("changed after early list")
    else {
        panic!("expected configuration change");
    };
    assert!(payload.contains(&f.project));
}

#[tokio::test]
async fn startup_refreshes_readers_that_saw_different_snapshots() {
    let f = Fixture::new().await;
    let list = || {
        f.runs.list(ListRuns {
            owner: None,
            project_id: Some(f.project.clone()),
            cursor: None,
        })
    };
    let mut events = f.hub.subscribe("runtime.changed");
    list().await.expect("first reader");
    f.write("[[task]]\nid='second'\ncommand='true'\n");
    list().await.expect("second reader");
    std::fs::remove_file(f.config_path()).expect("restore empty configuration");
    f.runs.initialize().await.expect("start watcher");
    let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await;
    f.runs.shutdown().await;
    assert!(matches!(
        event,
        Ok(Some(devbox_core::HubMessage::Event { .. }))
    ));
}

#[tokio::test]
async fn a_read_after_define_still_marks_different_snapshots() {
    let f = Fixture::new().await;
    f.define("file", "true", SaveTo::Project).await;
    let original = std::fs::read(f.config_path()).expect("original definition");
    let mut events = f.hub.subscribe("runtime.changed");
    f.write("[[task]]\nid='edited'\ncommand='true'\n");
    assert_eq!(f.list().await.defs[0].def.id(), "edited");
    std::fs::write(f.config_path(), original).expect("restore original definition");
    f.runs.initialize().await.expect("start watcher");
    let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await;
    f.runs.shutdown().await;
    assert!(matches!(
        event,
        Ok(Some(devbox_core::HubMessage::Event { .. }))
    ));
}

#[tokio::test]
async fn new_project_first_config_created_before_watch_registration_emits_changed() {
    let f = Fixture::new().await;
    let mut events = f.hub.subscribe("runtime.changed");
    let baseline_rev = f.db.rev();
    f.runs.initialize().await.expect("watcher");
    assert_eq!(f.db.rev(), baseline_rev, "startup only records a baseline");
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(25), events.recv())
            .await
            .is_err()
    );
    let repo = f.root.path().join("new-project");
    std::fs::create_dir(&repo).expect("new owned project");
    let project = f
        .projects
        .add(AddProject {
            path: repo.to_string_lossy().into_owned(),
        })
        .await
        .expect("register new project");
    let initial = f
        .runs
        .list(ListRuns {
            owner: None,
            project_id: Some(project.id.clone()),
            cursor: None,
        })
        .await
        .expect("early empty list");
    assert!(initial.defs.is_empty());
    std::fs::create_dir(repo.join(".devbox")).expect("first config directory");
    std::fs::write(
        repo.join(".devbox/devbox.toml"),
        "[[task]]\nid='first'\ncommand='true'\n",
    )
    .expect("first config before watcher attachment");
    let event = tokio::time::timeout(std::time::Duration::from_secs(2), events.recv()).await;
    f.runs.shutdown().await;
    assert!(
        event.is_ok(),
        "newly registered project must announce its first discovered config"
    );
    let Some(devbox_core::HubMessage::Event { rev, payload }) = event.expect("event deadline")
    else {
        panic!("expected definition event");
    };
    assert!(rev > initial.rev.parse::<u64>().expect("initial revision"));
    let changed: RuntimeChange = serde_json::from_str(&payload).expect("typed changed event");
    assert_eq!(changed.project_id, Some(project.id.clone()));
    let list = f
        .runs
        .list(ListRuns {
            owner: None,
            project_id: Some(project.id),
            cursor: None,
        })
        .await
        .expect("updated list");
    assert_eq!(list.defs[0].def.id(), "first");
}

#[tokio::test]
async fn watch_does_not_duplicate_the_project_define_commit_event() {
    let f = Fixture::new().await;
    f.runs.initialize().await.expect("watcher");
    let mut events = f.hub.subscribe("runtime.changed");
    let result = f.define("a", "echo saved", SaveTo::Project).await;
    let event = tokio::time::timeout(std::time::Duration::from_secs(2), events.recv())
        .await
        .expect("saved event");
    let Some(devbox_core::HubMessage::Event { rev, .. }) = event else {
        panic!("expected saved event")
    };
    assert_eq!(rev.to_string(), result.rev);
    let duplicate =
        tokio::time::timeout(std::time::Duration::from_millis(650), events.recv()).await;
    f.runs.shutdown().await;
    assert!(
        duplicate.is_err(),
        "own definition commit is published once"
    );
    assert_eq!(
        f.db.rev().to_string(),
        result.rev,
        "watching adds no duplicate revision"
    );
}
