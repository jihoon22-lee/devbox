use super::*;
use devbox_runtime::{DefineRun, RunDef, SaveTo, TaskDef};

fn id() -> String {
    Uuid::new_v4().to_string()
}

async fn prepared(home: &std::path::Path) -> (Arc<Services>, WorkflowRun, AutomationRequest) {
    let s = crate::build_services_for_test(home);
    s.paths.ensure_dirs().expect("temporary state");
    std::fs::write(s.paths.instance_config_dir.join("env"), "").expect("owned environment");
    let dir = home.join("owned");
    std::fs::create_dir(&dir).expect("owned");
    crate::test_repo::git(&dir, &["init", "--template=", "-q", "-b", "main"]);
    crate::test_repo::git(&dir, &["commit", "-qm", "base", "--allow-empty"]);
    let p = s
        .projects
        .add(devbox_projects::AddProject {
            path: dir.display().to_string(),
        })
        .await
        .expect("owned project");
    s.runs
        .define(DefineRun {
            owner: None,
            project_id: Some(p.id.clone()),
            expected: None,
            expect: None,
            def: RunDef::Task(TaskDef {
                id: "check".into(),
                command: "true".into(),
                ..Default::default()
            }),
            save_to: SaveTo::ThisPc,
        })
        .await
        .expect("definition");
    let mut d = super::super::tests::sample();
    d.steps[0].action = A::Check {
        project_id: p.id,
        definition: "check".into(),
        agent_step: None,
    };
    let d = save(&s, d).await.expect("save");
    let view = preview::inspect(&s, &d.id).await.expect("preview");
    let run = start(
        &s,
        StartWorkflow {
            id: d.id,
            request_id: id(),
            expect: view.expect,
        },
    )
    .await
    .expect("start");
    let a = AutomationRequest {
        id: id(),
        scope: AutomationScope::Workflow {
            run: run.id.clone(),
            change: run.change,
            steps: vec!["review".into()],
        },
        expires_ms: crate::now_ms() + 600_000,
        not_before_ms: None,
        max_calls: 3,
        allow_transfer: false,
    };
    (s, run, a)
}

async fn review(s: &Services, p: &AutomationRequest) -> AutomationApproval {
    let view = inspect(s, p.clone()).await.expect("review");
    assert_eq!(view.request, *p);
    AutomationApproval {
        request: p.clone(),
        expect: view.expect,
    }
}

#[tokio::test]
async fn a_lost_grant_response_is_looked_up_and_a_restart_never_reissues_it() {
    let home = tempfile::tempdir().expect("owned home");
    let (s, run, p) = prepared(home.path()).await;
    let approval = review(&s, &p).await;
    assert_eq!(
        s.workflows
            .store
            .automation_status()
            .await
            .expect("initial")
            .active,
        0
    );
    assert!(
        s.workflows
            .store
            .active_grants()
            .await
            .expect("off")
            .is_empty()
    );
    let first = approve(&s, approval.clone()).await.expect("granted");
    assert_eq!(first.phase, Phase::Armed);
    assert_eq!(
        first,
        approve(&s, approval.clone()).await.expect("duplicate ack")
    );
    assert_eq!(s.workflows.store.in_flight().await.expect("no dispatch"), 0);
    let mut other = approval.clone();
    other.request.max_calls = 1;
    assert!(approve(&s, other).await.is_err());
    background::recover(&s).await.expect("recovery");
    let seen = approve(&s, approval).await.expect("replay");
    assert_eq!(seen.phase, Phase::Held);
    assert_eq!(seen.reason, Some(Reason::Restarted));
    assert!(seen.deliveries.is_empty());
    assert_eq!(
        s.workflows.store.get(&run.id).await.expect("paused").state,
        State::Paused
    );
    assert!(
        s.workflows
            .store
            .active_grants()
            .await
            .expect("none")
            .is_empty()
    );
}

#[tokio::test]
async fn a_branch_change_after_grant_is_held_before_any_request_or_command() {
    let home = tempfile::tempdir().expect("owned home");
    let (s, run, p) = prepared(home.path()).await;
    let approval = review(&s, &p).await;
    let mut changed = approval.clone();
    changed.request.max_calls = 1;
    assert!(approve(&s, changed).await.is_err());
    approve(&s, approval).await.expect("grant");
    crate::test_repo::git(&home.path().join("owned"), &["switch", "-qc", "other"]);
    schedule::tick(&s).await.expect("blocked");
    let g = s.workflows.store.grant(&p.id).await.expect("blocked");
    assert_eq!(g.phase, Phase::Held);
    assert!(g.deliveries.is_empty());
    assert_eq!(s.workflows.store.get(&run.id).await.expect("same"), run);
}

#[tokio::test]
async fn user_can_revoke_a_future_schedule_without_starting_anything() {
    let home = tempfile::tempdir().expect("owned home");
    let (s, run, mut p) = prepared(home.path()).await;
    p.not_before_ms = Some(crate::now_ms() + 300_000);
    let approval = review(&s, &p).await;
    let first = approve(&s, approval).await.expect("grant");
    assert!(schedule::tick(&s).await.expect("later").is_some());
    let wrong = RevokeAutomation {
        id: first.id.clone(),
        expect: 0,
    };
    assert!(revoke(&s, wrong).await.is_err());
    let released = revoke(
        &s,
        RevokeAutomation {
            id: first.id,
            expect: first.version,
        },
    )
    .await
    .expect("revoke");
    assert_eq!(released.phase, Phase::Revoked);
    assert!(schedule::tick(&s).await.expect("off").is_none());
    assert_eq!(
        s.workflows.store.get(&run.id).await.expect("unchanged"),
        run
    );
}

#[tokio::test]
async fn one_broken_approval_does_not_prevent_another_workflow_from_recovering() {
    let home = tempfile::tempdir().expect("owned");
    let (s, run, p) = prepared(home.path()).await;
    approve(&s, review(&s, &p).await).await.expect("grant");
    let peer = save(&s, super::super::tests::sample())
        .await
        .expect("other");
    let view = preview::inspect(&s, &peer.id).await.expect("preview");
    let other = start(
        &s,
        StartWorkflow {
            id: peer.id,
            request_id: id(),
            expect: view.expect,
        },
    )
    .await
    .expect("other run");
    s.db.write(|tx| tx.execute("UPDATE workflow_grants SET body='{}'", []))
        .await
        .expect("damage");
    background::recover(&s).await.expect("isolated");
    let rows = s.workflows.store.live().await.expect("unrelated");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, other.id);
    assert_ne!(rows[0].id, run.id);
    assert_eq!(rows[0].state, State::Paused);
    assert!(
        s.workflows
            .store
            .active_grants()
            .await
            .expect("no active")
            .is_empty()
    );
}

async fn claimed(s: &Services, mut run: WorkflowRun, p: &AutomationRequest) -> (WorkflowRun, Uuid) {
    let g = approve(s, review(s, p).await).await.expect("grant");
    let Signal::Due(event) = predecessors::workflow_signal(s, &g, &run, 0)
        .await
        .expect("step")
    else {
        panic!("missing trigger")
    };
    let id = Uuid::new_v4();
    let row = &mut run.steps[0];
    row.state = S::Dispatching;
    row.cause = Some(event);
    row.request_id = Some(id.to_string());
    let issued = s
        .workflows
        .store
        .claim_auto(run, g, 0, crate::now_ms())
        .await
        .expect("recorded");
    (issued, id)
}

#[tokio::test]
async fn a_marker_persists_before_the_domain_call_and_refuses_a_replayed_cause() {
    let home = tempfile::tempdir().expect("owned");
    let (s, run, p) = prepared(home.path()).await;
    let (run, id) = claimed(&s, run, &p).await;
    let cause = run.steps[0].cause.as_deref().expect("cause");
    assert!(!journal::duplicate(&s, cause).await.expect("no marker"));
    schedule::admit(&s, &run, 0, id).await.expect("one");
    assert!(journal::duplicate(&s, cause).await.expect("written"));
    assert!(schedule::admit(&s, &run, 0, id).await.is_err());
    background::recover(&s).await.expect("restart");
    assert_eq!(
        s.workflows.store.grant(&p.id).await.expect("receipt").phase,
        Phase::Unconfirmed
    );
    assert!(schedule::admit(&s, &run, 0, id).await.is_err());
}

#[tokio::test]
async fn a_refusal_before_handoff_does_not_leave_an_unresolved_delivery_slot() {
    let home = tempfile::tempdir().expect("owned");
    let (s, run, p) = prepared(home.path()).await;
    let (run, id) = claimed(&s, run, &p).await;
    std::fs::write(
        s.paths.state_dir.join("automatic-deliveries"),
        b"not a directory",
    )
    .expect("deny marker");
    dispatch::perform(&s, &run, 0, id).await;
    let result = s.workflows.store.get(&run.id).await.expect("saved");
    assert_eq!(result.steps[0].state, S::Failure);
    assert_eq!(s.workflows.store.in_flight().await.expect("none"), 0);
    assert!(
        condition::execution(&s, &id.simple().to_string())
            .await
            .is_err()
    );
    assert!(
        s.workflows
            .store
            .active_grants()
            .await
            .expect("no retries")
            .is_empty()
    );
}

#[tokio::test]
async fn the_next_independent_step_waits_until_the_first_request_has_been_admitted() {
    let home = tempfile::tempdir().expect("owned");
    let (s, run, mut p) = prepared(home.path()).await;
    let mut d = run.definition.clone();
    d.id = id();
    d.version = 0;
    d.steps[1] = WorkflowStep {
        id: "other".into(),
        ..d.steps[0].clone()
    };
    let d = save(&s, d).await.expect("two");
    let view = preview::inspect(&s, &d.id).await.expect("preview");
    let parallel = start(
        &s,
        StartWorkflow {
            id: d.id,
            request_id: id(),
            expect: view.expect,
        },
    )
    .await
    .expect("new");
    p.scope = Scope::Workflow {
        run: parallel.id.clone(),
        change: parallel.change,
        steps: vec!["review".into(), "other".into()],
    };
    let (first, _) = claimed(&s, parallel, &p).await;
    let grant = s.workflows.store.grant(&p.id).await.expect("claimed");
    assert_eq!(schedule::slot(&grant, &first), None);
    crate::test_repo::git(&home.path().join("owned"), &["switch", "-qc", "other"]);
    schedule::tick(&s).await.expect("wait for previous");
    assert_eq!(
        s.workflows
            .store
            .grant(&p.id)
            .await
            .expect("still valid")
            .phase,
        Phase::Armed
    );
}
