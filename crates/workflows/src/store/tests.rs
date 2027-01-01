use super::*;
use devbox_core::HubMessage;
use std::path::Path;

mod automation;

fn key() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn open(path: &Path) -> WorkflowStore {
    WorkflowStore::new(
        Db::open(
            &path.join("work.db"),
            &path.join("backups"),
            "test",
            MIGRATIONS,
        )
        .expect("open"),
        Arc::new(Hub::new()),
    )
}
fn definition() -> WorkflowDefinition {
    WorkflowDefinition {
        id: key(),
        version: 0,
        name: "승인 대기".into(),
        steps: vec![WorkflowStep {
            id: "send".into(),
            label: "알림".into(),
            needs: vec![],
            action: WorkflowAction::FollowUp {
                task: "target".into(),
                instruction: "검토 요청".into(),
                share: vec![],
            },
        }],
    }
}
fn start(d: &WorkflowDefinition) -> WorkflowRun {
    let bindings = d
        .steps
        .iter()
        .map(|s| WorkflowBinding {
            step: s.id.clone(),
            marker: "a".repeat(64),
            project_id: None,
            path: None,
            branch: None,
            profile: None,
            model: None,
            permission: None,
            detail: "확인".into(),
        })
        .collect();
    new_run(key(), d.clone(), bindings, 10)
}
fn dispatch(run: &mut WorkflowRun, request: &str) {
    let row = &mut run.steps[0];
    row.state = StepState::Dispatching;
    row.request_id = Some(request.into());
    row.cause = Some("manual".into());
    row.task = Some("target".into());
}
fn all() -> WorkflowQuery {
    WorkflowQuery {
        task: None,
        before: None,
    }
}

#[tokio::test]
async fn stale_edits_and_duplicate_starts_do_not_publish_or_mutate_the_frozen_version() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let mut events = store.hub.subscribe("workflows.changed");
    let draft = definition();
    let original = store.save(draft.clone()).await.expect("definition");
    assert_eq!(original.version, 1);
    let initial = start(&original);
    let created = store.create(initial.clone()).await.expect("created");
    let mut edited = original.clone();
    edited.name = "새 이름".into();
    let latest = store.save(edited).await.expect("edited");
    assert_eq!(latest.version, 2);
    let before = store.list(all()).await.expect("list");
    for id in [&original.id, &created.id, &latest.id] {
        let Some(HubMessage::Event { payload, .. }) = events.recv().await else {
            panic!("event")
        };
        assert_eq!(
            serde_json::from_str::<WorkflowChanged>(&payload)
                .expect("event")
                .id,
            *id
        );
    }
    assert!(store.save(original.clone()).await.is_err());
    assert!(store.create(start(&original)).await.is_err());
    assert_eq!(store.create(initial).await.expect("same receipt"), created);
    assert_eq!(store.list(all()).await.expect("stable"), before);
    assert_eq!(before.runs[0].definition.name, original.name);
    assert_eq!(before.definitions[0].name, latest.name);
    assert_eq!(before.runs[0].awaiting, 1);
    let old = store
        .revision(WorkflowRevision {
            id: original.id.clone(),
            version: 1,
        })
        .await
        .expect("archive");
    assert_eq!(old, original);
    assert_eq!(
        store.get(&created.id).await.expect("snapshot").definition,
        original
    );
    assert_eq!(store.definition(&latest.id).await.expect("latest"), latest);
}

#[tokio::test]
async fn unique_claim_survives_restart_and_recovery_cannot_reissue_or_replace_it() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let d = store.save(definition()).await.expect("definition");
    let input = start(&d);
    let initial = store.create(input.clone()).await.expect("first");
    let mut claim = initial.clone();
    let request = key();
    dispatch(&mut claim, &request);
    let claimed = store.update(claim, 20).await.expect("claim");
    assert_eq!(claimed.change, 2);
    drop(store);
    let store = open(dir.path());
    assert_eq!(store.live().await.expect("recover"), vec![claimed.clone()]);
    assert_eq!(store.create(input).await.expect("receipt"), claimed);
    assert!(store.update(initial, 25).await.is_err());
    let mut other = store.create(start(&d)).await.expect("another");
    dispatch(&mut other, &request);
    assert!(store.update(other.clone(), 30).await.is_err());
    assert_eq!(store.get(&other.id).await.expect("rolled back").change, 1);
    let mut resolved = claimed.clone();
    resolved.steps[0].state = StepState::Running;
    resolved.steps[0].attempt_id = Some("attempt".into());
    let mut swapped = resolved.clone();
    swapped.steps[0].request_id = Some(key());
    assert!(store.update(swapped, 30).await.is_err());
    let mut resolved = store.update(resolved, 30).await.expect("observe");
    resolved.steps[0].state = StepState::Success;
    settle(&mut resolved);
    let done = store.update(resolved, 40).await.expect("success");
    assert_eq!(done.state, WorkflowState::Completed);
    let receipt = store
        .db
        .read(|tx| {
            tx.query_row("SELECT body FROM workflow_deliveries", [], |r| {
                r.get::<_, String>(0)
            })
        })
        .await
        .expect("receipt");
    assert_eq!(
        serde_json::from_str::<WorkflowProgress>(&receipt).expect("row"),
        done.steps[0]
    );
    let list = store
        .list(WorkflowQuery {
            task: Some("target".into()),
            before: None,
        })
        .await
        .expect("filter");
    assert_eq!(list.runs.len(), 2);
    assert_eq!(list.runs[0].id, done.id);
    assert!(
        store
            .list(WorkflowQuery {
                task: Some("unrelated".into()),
                before: None
            })
            .await
            .expect("filter")
            .runs
            .is_empty()
    );
}

#[tokio::test]
async fn incomplete_bindings_mutated_metadata_and_inconsistent_receipts_fail_closed() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let d = store.save(definition()).await.expect("definition");
    let mut incomplete = start(&d);
    incomplete.bindings.clear();
    assert!(store.create(incomplete).await.is_err());
    let mut run = store.create(start(&d)).await.expect("initial");
    let mut altered = run.clone();
    altered.bindings[0].marker = "b".repeat(64);
    assert!(store.update(altered, 20).await.is_err());
    run.steps[0].state = StepState::Dispatching;
    assert!(store.update(run.clone(), 20).await.is_err());
    dispatch(&mut run, &key());
    let stored = store.update(run, 25).await.expect("claim");
    store
        .db
        .write(|tx| tx.execute("UPDATE workflow_deliveries SET body='{}'", []))
        .await
        .expect("damage");
    assert!(store.get(&stored.id).await.is_err());
    assert!(store.live().await.expect("skip damaged receipt").is_empty());
    assert_eq!(store.in_flight().await.expect("count claim"), 1);
    assert_eq!(
        store.list(all()).await.expect("header").runs[0].state,
        WorkflowState::Unconfirmed
    );
    assert!(store.update(stored, 30).await.is_err());
}

#[tokio::test]
async fn paused_and_unconfirmed_runs_remain_live_without_releasing_pending_work() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let d = store.save(definition()).await.expect("definition");
    let mut run = store.create(start(&d)).await.expect("run");
    dispatch(&mut run, &key());
    let mut claimed = store.update(run, 20).await.expect("claim");
    claimed.state = WorkflowState::Paused;
    let mut paused = store.update(claimed, 30).await.expect("pause");
    paused.steps[0].state = StepState::Unconfirmed;
    paused.state = WorkflowState::Unconfirmed;
    let mut uncertain = store.update(paused, 40).await.expect("uncertain");
    for _ in 0..15 {
        store.create(start(&d)).await.expect("capacity");
    }
    assert!(store.create(start(&d)).await.is_err());
    uncertain.state = WorkflowState::Cancelled;
    let cancelled = store.update(uncertain, 45).await.expect("cancel");
    assert!(cancelled.steps[0].request_id.is_some());
    assert_eq!(store.live().await.expect("still in flight").len(), 16);
    assert!(store.create(start(&d)).await.is_err());
    assert_eq!(store.in_flight().await.expect("count"), 1);
    let mut resolved = cancelled.clone();
    resolved.steps[0].state = StepState::Unknown;
    let ended = store
        .update(resolved, 46)
        .await
        .expect("confirmed interruption");
    assert_eq!(ended.state, WorkflowState::Cancelled);
    assert_eq!(ended.steps[0].request_id, cancelled.steps[0].request_id);
    assert_eq!(store.in_flight().await.expect("released"), 0);
    assert_eq!(store.live().await.expect("other live").len(), 15);
    store.create(start(&d)).await.expect("space released");
}

#[tokio::test]
async fn cancellation_keeps_the_original_claim_and_accepts_only_its_late_receipt() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let mut d = definition();
    d.steps.push(WorkflowStep {
        id: "archive".into(),
        label: "기록".into(),
        needs: vec![WorkflowEdge {
            step: "send".into(),
            on: WorkflowWhen::Settled,
        }],
        action: WorkflowAction::Record {
            share: vec!["send".into()],
        },
    });
    let saved = store.save(d).await.expect("save");
    let initial = start(&saved);
    let mut launched = store.create(initial.clone()).await.expect("run");
    dispatch(&mut launched, &key());
    launched.steps[0].task = None;
    let mut claimed = store.update(launched, 11).await.expect("dispatching");
    claimed.state = WorkflowState::Cancelled;
    claimed.steps[1].state = StepState::Skipped;
    let mut late = store.update(claimed, 12).await.expect("cancel");
    assert_eq!(
        store.live().await.expect("retain dispatch"),
        vec![late.clone()]
    );
    assert_eq!(store.in_flight().await.expect("reserved"), 1);
    late.steps[0].task = Some("target".into());
    late.steps[0].state = StepState::Running;
    let mut late = store.update(late, 13).await.expect("linked");
    assert_eq!(
        store.live().await.expect("retain running"),
        vec![late.clone()]
    );
    late.steps[0].state = StepState::Success;
    let mut observed = store.update(late, 14).await.expect("observed");
    assert!(store.live().await.expect("retired").is_empty());
    assert_eq!(store.create(initial).await.expect("receipt"), observed);
    assert_eq!(observed.steps[1].state, StepState::Skipped);
    assert!(observed.steps[1].draft.is_none());
    observed.state = WorkflowState::Active;
    assert!(store.update(observed, 15).await.is_err());
}

#[tokio::test]
async fn oversized_bodies_and_drafts_never_enter_recovery() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let d = store.save(definition()).await.expect("definition");
    let mut run = store.create(start(&d)).await.expect("run");
    run.steps[0].draft = Some("a".repeat(16 * 1024 + 1));
    assert!(matches!(admission::check(&run), Err(WorkflowError::Limit)));
    store
        .db
        .write(|tx| {
            tx.execute(
                "UPDATE workflow_runs SET body=?1",
                [" ".repeat(MAX_RUN + 1)],
            )
        })
        .await
        .expect("fixture");
    assert!(store.get(&run.id).await.is_err());
    assert!(store.live().await.expect("skip oversized").is_empty());
    assert_eq!(
        store.list(all()).await.expect("oversized header").runs[0].state,
        WorkflowState::Unconfirmed
    );
}

#[tokio::test]
async fn one_corrupt_run_does_not_block_recovery_or_release_its_claim() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let definition = store.save(definition()).await.expect("definition");
    let mut bad = store.create(start(&definition)).await.expect("first");
    dispatch(&mut bad, &key());
    let bad = store.update(bad, 12).await.expect("first delivery");
    let mut good = store.create(start(&definition)).await.expect("second");
    dispatch(&mut good, &key());
    let mut good = store.update(good, 13).await.expect("second delivery");
    let broken = bad.id.clone();
    store
        .db
        .write(move |tx| {
            tx.execute("UPDATE workflow_runs SET body='{' WHERE id=?1", [&broken])?;
            tx.execute(
                "UPDATE workflow_deliveries SET state='unreadable' WHERE run_id=?1",
                [broken],
            )
        })
        .await
        .expect("damage");
    drop(store);
    let store = open(dir.path());
    assert_eq!(
        store.live().await.expect("only readable"),
        vec![good.clone()]
    );
    assert!(store.in_flight().await.expect("conservative") >= 2);
    let page = store.list(all()).await.expect("healthy rows are listed");
    assert_eq!(page.runs.len(), 2);
    assert_eq!(page.runs[0].state, WorkflowState::Active);
    assert_eq!(page.runs[1].id, bad.id);
    assert_eq!(page.runs[1].state, WorkflowState::Unconfirmed);
    assert_eq!(page.runs[1].awaiting, 0);
    let mut another = store.create(start(&definition)).await.expect("new draft");
    dispatch(&mut another, &key());
    assert!(matches!(
        store.update(another.clone(), 14).await,
        Err(devbox_protocol::Fail::Domain(WorkflowError::Busy))
    ));
    let mut unused = store.get(&another.id).await.expect("still awaiting");
    unused.state = WorkflowState::Cancelled;
    unused.steps[0].state = StepState::Skipped;
    store.update(unused, 14).await.expect("cancel pending");
    good.state = WorkflowState::Paused;
    let mut paused = store.update(good, 14).await.expect("pause unaffected");
    paused.state = WorkflowState::Cancelled;
    let stopped = store.update(paused, 15).await.expect("cancel unaffected");
    assert_eq!(
        store.live().await.expect("cancelled but unresolved"),
        vec![stopped]
    );
    assert!(store.get(&bad.id).await.is_err());
}

#[tokio::test]
async fn cancelled_waiting_and_a_missing_receipt_are_not_confused() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let mut waiting = definition();
    waiting.steps[0].action = WorkflowAction::Wait {
        target: WorkflowWait::Task {
            id: "external".into(),
        },
    };
    let d = store.save(waiting).await.expect("waiting");
    let mut run = store.create(start(&d)).await.expect("wait");
    run.state = WorkflowState::Cancelled;
    store.update(run, 11).await.expect("cancel wait");
    assert!(store.live().await.expect("no delivery").is_empty());
    assert_eq!(store.in_flight().await.expect("wait only"), 0);
    let d = store.save(definition()).await.expect("followup");
    let mut run = store.create(start(&d)).await.expect("followup");
    dispatch(&mut run, &key());
    let mut claimed = store.update(run, 11).await.expect("dispatch");
    claimed.state = WorkflowState::Cancelled;
    let cancelled = store.update(claimed, 12).await.expect("cancel");
    store
        .db
        .write(|tx| tx.execute("DELETE FROM workflow_deliveries", []))
        .await
        .expect("damage");
    assert_eq!(
        store.in_flight().await.expect("do not release lost claim"),
        1
    );
    assert!(store.get(&cancelled.id).await.is_err());
    assert!(store.live().await.expect("unreadable").is_empty());
    assert_eq!(
        store.list(all()).await.expect("list").runs[0].state,
        WorkflowState::Unconfirmed
    );
}

#[tokio::test]
async fn pausing_cannot_be_combined_with_issuing_a_new_claim() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let d = store.save(definition()).await.expect("definition");
    let mut initial = store.create(start(&d)).await.expect("initial");
    initial.state = WorkflowState::Paused;
    let mut forbidden = initial.clone();
    dispatch(&mut forbidden, &key());
    assert!(store.update(forbidden, 11).await.is_err());
    let mut paused = store.update(initial, 12).await.expect("pause");
    paused.state = WorkflowState::Active;
    dispatch(&mut paused, &key());
    assert!(store.update(paused, 13).await.is_err());
    assert_eq!(store.in_flight().await.expect("none"), 0);
}
