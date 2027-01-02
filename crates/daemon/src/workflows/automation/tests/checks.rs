use super::*;
use devbox_runtime::RunId;
use serde_json::json;

// The prerequisite really failed, with current evidence and workflow lineage.
// No command, service or agent is started by this fixture.
async fn failed_check(s: &Services, run: &WorkflowRun, request: Uuid) -> String {
    replacement(s, run, request).await;
    let run_id = request.simple().to_string();
    let cwd = run.bindings[0].path.clone().expect("owned checkout");
    let project = &run.bindings[0].project_id;
    let binding = preview::digest(&(&run_id, 42, project, "check", "task", (), (), &cwd, ()))
        .expect("runtime evidence identity");
    let snapshot = json!({"worktree":"","head":"","index":"","changes":"","definition":""});
    let proof = json!({
        "session":"owned","nonce":"one","dependency_current":true,"binding":binding,
        "before":snapshot,"after":snapshot,"ended":true,"attempt":"another"
    });
    let exit = json!({"attemptId":"another","code":1,"endedMs":43,"by":"wrapper"});
    let key = run_id.clone();
    s.db.write(move |tx| {
        tx.execute(
            "UPDATE runtime_runs SET body=json_set(body,'$.source_cwd',?2,'$.run.state','failed',
              '$.run.endedMs',43,'$.run.exit',json(?3),'$.run.restarts',0) WHERE id=?1",
            (&key, cwd, exit.to_string()),
        )?;
        tx.execute(
            "UPDATE runtime_lineage SET body=json_set(body,'$.origin','workflow') WHERE run_id=?1",
            [&key],
        )?;
        tx.execute(
            "INSERT INTO runtime_evidence(run_id,body) VALUES(?1,?2)",
            (key, proof.to_string()),
        )
    })
    .await
    .expect("synthetic failure");
    let current = s
        .runs
        .evidence(RunId {
            run_id: run_id.clone(),
        })
        .await
        .expect("evidence")
        .current
        .expect("owned snapshot");
    let key = run_id.clone();
    let current = serde_json::to_string(&current).expect("snapshot");
    s.db.write(move |tx| {
        tx.execute(
            "UPDATE runtime_evidence SET body=json_set(body,'$.before',json(?2),'$.after',json(?2))
             WHERE run_id=?1",
            (key, current),
        )
    })
    .await
    .expect("identical snapshots");
    let value = condition::execution(s, &run_id).await.expect("actual run");
    assert_eq!(
        verified_outcome(s, &value).await.expect("proof"),
        Some(false)
    );
    run_id
}

async fn branch(s: &Services, seed: &WorkflowRun, source: A, on: WorkflowWhen) -> WorkflowRun {
    let mut d = seed.definition.clone();
    d.id = id();
    d.version = 0;
    d.steps[1].action = d.steps[0].action.clone();
    d.steps[1].needs[0].on = on;
    d.steps[0].action = source;
    let d = save(s, d).await.expect("save");
    let view = preview::inspect(s, &d.id).await.expect("preview");
    start(
        s,
        StartWorkflow {
            id: d.id,
            request_id: id(),
            expect: view.expect,
        },
    )
    .await
    .expect("start")
}

async fn grant(s: &Services, run: &WorkflowRun, mut p: AutomationRequest) -> AutomationGrant {
    assert_eq!(run.steps[1].state, S::Awaiting);
    p.scope = Scope::Workflow {
        run: run.id.clone(),
        change: run.change,
        steps: vec!["record".into()],
    };
    approve(s, review(s, &p).await).await.expect("grant")
}

async fn due(s: &Services, g: &AutomationGrant, run: &WorkflowRun) -> bool {
    matches!(
        predecessors::workflow_signal(s, g, run, 1).await,
        Ok(Signal::Due(_))
    )
}

#[tokio::test]
async fn a_failed_prerequisite_cannot_release_an_automatic_failure_branch() {
    let home = tempfile::tempdir().expect("owned");
    let (s, seed, p) = prepared(home.path()).await;
    let project_id = seed.bindings[0].project_id.clone().expect("project");
    s.runs
        .define(DefineRun {
            owner: None,
            project_id: Some(project_id.clone()),
            expected: None,
            expect: None,
            def: RunDef::Task(TaskDef {
                id: "all".into(),
                command: "true".into(),
                depends_on: vec!["check".into()],
                ..Default::default()
            }),
            save_to: SaveTo::ThisPc,
        })
        .await
        .expect("dependent check");
    let source = A::Check {
        project_id,
        definition: "all".into(),
        agent_step: None,
    };
    let run = branch(&s, &seed, source, WorkflowWhen::Failure).await;
    let (run, request) = claimed_by_user(&s, run).await;
    let other = Uuid::new_v4();
    let prerequisite = failed_check(&s, &run, other).await;
    assert_ne!(request.simple().to_string(), prerequisite);
    let mut row = run.steps[0].clone();
    row.state = S::Failure;
    row.run_id = Some(prerequisite);
    row.attempt_id = Some("another".into());
    background::apply(&s, &run, 0, row.clone())
        .await
        .expect("receipt");
    let run = s
        .workflows
        .store
        .get(&run.id)
        .await
        .expect("failure branch");
    assert_eq!(run.steps[0], row);
    let g = grant(&s, &run, p).await;
    assert!(
        !due(&s, &g, &run).await,
        "a failed prerequisite is not a failure of the requested check"
    );
    let mut wrong_definition = run.clone();
    wrong_definition.steps[0].request_id = Some(other.to_string());
    assert!(!due(&s, &g, &wrong_definition).await);
    schedule::tick(&s).await.expect("held");
    let held = s.workflows.store.grant(&g.id).await.expect("receipt");
    assert_eq!(held.phase, Phase::Held);
    assert_eq!(held.reason, Some(Reason::Unconfirmed));
    assert!(held.deliveries.is_empty());
    assert_eq!(s.workflows.store.get(&run.id).await.expect("manual"), run);
}

#[tokio::test]
async fn only_the_original_workflow_check_can_release_its_failure_branch() {
    let home = tempfile::tempdir().expect("owned");
    let (s, seed, p) = prepared(home.path()).await;
    let source = seed.definition.steps[0].action.clone();
    let run = branch(&s, &seed, source, WorkflowWhen::Failure).await;
    let (run, request) = claimed_by_user(&s, run).await;
    let key = failed_check(&s, &run, request).await;
    let mut row = run.steps[0].clone();
    row.state = S::Running;
    row.run_id = Some(key.clone());
    row.attempt_id = Some("another".into());
    background::apply(&s, &run, 0, row).await.expect("accepted");
    background::tick(&s).await.expect("observe failure");
    let run = s
        .workflows
        .store
        .get(&run.id)
        .await
        .expect("failure branch");
    assert_eq!(run.steps[0].state, S::Failure);
    let g = grant(&s, &run, p).await;
    assert!(due(&s, &g, &run).await);
    let original = &run.steps[0];
    for changed in [
        WorkflowProgress {
            request_id: Some(id()),
            ..original.clone()
        },
        WorkflowProgress {
            task: Some("other".into()),
            ..original.clone()
        },
        WorkflowProgress {
            attempt_id: Some("restarted".into()),
            ..original.clone()
        },
    ] {
        let mut altered = run.clone();
        altered.steps[0] = changed;
        assert!(!due(&s, &g, &altered).await);
    }
    s.db.write(move |tx| {
        tx.execute(
            "UPDATE runtime_lineage SET body=json_set(body,'$.origin','direct') WHERE run_id=?1",
            [key],
        )
    })
    .await
    .expect("non-workflow origin");
    assert!(!due(&s, &g, &run).await);
}

#[tokio::test]
async fn an_explicit_wait_can_use_a_ready_service_without_a_workflow_request() {
    let home = tempfile::tempdir().expect("owned");
    let (s, seed, p) = prepared(home.path()).await;
    let request = Uuid::new_v4();
    replacement(&s, &seed, request).await;
    let id = request.simple().to_string();
    let key = id.clone();
    s.db.write(move |tx| {
        tx.execute(
            "UPDATE runtime_runs SET body=json_set(body,'$.run.kind','service',
             '$.run.ready',json('true')) WHERE id=?1",
            [key],
        )
    })
    .await
    .expect("ready service");
    let source = A::Wait {
        target: WorkflowWait::Run { id },
    };
    let run = branch(&s, &seed, source, WorkflowWhen::Success).await;
    background::tick(&s).await.expect("observe service");
    let run = s
        .workflows
        .store
        .get(&run.id)
        .await
        .expect("success branch");
    assert_eq!(run.steps[0].state, S::Success);
    assert!(run.steps[0].request_id.is_none());
    let g = grant(&s, &run, p).await;
    assert!(due(&s, &g, &run).await);
}
