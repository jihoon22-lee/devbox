use super::*;

async fn kept(store: &WorkflowStore, daemon: &str, task: &str, time: i64) -> bool {
    let (daemon, task) = (daemon.to_owned(), task.to_owned());
    store
        .db
        .read(move |tx| WorkflowStore::keeps_chat_open(tx, &daemon, &task, time))
        .await
        .expect("idle check")
}

#[tokio::test]
async fn only_a_current_grant_holds_its_destination_and_selected_prerequisite() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now();
    let mut p = direct(t);
    let AutomationScope::Task { trigger, .. } = &mut p.request.scope else {
        panic!("direct")
    };
    *trigger = AutomationTrigger::Prerequisite {
        task: "prior".into(),
    };
    let expires = p.request.expires_ms;
    assert!(!kept(&store, "daemon", "target", t).await);
    let grant = store.approve(p, "daemon".into(), t).await.expect("grant");
    for id in ["target", "prior"] {
        assert!(!kept(&store, "daemon", id, t - 1).await);
        assert!(kept(&store, "daemon", id, t).await);
        assert!(kept(&store, "daemon", id, expires - 1).await);
        assert!(!kept(&store, "daemon", id, expires).await);
        assert!(!kept(&store, "another", id, t).await);
    }
    assert!(!kept(&store, "daemon", "elsewhere", t).await);
    store.revoke(revoke(&grant), t + 1).await.expect("revoke");
    assert!(!kept(&store, "daemon", "prior", t + 1).await);
    assert!(!kept(&store, "daemon", "target", t + 1).await);
}

#[tokio::test]
async fn a_workflow_hold_ends_on_acknowledgement_and_respects_the_call_limit() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now();
    let mut p = workflow(&store, t, 3).await;
    let AutomationScope::Workflow { steps, .. } = &mut p.request.scope else {
        panic!("workflow")
    };
    steps.pop();
    p.request.max_calls = 1;
    let run = p.run.clone();
    let grant = store.approve(p, "daemon".into(), t).await.expect("grant");
    assert!(kept(&store, "daemon", "target", t).await);
    assert!(kept(&store, "daemon", "other1", t).await);
    assert!(!kept(&store, "daemon", "other2", t).await);
    let mut claimed = store
        .claim_auto(claim(&run, 0, "a"), grant, 0, t + 1)
        .await
        .expect("reserved");
    assert!(kept(&store, "daemon", "target", t + 1).await);
    assert!(!kept(&store, "daemon", "other1", t + 1).await);
    claimed.steps[0].state = S::Running;
    claimed.steps[0].task = Some("target".into());
    store.update(claimed, t + 2).await.expect("accepted");
    assert!(!kept(&store, "daemon", "target", t + 2).await);
    assert!(!kept(&store, "daemon", "other1", t + 2).await);
}

#[tokio::test]
async fn a_pending_selected_follow_up_keeps_its_own_wait_until_paused() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now();
    let mut d = definition();
    for id in ["prior", "unrelated"] {
        d.steps.push(WorkflowStep {
            id: id.into(),
            label: id.into(),
            needs: vec![],
            action: WorkflowAction::Wait {
                target: WorkflowWait::Task { id: id.into() },
            },
        });
    }
    d.steps[0].needs.push(WorkflowEdge {
        step: "prior".into(),
        on: WorkflowWhen::Success,
    });
    let d = store.save(d).await.expect("definition");
    let mut run = store.create(start(&d)).await.expect("run");
    let mut p = direct(t);
    p.request.scope = AutomationScope::Workflow {
        run: run.id.clone(),
        change: run.change,
        steps: vec!["send".into()],
    };
    p.run = run.clone();
    store.approve(p, "daemon".into(), t).await.expect("grant");
    assert!(kept(&store, "daemon", "target", t).await);
    assert!(kept(&store, "daemon", "prior", t).await);
    assert!(!kept(&store, "daemon", "unrelated", t).await);
    run.state = WorkflowState::Paused;
    store.update(run, t + 1).await.expect("pause");
    assert!(!kept(&store, "daemon", "target", t + 1).await);
    assert!(!kept(&store, "daemon", "prior", t + 1).await);
}

#[tokio::test]
async fn checks_and_agents_keep_only_the_chat_inputs_they_will_recheck() {
    // An intervening check stops traversal unless the agent also shares
    // the original wait. A check itself costs no model call.
    for (selected, parent, share) in [
        ("check", "check", false),
        ("agent", "prior", false),
        ("agent", "check", true),
        ("agent", "check", false),
    ] {
        let dir = tempfile::tempdir().expect("fixture");
        let store = open(dir.path());
        let t = now();
        let mut d = definition();
        let after = |id: &str| {
            vec![WorkflowEdge {
                step: id.into(),
                on: WorkflowWhen::Success,
            }]
        };
        d.steps.push(WorkflowStep {
            id: "prior".into(),
            label: "선행 대화".into(),
            needs: vec![],
            action: WorkflowAction::Wait {
                target: WorkflowWait::Task {
                    id: "source".into(),
                },
            },
        });
        d.steps.push(WorkflowStep {
            id: "check".into(),
            label: "검사".into(),
            needs: after("prior"),
            action: WorkflowAction::Check {
                project_id: "owner".into(),
                definition: "test".into(),
                agent_step: None,
            },
        });
        d.steps.push(WorkflowStep {
            id: "agent".into(),
            label: "검토".into(),
            needs: after(parent),
            action: WorkflowAction::Agent {
                project_id: "owner".into(),
                profile: "codex".into(),
                base_branch: None,
                instruction: "검토 요청".into(),
                share: if share { vec!["prior".into()] } else { vec![] },
            },
        });
        let d = store.save(d).await.expect("definition");
        let mut run = start(&d);
        run.bindings[2].project_id = Some("owner".into());
        run.bindings[3].project_id = Some("owner".into());
        let mut run = store.create(run).await.expect("run");
        run.steps[1].state = S::Success;
        settle(&mut run);
        let run = store.update(run, t).await.expect("wait completed");
        let mut p = direct(t);
        p.request.scope = AutomationScope::Workflow {
            run: run.id.clone(),
            change: run.change,
            steps: vec!["send".into(), selected.into()],
        };
        p.request.not_before_ms = None;
        p.request.allow_transfer = share;
        p.run = run.clone();
        let grant = store.approve(p, "daemon".into(), t).await.expect("grant");
        assert_eq!(
            kept(&store, "daemon", "source", t).await,
            selected == "check" || parent == "prior" || share
        );
        store
            .claim_auto(claim(&run, 0, "f"), grant, 0, t + 1)
            .await
            .expect("spend the last call");
        assert_eq!(
            kept(&store, "daemon", "source", t + 1).await,
            selected == "check"
        );
    }
}

#[tokio::test]
async fn a_damaged_grant_cannot_keep_a_chat_open() {
    let dir = tempfile::tempdir().expect("fixture");
    let store = open(dir.path());
    let t = now();
    store
        .approve(direct(t), "daemon".into(), t)
        .await
        .expect("grant");
    store
        .db
        .write(|tx| tx.execute("UPDATE workflow_grants SET approval='changed'", []))
        .await
        .expect("altered");
    assert!(!kept(&store, "daemon", "target", t).await);
}
