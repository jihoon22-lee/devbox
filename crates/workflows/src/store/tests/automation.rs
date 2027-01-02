use super::*;
use crate::{AutomationPhase as Phase, AutomationReason as Reason, StepState as S};
use std::time::{SystemTime, UNIX_EPOCH};

mod idle;
mod recovery;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64
}

fn direct(now: i64) -> AutomationPreview {
    let mut d = definition();
    d.steps[0].id = "follow".into();
    d.version = 1;
    let mut run = start(&d);
    run.id = d.id.clone();
    run.created_ms = now;
    run.updated_ms = now;
    AutomationPreview {
        request: AutomationRequest {
            id: d.id,
            scope: AutomationScope::Task {
                task: "target".into(),
                instruction: "검토 요청".into(),
                trigger: AutomationTrigger::AtTime {},
            },
            expires_ms: now + 60_000,
            not_before_ms: Some(now + 1000),
            max_calls: 1,
            allow_transfer: false,
        },
        run,
        observation: AutomationObservation {
            key: "a".repeat(64),
            point: now + 1000,
            detail: "지정한 시각".into(),
        },
        expect: "b".repeat(64),
        now_ms: now,
    }
}

async fn workflow(store: &WorkflowStore, time: i64, count: usize) -> AutomationPreview {
    let mut d = definition();
    for i in 1..count {
        let mut step = d.steps[0].clone();
        step.id = format!("another{i}");
        if let WorkflowAction::FollowUp { task, .. } = &mut step.action {
            *task = format!("other{i}");
        }
        d.steps.push(step);
    }
    let d = store.save(d).await.expect("save");
    let run = store.create(start(&d)).await.expect("create");
    let mut preview = direct(time);
    preview.request.scope = AutomationScope::Workflow {
        run: run.id.clone(),
        change: run.change,
        steps: run.steps.iter().map(|s| s.step.clone()).collect(),
    };
    preview.request.max_calls = count.min(3) as u32;
    preview.request.not_before_ms = None;
    preview.observation.point = 0;
    preview.run = run;
    preview
}

fn claim(run: &WorkflowRun, index: usize, cause: &str) -> WorkflowRun {
    let mut next = run.clone();
    let row = &mut next.steps[index];
    row.state = S::Dispatching;
    row.request_id = Some(key());
    row.cause = Some(format!("auto-{}", cause.repeat(64)));
    next
}

fn revoke(g: &AutomationGrant) -> RevokeAutomation {
    RevokeAutomation {
        id: g.id.clone(),
        expect: g.version,
    }
}

async fn permitted(store: &WorkflowStore, run: &WorkflowRun, index: usize) -> bool {
    let permit = DeliveryPermit::for_claim(run, index).expect("dispatch");
    assert!(permit.automatic());
    store
        .db
        .read(move |tx| permit.permits(tx))
        .await
        .expect("check")
}

#[tokio::test]
async fn approval_is_atomic_and_cannot_rearm_or_overwrite_a_recipe() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let first = direct(t);
    let second = direct(t);
    let (a, b) = tokio::join!(
        store.approve(first.clone(), "daemon".into(), t),
        store.approve(second.clone(), "daemon".into(), t)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let chosen = if a.is_ok() { first } else { second };
    let g = a.or(b).expect("one grant");
    assert_eq!((g.phase, g.version, g.used), (Phase::Armed, 1, 0));
    assert_eq!(store.live().await.expect("one synthetic run").len(), 1);
    assert!(
        store
            .list(all())
            .await
            .expect("list")
            .definitions
            .is_empty()
    );
    let mut recipe = chosen.run.definition.clone();
    recipe.version = 0;
    assert!(store.save(recipe).await.is_err());
    let mut manual = chosen.run.clone();
    dispatch(&mut manual, &key());
    assert!(store.update(manual, t).await.is_err());
    let mut altered = chosen.clone();
    altered.expect = "c".repeat(64);
    assert!(store.approve(altered, "daemon".into(), t).await.is_err());
    let closed = store.revoke(revoke(&g), t + 1).await.expect("stop");
    assert_eq!(closed.phase, Phase::Revoked);
    let run = store.get(&g.run_id).await.expect("cancelled");
    assert_eq!(
        (run.state, run.steps[0].state),
        (WorkflowState::Cancelled, S::Skipped)
    );
    assert!(store.live().await.expect("no live slot").is_empty());
    assert_eq!(
        store
            .approve(chosen, "daemon".into(), t + 2)
            .await
            .expect("replay only"),
        closed
    );
}

#[tokio::test]
async fn a_fresh_snapshot_is_required_for_both_approval_and_dispatch() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 100;
    let p = workflow(&store, t, 2).await;
    let mut other = p.clone();
    other.run.bindings[0].marker = "c".repeat(64);
    assert!(store.approve(other, "daemon".into(), t).await.is_err());
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let mut forged = g.clone();
    forged.daemon_id = "new".into();
    let candidate = claim(&p.run, 0, "c");
    assert!(store.update(candidate.clone(), t).await.is_err());
    assert!(
        store
            .claim_auto(candidate.clone(), forged, 0, t)
            .await
            .is_err()
    );
    let second = claim(&p.run, 1, "d");
    let (a, b) = tokio::join!(
        store.claim_auto(candidate, g.clone(), 0, t),
        store.claim_auto(second, g.clone(), 1, t)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let first = a.or(b).expect("one transition");
    let slot = first
        .steps
        .iter()
        .position(|p| p.state == S::Awaiting)
        .expect("still pending");
    let fresh = store
        .grant_for_run(&first.id)
        .await
        .expect("grant")
        .expect("active");
    assert_eq!(
        (fresh.used, fresh.version, fresh.deliveries.len()),
        (1, 2, 1)
    );
    assert!(store.revoke(revoke(&g), t + 1).await.is_err());
    let second = store
        .claim_auto(claim(&first, slot, "e"), fresh, slot, t + 1)
        .await
        .expect("sibling");
    assert!(permitted(&store, &second, 0).await && permitted(&store, &second, 1).await);
    let mut paused = second.clone();
    paused.state = WorkflowState::Paused;
    let mut paused = store.update(paused, t + 2).await.expect("pause");
    paused.state = WorkflowState::Active;
    store.update(paused, t + 3).await.expect("resume");
    assert!(!permitted(&store, &second, 0).await && !permitted(&store, &second, 1).await);
    assert_eq!(
        store.grant(&g.id).await.expect("held").reason,
        Some(Reason::Paused)
    );
}

#[tokio::test]
async fn clocks_are_verified_at_claim_and_again_inside_the_admitting_domain() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 100_000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("approve");
    let next = claim(&p.run, 0, "1");
    for when in [t - 1, t + 999, p.request.expires_ms] {
        assert!(
            store
                .claim_auto(next.clone(), g.clone(), 0, when)
                .await
                .is_err()
        );
    }
    let claimed = store
        .claim_auto(next, g, 0, t + 1000)
        .await
        .expect("due when claimed");
    assert!(!permitted(&store, &claimed, 0).await);
}

#[tokio::test]
async fn reset_requires_a_live_exact_grant_and_revocation_keeps_the_late_receipt() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut p = direct(t);
    p.request.not_before_ms = None;
    if let AutomationScope::Task { trigger, .. } = &mut p.request.scope {
        *trigger = AutomationTrigger::UsageReset {};
    }
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let next = claim(&p.run, 0, "3");
    assert!(
        store
            .claim_auto(next.clone(), g.clone(), 0, t + 999)
            .await
            .is_err()
    );
    let mut run = store
        .claim_auto(next, g.clone(), 0, t + 1000)
        .await
        .expect("reset observed");
    let permit = DeliveryPermit::for_claim(&run, 0).expect("permit");
    assert_eq!(
        store
            .db
            .read(move |tx| Ok(permit.condition(tx)?.and_then(|c| c.reset_ms)))
            .await
            .expect("verified reset"),
        Some(t + 1000)
    );
    let active = store.grant(&g.id).await.expect("armed");
    store
        .revoke(revoke(&active), t + 1001)
        .await
        .expect("revoke");
    assert!(!permitted(&store, &run, 0).await);
    assert_eq!(
        store.automation_status().await.expect("status").executing,
        1
    );
    run.steps[0].state = S::Failure;
    settle(&mut run);
    store.update(run, t + 1002).await.expect("actual refusal");
    let old = store.grant(&g.id).await.expect("recorded");
    assert_eq!(
        (old.phase, old.used, old.deliveries[0].state),
        (Phase::Revoked, 1, S::Failure)
    );
    assert_eq!(
        store
            .automation_status()
            .await
            .expect("recovered")
            .executing,
        0
    );
}

#[tokio::test]
async fn a_duplicate_event_across_runs_cannot_be_replayed_after_restart() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let mut run = store
        .claim_auto(claim(&p.run, 0, "e"), g.clone(), 0, t + 1000)
        .await
        .expect("claim");
    run.steps[0].state = S::Running;
    run.steps[0].task = Some("target".into());
    let mut run = store.update(run, t + 1001).await.expect("admitted");
    assert_eq!(
        store.grant(&g.id).await.expect("spent").phase,
        Phase::Consumed
    );
    run.steps[0].state = S::Unconfirmed;
    settle(&mut run);
    store.update(run, t + 1002).await.expect("unknown");
    drop(store);
    let store = open(dir.path());
    let old = store.grant(&g.id).await.expect("retained");
    assert_eq!(
        (old.phase, old.deliveries[0].state),
        (Phase::Unconfirmed, S::Unconfirmed)
    );
    assert_eq!(
        store.automation_status().await.expect("status").uncertain,
        1
    );
    let p = workflow(&store, t, 1).await;
    let fresh = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    assert!(matches!(
        store
            .claim_auto(claim(&p.run, 0, "e"), fresh.clone(), 0, t + 1)
            .await,
        Err(devbox_protocol::Fail::Domain(WorkflowError::Changed))
    ));
    assert_eq!(store.grant(&fresh.id).await.expect("unchanged"), fresh);
    assert_eq!(store.get(&p.run.id).await.expect("unchanged"), p.run);
}

#[tokio::test]
async fn calls_are_charged_on_claim_and_manual_intervention_stops_further_automation() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut p = workflow(&store, t, 2).await;
    p.request.max_calls = 1;
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let mut first = store
        .claim_auto(claim(&p.run, 0, "b"), g.clone(), 0, t)
        .await
        .expect("first");
    first.steps[0].state = S::Failure;
    settle(&mut first);
    let first = store.update(first, t + 1).await.expect("failure");
    let current = store.grant(&g.id).await.expect("charged");
    assert_eq!(current.used, 1);
    let mut second = claim(&first, 1, "d");
    assert!(matches!(
        store.claim_auto(second.clone(), current, 1, t + 2).await,
        Err(devbox_protocol::Fail::Domain(WorkflowError::Limit))
    ));
    second.steps[1].cause = Some("user".into());
    store.update(second, t + 2).await.expect("manual");
    let held = store.grant(&g.id).await.expect("held");
    assert_eq!((held.phase, held.reason), (Phase::Held, Some(Reason::User)));
    assert_eq!((held.used, held.deliveries.len()), (1, 1));
}

#[tokio::test]
async fn task_history_uses_the_approval_cursor_and_includes_workflow_step_owners() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let old = store.approve(p, "daemon".into(), t).await.expect("first");
    let p = workflow(&store, t + 1, 1).await;
    let recent = store
        .approve(p, "daemon".into(), t + 1)
        .await
        .expect("second");
    let mut q = AutomationQuery {
        run_id: None,
        task: Some("target".into()),
        before: None,
    };
    let page = store.grants(q.clone()).await.expect("page");
    let status = store.automation_status().await.expect("status");
    assert_eq!((page.items.len(), page.rev), (2, status.rev));
    assert_eq!(page.items[0].id, recent.id);
    q.before = Some(recent.id.clone());
    assert_eq!(
        store.grants(q).await.expect("older").items,
        vec![old.clone()]
    );
    store
        .finish_grant(&old.id, old.version, Phase::Held, Reason::Restarted, t + 2)
        .await
        .expect("stop");
    assert_eq!(store.active_grants().await.expect("active"), vec![recent]);
}

#[tokio::test]
async fn broken_proof_never_admits_a_delivery_or_blocks_an_unrelated_grant() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let run = store
        .claim_auto(claim(&p.run, 0, "c"), g, 0, t + 1000)
        .await
        .expect("claim");
    store
        .db
        .write(|tx| tx.execute("UPDATE workflow_grants SET body='{}'", []))
        .await
        .expect("damage");
    let permit = DeliveryPermit::for_claim(&run, 0).expect("permit");
    assert!(!matches!(
        store.db.read(move |tx| permit.permits(tx)).await,
        Ok(true)
    ));
    let p = workflow(&store, t, 1).await;
    let healthy = p.run.clone();
    let good = store.approve(p, "daemon".into(), t).await.expect("other");
    assert_eq!(store.live().await.expect("recover others"), vec![healthy]);
    assert_eq!(store.in_flight().await.expect("retain the claim"), 1);
    let page = store
        .grants(AutomationQuery {
            run_id: None,
            task: Some("target".into()),
            before: None,
        })
        .await
        .expect("healthy history");
    assert_eq!(page.items, vec![good.clone()]);
    assert_eq!(
        store.active_grants().await.expect("only healthy"),
        vec![good]
    );
}

#[tokio::test]
async fn receiving_domain_can_verify_the_original_prerequisite_inside_its_writer() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut p = direct(t);
    if let AutomationScope::Task { trigger, .. } = &mut p.request.scope {
        *trigger = AutomationTrigger::Prerequisite {
            task: "source".into(),
        };
    }
    p.observation.point = 0;
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let run = store
        .claim_auto(claim(&p.run, 0, "3"), g, 0, t + 1000)
        .await
        .expect("claimed");
    let proof = DeliveryPermit::for_claim(&run, 0).expect("proof");
    let pair = store
        .db
        .read(move |tx| Ok(proof.condition(tx)?.and_then(|c| c.prerequisite)))
        .await
        .expect("source");
    assert_eq!(pair, Some(("source".into(), p.observation.key)));
}

#[tokio::test]
async fn an_automatic_delegation_receipt_carries_the_child_cursor_and_exact_event_into_the_writer()
{
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut p = direct(t);
    if let AutomationScope::Task { trigger, .. } = &mut p.request.scope {
        *trigger = AutomationTrigger::Delegation {
            child: "child".into(),
        };
    }
    p.observation.point = 41;
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let run = store
        .claim_auto(claim(&p.run, 0, "1"), g, 0, t + 1000)
        .await
        .expect("receipt");
    let proof = DeliveryPermit::for_claim(&run, 0).expect("permit");
    let guard = store
        .db
        .read(move |tx| proof.condition(tx))
        .await
        .expect("read")
        .expect("still authorized");
    assert_eq!(
        guard.delegation,
        Some(DelegationCondition {
            child: "child".into(),
            point: 41,
            accepted_ms: t,
            cause: format!("auto-{}", "1".repeat(64))
        })
    );
    assert!(guard.prerequisite.is_none() && guard.reset_ms.is_none());
}
