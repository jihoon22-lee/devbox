use super::*;
use crate::{ListRuns, RuntimeChange, service_tests::Fixture};
use devbox_core::HubMessage;
use tokio::time::timeout;

// A writer-local trigger allows its own creation, then rejects only the revision
// increment. Dropping it repairs writes without waking any project subscribers.
async fn block_revision(f: &Fixture) {
    let rev = f.db.rev();
    f.db.write(move |tx| {
        tx.execute_batch(&format!(
            "CREATE TEMP TRIGGER fail_external_rev BEFORE UPDATE ON core_meta
             WHEN OLD.key='rev' AND OLD.value>{rev}
             BEGIN SELECT RAISE(ABORT,'revision unavailable'); END;"
        ))
    })
    .await
    .expect("install revision fault");
    assert!(f.db.write(|_| Ok(())).await.is_err());
}

async fn repair_revision(f: &Fixture) -> u64 {
    f.db.write(|tx| tx.execute_batch("DROP TRIGGER temp.fail_external_rev"))
        .await
        .expect("repair without a notification")
        .1
}

async fn current(f: &Fixture) {
    f.runs
        .list(ListRuns {
            owner: None,
            project_id: Some(f.project.clone()),
            cursor: None,
        })
        .await
        .expect("read snapshot");
}

#[tokio::test]
async fn watch_revision_failure_retries_the_same_edit_exactly_once() {
    let f = Fixture::new().await;
    let mut changes = f.hub.subscribe("runtime.changed");
    let paths = Mutex::new(BTreeSet::new());
    let mut state = Watching {
        watcher: None,
        watched: BTreeSet::new(),
        failed: BTreeSet::new(),
    };
    f.runs
        .refresh(&mut state, &paths, false)
        .await
        .expect("baseline");
    let mut recovered = 0;
    for i in 0..100 {
        f.write(&format!("[[task]]\nid='file'\ncommand='echo {i}'\n"));
        block_revision(&f).await;
        let before = f.db.rev();
        let _ = f.runs.refresh(&mut state, &paths, true).await;
        assert_eq!(f.db.rev(), before);
        let repaired = repair_revision(&f).await;
        f.runs
            .refresh(&mut state, &paths, true)
            .await
            .expect("retry");
        f.runs
            .refresh(&mut state, &paths, true)
            .await
            .expect("no duplicate");
        if f.db.rev() == repaired {
            continue;
        }
        assert_eq!(f.db.rev(), repaired + 1);
        let Some(HubMessage::Event { rev, payload, .. }) =
            timeout(Duration::from_secs(1), changes.recv())
                .await
                .expect("published after repair")
        else {
            panic!("unexpected resync")
        };
        assert_eq!(rev, repaired + 1);
        let event: RuntimeChange = serde_json::from_str(&payload).expect("change");
        assert_eq!(event.project_id, Some(f.project.clone()));
        recovered += 1;
    }
    assert_eq!(recovered, 100);
    assert!(
        timeout(Duration::from_millis(80), changes.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn watch_revision_stops_after_one_shared_writer_failure() {
    let f = Fixture::new().await;
    let other = f.root.path().join("another-project");
    std::fs::create_dir(&other).expect("owned project");
    f.projects
        .add(devbox_projects::AddProject {
            path: other.to_string_lossy().into_owned(),
        })
        .await
        .expect("register second project");
    let paths = Mutex::new(BTreeSet::new());
    let mut state = Watching {
        watcher: None,
        watched: BTreeSet::new(),
        failed: BTreeSet::new(),
    };
    // total_changes includes trigger effects even on rollback. A counted write
    // avoids sleeping through a real SQLite busy_timeout for every project.
    let rev = f.db.rev();
    let (start, _) =
        f.db.write(move |tx| {
            tx.execute_batch(&format!(
                "CREATE TEMP TABLE attempts(n);
             CREATE TEMP TRIGGER busy BEFORE UPDATE ON core_meta WHEN OLD.value>{rev}
             BEGIN INSERT INTO attempts VALUES(1); SELECT RAISE(ABORT,'busy'); END;"
            ))?;
            Ok(tx.total_changes())
        })
        .await
        .expect("install busy writer");
    let _ = f.runs.refresh(&mut state, &paths, true).await;
    let (end, repaired) =
        f.db.write(|tx| {
            tx.execute_batch("DROP TRIGGER temp.busy")?;
            Ok(tx.total_changes())
        })
        .await
        .expect("restore writer");
    assert_eq!(
        end - start - 1,
        1,
        "one attempt in addition to the installation commit"
    );
    f.runs
        .refresh(&mut state, &paths, true)
        .await
        .expect("retry");
    f.runs
        .refresh(&mut state, &paths, true)
        .await
        .expect("deduplicate");
    assert_eq!(
        f.db.rev(),
        repaired + 2,
        "both missing revisions were committed"
    );
}

#[tokio::test]
async fn watch_revision_failure_before_initialization_arms_a_retry() {
    let f = Fixture::new().await;
    let mut changes = f.hub.subscribe("runtime.changed");
    current(&f).await;
    f.write("[[task]]\nid='first'\ncommand='true'\n");
    block_revision(&f).await;
    f.runs
        .initialize()
        .await
        .expect("start despite failed revision commit");
    let repaired = repair_revision(&f).await;
    let change = timeout(Duration::from_secs(3), changes.recv()).await;
    f.runs.shutdown().await;
    assert!(matches!(change, Ok(Some(HubMessage::Event { rev, .. })) if rev == repaired + 1));
    assert_eq!(f.db.rev(), repaired + 1);
}

#[tokio::test]
async fn watch_revision_does_not_consume_an_internal_approval_read_error() {
    let f = Fixture::new().await;
    let mut changes = f.hub.subscribe("runtime.changed");
    current(&f).await;
    f.write("[[task]]\nid='first'\ncommand='true'\n");
    f.db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO projects_command_trust
             SELECT id,path,'fixture',0,'invalid' FROM projects_projects",
        )
    })
    .await
    .expect("block approval reads");
    let before = f.db.rev();
    f.runs
        .initialize_with(create_watcher, Duration::from_millis(75))
        .await
        .expect("watch");
    let after = f.db.rev();
    let (_, fixed) =
        f.db.write(|tx| tx.execute_batch("DELETE FROM projects_command_trust"))
            .await
            .expect("repair read");
    let change = timeout(Duration::from_secs(3), changes.recv()).await;
    f.runs.shutdown().await;
    assert_eq!(before, after, "transient failure is not a file revision");
    assert!(matches!(change, Ok(Some(HubMessage::Event { rev, .. })) if rev == fixed + 1));
}

#[tokio::test]
async fn watch_revision_retry_survives_project_discovery_failure() {
    let f = Fixture::new().await;
    current(&f).await;
    let mut changes = f.hub.subscribe("runtime.changed");
    f.db.write(|tx| tx.execute_batch("UPDATE projects_projects SET added_ms='invalid'"))
        .await
        .expect("block project list");
    f.runs
        .initialize_with(create_watcher, Duration::from_millis(75))
        .await
        .expect("start while discovery unavailable");
    f.write("[[task]]\nid='first'\ncommand='true'\n");
    let (_, fixed) =
        f.db.write(|tx| tx.execute_batch("UPDATE projects_projects SET added_ms=1"))
            .await
            .expect("restore project list");
    let change = timeout(Duration::from_secs(3), changes.recv()).await;
    f.runs.shutdown().await;
    assert!(matches!(change, Ok(Some(HubMessage::Event { rev, .. })) if rev == fixed + 1));
}
