use super::*;
use devbox_core::Instance;
use devbox_protocol::message::ClientKind;

#[test]
fn every_workflow_method_and_topic_is_private() {
    let prod = Instance::parse("prod").expect("production");
    let all = crate::routes::declared();
    let methods: Vec<_> = all
        .methods
        .iter()
        .filter(|m| m.starts_with("workflows."))
        .collect();
    assert!(methods.len() >= 11);
    for kind in [
        ClientKind::Cli,
        ClientKind::Mcp,
        ClientKind::Dev,
        ClientKind::Test,
    ] {
        for method in &methods {
            assert!(!crate::app_only::allowed(method, 1, Some(kind), &prod));
            assert!(!crate::app_only::allowed(
                method,
                0,
                Some(ClientKind::App),
                &prod
            ));
            assert!(crate::app_only::allowed(
                method,
                1,
                Some(ClientKind::App),
                &prod
            ));
        }
        assert!(!crate::app_only::subscribes(
            "workflows.changed",
            1,
            Some(kind),
            &prod
        ));
    }
}

fn id() -> String {
    Uuid::new_v4().to_string()
}
pub(super) fn sample() -> WorkflowDefinition {
    WorkflowDefinition {
        id: id(),
        version: 0,
        name: "배포 검토".into(),
        steps: vec![
            WorkflowStep {
                id: "review".into(),
                label: "승인".into(),
                needs: vec![],
                action: A::Confirm {
                    question: "계속하나요?".into(),
                },
            },
            WorkflowStep {
                id: "record".into(),
                label: "기록".into(),
                needs: vec![WorkflowEdge {
                    step: "review".into(),
                    on: WorkflowWhen::Settled,
                }],
                action: A::Record {
                    share: vec!["review".into()],
                },
            },
        ],
    }
}
fn request(preview: &WorkflowPreview) -> StartWorkflow {
    StartWorkflow {
        id: preview.definition.id.clone(),
        request_id: id(),
        expect: preview.expect.clone(),
    }
}
fn control(run: &WorkflowRun) -> ControlWorkflow {
    ControlWorkflow {
        id: run.id.clone(),
        expect: run.change,
    }
}
fn decision(run: &WorkflowRun, step: &str, approve: bool) -> ConfirmWorkflow {
    ConfirmWorkflow {
        id: run.id.clone(),
        expect: run.change,
        step: step.into(),
        approve,
    }
}

#[tokio::test]
async fn edits_do_not_modify_a_frozen_run_and_replayed_clicks_cannot_confirm_twice() {
    let home = tempfile::tempdir().expect("fixture");
    let s = crate::build_services_for_test(home.path());
    let mut draft = save(&s, sample()).await.expect("save");
    let first = preview::inspect(&s, &draft.id).await.expect("preview");
    let intent = request(&first);
    let initial = start(&s, intent.clone()).await.expect("start");
    assert_eq!(initial.steps[0].state, S::Awaiting);
    let readback = start(&s, intent).await.expect("idempotent");
    assert_eq!(readback, initial);
    draft.name = "다른 검토".into();
    let new = save(&s, draft).await.expect("edit");
    assert_eq!(new.version, 2);
    assert!(start(&s, request(&first)).await.is_err());
    let paused = control_run(&s, control(&initial), Control::Pause)
        .await
        .expect("pause");
    assert!(
        confirm(&s, decision(&paused, "review", true))
            .await
            .is_err()
    );
    assert!(
        control_run(&s, control(&initial), Control::Resume)
            .await
            .is_err()
    );
    let running = control_run(&s, control(&paused), Control::Resume)
        .await
        .expect("resume");
    let answer = decision(&running, "review", true);
    let (left, right) = tokio::join!(confirm(&s, answer.clone()), confirm(&s, answer));
    assert_ne!(left.is_ok(), right.is_ok());
    let done = left.or(right).expect("one");
    assert_eq!(done.definition, first.definition);
    assert_eq!(done.state, State::Completed);
    assert!(
        done.steps[1]
            .draft
            .as_ref()
            .expect("note draft")
            .contains("승인")
    );
    assert!(done.steps.iter().all(|row| row.request_id.is_none()));
}

#[tokio::test]
async fn a_restart_pauses_work_and_leaves_every_unapproved_instruction_unsent() {
    let home = tempfile::tempdir().expect("fixture");
    let s = crate::build_services_for_test(home.path());
    let d = save(&s, sample()).await.expect("save");
    let preview = preview::inspect(&s, &d.id).await.expect("preview");
    let run = start(&s, request(&preview)).await.expect("start");
    background::recover(&s).await.expect("recovery");
    let paused = s.workflows.store.get(&run.id).await.expect("snapshot");
    assert_eq!(paused.state, State::Paused);
    assert_eq!(paused.steps, run.steps);
    let cancelled = control_run(&s, control(&paused), Control::Cancel)
        .await
        .expect("cancel");
    assert_eq!(cancelled.state, State::Cancelled);
    assert!(cancelled.steps.iter().all(|p| p.state == S::Skipped));
    assert!(
        control_run(&s, control(&cancelled), Control::Resume)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn review_cannot_create_arbitrary_check_or_send_unreviewed_text() {
    let home = tempfile::tempdir().expect("fixture");
    let s = crate::build_services_for_test(home.path());
    let mut input = sample();
    input.steps[0].action = A::Check {
        project_id: "unknown".into(),
        definition: "echo arbitrary".into(),
        agent_step: None,
    };
    if let Ok(row) = save(&s, input).await {
        assert!(preview::inspect(&s, &row.id).await.is_err());
    }
    assert!(s.workflows.store.live().await.expect("empty").is_empty());
}

#[tokio::test]
async fn a_worker_lost_after_claim_is_reconciled_without_another_submission() {
    let home = tempfile::tempdir().expect("fixture");
    let s = crate::build_services_for_test(home.path());
    let mut graph = sample();
    graph.steps[0].action = A::FollowUp {
        task: "idle".into(),
        instruction: "추가 검토".into(),
        share: vec![],
    };
    let d = s.workflows.store.save(graph).await.expect("definition");
    let bindings = d
        .steps
        .iter()
        .map(|p| WorkflowBinding {
            step: p.id.clone(),
            marker: "b".repeat(64),
            project_id: None,
            path: None,
            branch: None,
            profile: None,
            model: None,
            permission: None,
            detail: "도구".into(),
        })
        .collect();
    let mut run = s
        .workflows
        .store
        .create(new_run(id(), d, bindings, 1))
        .await
        .expect("start");
    let request = Uuid::new_v4();
    let guard = flight::Flight::start(&s, request).expect("worker");
    let row = &mut run.steps[0];
    row.state = S::Dispatching;
    row.request_id = Some(request.to_string());
    row.cause = Some("user".into());
    let claimed = s.workflows.store.update(run, 2).await.expect("receipt");
    background::tick(&s).await.expect("not stale");
    assert_eq!(
        s.workflows.store.get(&claimed.id).await.expect("active"),
        claimed
    );
    drop(guard);
    background::tick(&s).await.expect("no worker");
    let recovered = s.workflows.store.get(&claimed.id).await.expect("suspended");
    assert_eq!(recovered.state, State::Unconfirmed);
    assert_eq!(recovered.steps[0].state, S::Unconfirmed);
    assert_eq!(recovered.steps[0].request_id, claimed.steps[0].request_id);
    assert_eq!(recovered.steps[1].state, S::Pending);
    assert!(
        confirm(&s, decision(&recovered, "review", true))
            .await
            .is_err()
    );
    assert_eq!(s.workflows.store.in_flight().await.expect("one"), 1);
    let cancelled = control_run(&s, control(&recovered), Control::Cancel)
        .await
        .expect("cancel");
    assert_eq!(cancelled.state, State::Cancelled);
    assert_eq!(
        s.workflows
            .store
            .in_flight()
            .await
            .expect("still unresolved"),
        1
    );
}

#[tokio::test]
async fn starting_requires_the_same_project_and_preparation_shown_for_each_checkout() {
    use crate::test_repo::git;
    let home = tempfile::tempdir().expect("owned home");
    let s = crate::build_services_for_test(home.path());
    let folder = home.path().join("project");
    std::fs::create_dir_all(folder.join(".devbox")).expect("owned folder");
    git(&folder, &["init", "--template=", "-q", "-b", "main"]);
    git(&folder, &["commit", "-qm", "base", "--allow-empty"]);
    let config = folder.join(".devbox/devbox.toml");
    std::fs::write(&config, "[agent]\ncopy = ['local.txt']\n").expect("copy rules");
    let p = s
        .projects
        .add(devbox_projects::AddProject {
            path: folder.display().to_string(),
        })
        .await
        .expect("register");
    let mut d = sample();
    d.steps = (0..2)
        .map(|index| WorkflowStep {
            id: format!("step{index}"),
            label: format!("작업 {index}"),
            needs: vec![],
            action: A::Agent {
                project_id: p.id.clone(),
                profile: "codex".into(),
                instruction: "검토".into(),
                share: vec![],
                base_branch: (index != 0).then(|| "main".into()),
            },
        })
        .collect();
    let saved = save(&s, d).await.expect("saved");
    let p = preview::inspect(&s, &saved.id).await.expect("review");
    assert!(!p.bindings[0].detail.contains("local.txt"));
    assert!(p.bindings[1].detail.contains("local.txt"));
    assert!(p.bindings.iter().all(|b| b.permission.is_some()));
    let first = start(&s, request(&p)).await.expect("pending");
    assert_eq!(first.steps[0].state, S::Awaiting);
    std::fs::write(&config, "[agent]\ncopy=['config.txt']\n").expect("modified");
    assert!(matches!(
        start(&s, request(&p)).await,
        Err(Fail::Domain(WorkflowError::Changed))
    ));
    assert!(confirm(&s, decision(&first, "step1", true)).await.is_err());
    assert_eq!(s.workflows.store.in_flight().await.expect("none"), 0);
    assert_eq!(
        s.workflows.store.get(&first.id).await.expect("unchanged"),
        first
    );
}
