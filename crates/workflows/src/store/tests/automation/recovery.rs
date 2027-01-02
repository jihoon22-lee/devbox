use super::*;

#[tokio::test]
async fn an_unselected_manual_gate_preserves_the_check_and_spends_no_calls() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 1000;
    let mut d = definition();
    d.steps[0].action = WorkflowAction::Confirm {
        question: "검사할까요?".into(),
    };
    d.steps.push(WorkflowStep {
        id: "test".into(),
        label: "검사".into(),
        needs: vec![WorkflowEdge {
            step: "send".into(),
            on: WorkflowWhen::Success,
        }],
        action: WorkflowAction::Check {
            project_id: "owner".into(),
            definition: "test".into(),
            agent_step: None,
        },
    });
    let d = store.save(d).await.expect("definition");
    let mut run = start(&d);
    run.bindings[1].project_id = Some("owner".into());
    let mut run = store.create(run).await.expect("create");
    let mut p = direct(t);
    p.run = run.clone();
    p.request.not_before_ms = None;
    p.observation.point = i64::from(run.change);
    p.request.scope = AutomationScope::Workflow {
        run: run.id.clone(),
        change: run.change,
        steps: vec!["test".into()],
    };
    let g = store
        .approve(p, "daemon".into(), t)
        .await
        .expect("select dependent check");
    run.steps[0].state = S::Success;
    settle(&mut run);
    let run = store.update(run, t + 1).await.expect("confirm gate");
    assert_eq!(store.grant(&g.id).await.expect("still armed"), g);
    let mut run = store
        .claim_auto(claim(&run, 1, "9"), g.clone(), 1, t + 2)
        .await
        .expect("automatic check");
    run.state = WorkflowState::Cancelled;
    let run = store
        .update(run, t + 3)
        .await
        .expect("cancel after claiming");
    assert_eq!(
        store.automation_status().await.expect("status").executing,
        1
    );
    let recorded = store.grant(&g.id).await.expect("retained");
    assert_eq!((recorded.phase, recorded.used), (Phase::Revoked, 0));
    assert!(!recorded.deliveries[0].model_call);
    assert_eq!(
        run.steps[1].request_id.as_ref(),
        Some(&recorded.deliveries[0].request_id)
    );
}

#[tokio::test]
async fn a_confirmed_late_receipt_clears_uncertainty_without_rearming_the_grant() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("approval");
    let mut run = store
        .claim_auto(claim(&p.run, 0, "a"), g.clone(), 0, t + 1000)
        .await
        .expect("delivery");
    run.steps[0].state = S::Unconfirmed;
    settle(&mut run);
    let mut run = store.update(run, t + 1001).await.expect("unknown");
    assert_eq!(
        store.automation_status().await.expect("pending").uncertain,
        1
    );
    run.state = WorkflowState::Paused;
    run.steps[0].task = Some("target".into());
    run.steps[0].state = S::Success;
    let done = store.update(run, t + 1002).await.expect("receipt found");
    assert_eq!(done.state, WorkflowState::Completed);
    assert!(store.live().await.expect("slot released").is_empty());
    let status = store.automation_status().await.expect("reconciled");
    assert_eq!(
        (status.active, status.executing, status.uncertain),
        (0, 0, 0)
    );
    assert_eq!(
        store.grant(&g.id).await.expect("exhausted").phase,
        Phase::Consumed
    );
}

#[tokio::test]
async fn two_simultaneous_grants_on_the_same_run_cannot_split_the_steps() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut left = workflow(&store, t, 2).await;
    let mut right = left.clone();
    right.request.id = key();
    if let AutomationScope::Workflow { steps, .. } = &mut left.request.scope {
        steps.remove(1);
    }
    if let AutomationScope::Workflow { steps, .. } = &mut right.request.scope {
        steps.remove(0);
    }
    let (a, b) = tokio::join!(
        store.approve(left.clone(), "daemon".into(), t),
        store.approve(right, "daemon".into(), t)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let off = usize::from(a.is_ok());
    let g = a.or(b).expect("one side");
    assert!(
        store
            .claim_auto(claim(&left.run, off, "9"), g.clone(), off, t + 1)
            .await
            .is_err()
    );
    assert_eq!(store.grant(&g.id).await.expect("still armed"), g);
}

#[tokio::test]
async fn a_paused_direct_task_retires_when_its_only_receipt_arrives() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let mut run = store
        .claim_auto(claim(&p.run, 0, "b"), g.clone(), 0, t + 1000)
        .await
        .expect("claim");
    run.steps[0].task = Some("target".into());
    run.steps[0].state = S::Running;
    let mut run = store.update(run, t + 1001).await.expect("working");
    run.state = WorkflowState::Paused;
    let mut run = store.update(run, t + 1002).await.expect("pause");
    assert_eq!(run.state, WorkflowState::Paused);
    run.steps[0].state = S::Failure;
    let done = store.update(run, t + 1003).await.expect("failure");
    assert_eq!(done.state, WorkflowState::Failed);
    assert!(store.live().await.expect("retired").is_empty());
    let grant = store.grant(&g.id).await.expect("preserved");
    assert_eq!(grant.deliveries[0].state, S::Failure);
    assert_eq!(grant.used, 1);
}

#[tokio::test]
async fn a_manual_receipt_in_doubt_holds_later_authority_without_an_automatic_warning() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut d = definition();
    d.steps.push(WorkflowStep {
        id: "later".into(),
        label: "다음 작업".into(),
        needs: vec![WorkflowEdge {
            step: "send".into(),
            on: WorkflowWhen::Success,
        }],
        action: WorkflowAction::FollowUp {
            task: "another".into(),
            instruction: "검토".into(),
            share: vec![],
        },
    });
    let d = store.save(d).await.expect("definition");
    let mut run = store.create(start(&d)).await.expect("create");
    let mut p = direct(t);
    p.run = run.clone();
    p.request.not_before_ms = None;
    p.observation.point = i64::from(run.change);
    p.request.scope = AutomationScope::Workflow {
        run: run.id.clone(),
        change: run.change,
        steps: vec!["later".into()],
    };
    let g = store
        .approve(p, "daemon".into(), t)
        .await
        .expect("select later step");
    dispatch(&mut run, &key());
    let mut run = store.update(run, t + 1).await.expect("manual");
    run.steps[0].state = S::Unconfirmed;
    settle(&mut run);
    let mut run = store.update(run, t + 2).await.expect("in doubt");
    let held = store.grant(&g.id).await.expect("held");
    assert_eq!(
        (held.phase, held.reason),
        (Phase::Held, Some(Reason::Unknown))
    );
    assert_eq!(
        store.automation_status().await.expect("manual").uncertain,
        0
    );
    run.state = WorkflowState::Paused;
    run.steps[0].state = S::Success;
    let paused = store.update(run, t + 3).await.expect("manual success");
    assert_eq!(paused.state, WorkflowState::Paused);
    assert_eq!(paused.steps[1].state, S::Pending);
    assert_eq!(store.grant(&g.id).await.expect("still held"), held);
    let status = store.automation_status().await.expect("no automated work");
    assert_eq!(
        (status.active, status.executing, status.uncertain),
        (0, 0, 0)
    );
}

#[tokio::test]
async fn independent_execution_evidence_makes_a_missing_or_broken_receipt_uncertain_once() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let p = direct(t);
    let g = store
        .approve(p.clone(), "daemon".into(), t)
        .await
        .expect("grant");
    let mut run = store
        .claim_auto(claim(&p.run, 0, "c"), g, 0, t + 1000)
        .await
        .expect("claim");
    run.steps[0].task = Some("target".into());
    run.steps[0].state = S::Running;
    store.update(run, t + 1001).await.expect("working");
    let healthy = store.automation_status().await.expect("one execution");
    assert_eq!((healthy.executing, healthy.uncertain), (1, 0));
    for sql in [
        "UPDATE workflow_deliveries SET state='unknown'",
        "DELETE FROM workflow_deliveries",
    ] {
        store
            .db
            .write(move |tx| tx.execute(sql, []))
            .await
            .expect("damage");
        let status = store.automation_status().await.expect("needs review");
        assert_eq!((status.executing, status.uncertain), (0, 1));
        assert_eq!(store.in_flight().await.expect("retain original"), 1);
    }
}

#[tokio::test]
async fn history_skips_null_malformed_and_unusable_cursors_before_counting_the_page() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now() - 2000;
    let mut ids = vec![];
    for i in 0..24 {
        let g = store
            .approve(direct(t + i), "daemon".into(), t + i)
            .await
            .expect("new approval");
        store
            .revoke(revoke(&g), t + i)
            .await
            .expect("free the direct task");
        ids.push(g.id);
    }
    store
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE workflow_grants SET grant_id=NULL WHERE accepted_ms=?1",
                [t + 23],
            )?;
            tx.execute(
                "UPDATE workflow_grants SET grant_id='bad-id' WHERE accepted_ms=?1",
                [t + 3],
            )?;
            tx.execute(
                "UPDATE workflow_grants SET accepted_ms='corrupt' WHERE accepted_ms=?1",
                [t + 22],
            )
        })
        .await
        .expect("damage cursors");
    let mut query = AutomationQuery {
        run_id: None,
        task: None,
        before: None,
    };
    let page = store.grants(query.clone()).await.expect("page");
    assert_eq!(page.items.len(), 20);
    assert_eq!(page.next.as_ref(), Some(&ids[1]));
    query.before = page.next;
    let last = store.grants(query).await.expect("last page");
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[0].id, ids[0]);
    assert!(last.next.is_none());
}
