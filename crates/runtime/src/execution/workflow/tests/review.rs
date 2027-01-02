//! Change one reviewed input after a real admission to the fixture manager.
use super::{checkout, claim};
use crate::{
    evidence_model::RunOrigin,
    fake_manager_test_support::{FAKE_MANAGER, in_a_fake_manager},
    service_tests::Fixture,
    *,
};
use devbox_protocol::Fail;
use devbox_secrets::{SecretsService, SetSecret, crypto::Key};
use std::{path::PathBuf, sync::Arc};

mod agent;

async fn set(secrets: &SecretsService, value: &str) {
    secrets
        .set(SetSecret {
            name: "DEMO".into(),
            value: value.into(),
        })
        .await
        .expect("fixture secret");
}

async fn define(runs: &RuntimeService, project: &str, def: RunDef, save_to: SaveTo) {
    runs.define(DefineRun {
        project_id: Some(project.into()),
        owner: None,
        def,
        save_to,
        expect: None,
        expected: None,
    })
    .await
    .expect("fixture definition");
}

async fn reviewed() -> Fixture {
    reviewed_with(Key::random()).await
}

async fn reviewed_with(key: Key) -> Fixture {
    let mut f = checkout().await;
    let paths = f.runs.execution().expect("execution").paths.clone();
    let secrets = SecretsService::with_key(f.db.clone(), paths, key)
        .await
        .expect("owned key");
    set(&secrets, "sample-one").await;
    Arc::get_mut(&mut f.runs).expect("fixture runtime").secrets = Some(Arc::new(secrets));
    let service = RunDef::Service(ServiceDef {
        id: "before".into(),
        command: "true".into(),
        ..Default::default()
    });
    define(&f.runs, &f.project, service, SaveTo::Project).await;
    let task = RunDef::Task(TaskDef {
        id: "check".into(),
        command: "echo fixture-command".into(),
        depends_on: vec!["before".into()],
        secrets: vec!["DEMO".into()],
        ..Default::default()
    });
    define(&f.runs, &f.project, task, SaveTo::ThisPc).await;
    f
}

#[derive(Clone, Copy)]
enum Edit {
    Approval,
    File,
    Local,
    Secret,
    Unrelated,
}

impl Edit {
    async fn apply(self, runs: &RuntimeService, project: &str) {
        match self {
            Self::Approval => {
                let id = project.to_owned();
                let (changed, _) = runs
                    .db
                    .write(move |tx| {
                        tx.execute(
                            "UPDATE projects_command_trust SET approved_ms=approved_ms+1 WHERE project_id=?1",
                            [id],
                        )
                    })
                    .await
                    .expect("new approval of the same bytes");
                assert_eq!(changed, 1);
            }
            Self::File => {
                let record = runs
                    .projects
                    .get(project)
                    .await
                    .expect("read")
                    .expect("repo");
                let path = PathBuf::from(record.path).join(".devbox/devbox.toml");
                let before = std::fs::read_to_string(&path).expect("approved file");
                std::fs::write(path, format!("{before}\n# external edit\n")).expect("edit file");
            }
            Self::Local | Self::Unrelated => {
                let id = if matches!(self, Self::Local) {
                    "check"
                } else {
                    "other"
                };
                let task = RunDef::Task(TaskDef {
                    id: id.into(),
                    command: "echo edited".into(),
                    ..Default::default()
                });
                define(runs, project, task, SaveTo::ThisPc).await;
            }
            Self::Secret => set(runs.secrets.as_ref().expect("service"), "sample-two").await,
        }
    }
}

async fn dispatch(f: &Fixture) -> (String, R<Run>) {
    let (_, _, permit) = claim(f).await;
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("review");
    assert_eq!(check.definitions(), ["before", "check"]);
    let id = permit.request().simple().to_string();
    (id, f.runs.start_workflow_check(check, permit).await)
}

async fn during_service(edit: Edit) {
    let mut f = reviewed().await;
    let mut config = f.runs.execution().expect("execution").clone();
    let editor = f.runs.clone();
    let project = f.project.clone();
    config.readiness = Arc::new(move |_| {
        let editor = editor.clone();
        let project = project.clone();
        Box::pin(async move {
            edit.apply(&editor, &project).await;
            true
        })
    });
    let secrets = f.runs.secrets.clone().expect("service");
    f.runs = Arc::new(
        RuntimeService::new(f.db.clone(), f.hub.clone(), f.projects.clone())
            .with_execution(config)
            .with_secrets(secrets),
    );
    let (id, result) = dispatch(&f).await;
    let runs = f.runs.runs(RunsQuery::default()).await.expect("runs").items;
    let service = runs.iter().find(|r| r.def_id == "before").expect("service");
    assert!(service.ready && service.state.is_live());
    let before = RunId {
        run_id: service.id.clone(),
    };
    assert_eq!(
        f.runs.lineage(before).await.expect("lineage").origin,
        RunOrigin::Workflow
    );
    let dir = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("manager"));
    let submitted = std::fs::read_to_string(dir.join("submissions")).expect("manager calls");
    if matches!(edit, Edit::Unrelated) {
        assert_eq!(result.expect("unrelated edit").id, id);
        assert_eq!(submitted.lines().count(), 2);
        assert_eq!(runs.len(), 2);
    } else {
        assert!(matches!(
            result,
            Err(Fail::Domain(RuntimeError::StateChanged))
        ));
        assert_eq!(submitted.lines().count(), 1);
        assert_eq!(runs.len(), 1);
        assert!(matches!(
            f.runs.stored(&id).await,
            Err(Fail::Domain(RuntimeError::RunNotFound { .. }))
        ));
    }
}

#[tokio::test]
async fn approval_changed_during_service() {
    if in_a_fake_manager(module_path!(), "approval_changed_during_service") {
        during_service(Edit::Approval).await;
    }
}

#[tokio::test]
async fn changed_approval_preserves_the_existing_windows_copy_before_reservation() {
    if in_a_fake_manager(
        module_path!(),
        "changed_approval_preserves_the_existing_windows_copy_before_reservation",
    ) {
        windows_copy(ApprovalChange::Service).await;
    }
}

#[tokio::test]
async fn approval_changed_while_checking_windows_metadata() {
    if in_a_fake_manager(
        module_path!(),
        "approval_changed_while_checking_windows_metadata",
    ) {
        windows_copy(ApprovalChange::Metadata).await;
    }
}

#[tokio::test]
async fn approval_changed_while_checking_windows_files() {
    if in_a_fake_manager(
        module_path!(),
        "approval_changed_while_checking_windows_files",
    ) {
        windows_copy(ApprovalChange::Files).await;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ApprovalChange {
    Service,
    Metadata,
    Files,
}

async fn windows_copy(change: ApprovalChange) {
    use crate::windows_copy_test_support::{owned, service};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut o = owned().await;
    super::git(&o.copy.source, &["add", "--", "input.txt"]);
    super::git(&o.copy.source, &["commit", "-qm", "fixture"]);
    o.copy.identity.ensure_owned().expect("owned copy");
    let saved = o.copy.target.join("input.txt");
    std::fs::write(&saved, "earlier output").expect("owned output");
    let before = RunDef::Service(ServiceDef {
        id: "before".into(),
        command: "true".into(),
        ..Default::default()
    });
    define(&o.f.runs, &o.f.project, before, SaveTo::Project).await;
    let check = RunDef::Task(TaskDef {
        id: "check".into(),
        command: "true".into(),
        target: RunTarget::Windows,
        depends_on: vec!["before".into()],
        ..Default::default()
    });
    define(&o.f.runs, &o.f.project, check, SaveTo::ThisPc).await;
    let editor = o.f.runs.clone();
    let project = o.f.project.clone();
    o.config.readiness = Arc::new(move |_| {
        let editor = editor.clone();
        let project = project.clone();
        Box::pin(async move {
            if change == ApprovalChange::Service {
                Edit::Approval.apply(&editor, &project).await;
            }
            true
        })
    });
    let probes = Arc::new(AtomicUsize::new(0));
    let count = probes.clone();
    let editor = o.f.runs.clone();
    let project = o.f.project.clone();
    o.config.windows_paths = Arc::new(move |paths| {
        let editor = editor.clone();
        let project = project.clone();
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let stage = if paths.iter().any(|p| p.ends_with("\\input.txt")) {
                ApprovalChange::Files
            } else {
                ApprovalChange::Metadata
            };
            if change == stage {
                Edit::Approval.apply(&editor, &project).await;
            }
            devbox_protocol::windows::PathObservation::Safe
        })
    });
    let runtime = service(&o);
    let (_, _, permit) = claim(&o.f).await;
    let (reviewed, mut graph) = runtime
        .workflow_graph(&o.f.project, "check")
        .await
        .expect("review both nodes");
    assert_eq!(reviewed.definitions(), ["before", "check"]);
    // Only the mapped destination changes. The test never touches a Windows drive.
    let target = graph.windows.get_mut("check").expect("Windows target");
    assert_eq!(target.identity.key, o.copy.identity.key);
    assert_eq!(target.cwd, o.copy.cwd);
    target.identity.mapped_base = o.copy.identity.mapped_base.clone();
    target.target = o.copy.target.clone();
    let result = runtime
        .submit_workflow_graph(graph, permit, reviewed.review, None)
        .await;
    assert!(matches!(
        result,
        Err(Fail::Domain(RuntimeError::StateChanged))
    ));
    let runs = runtime
        .runs(RunsQuery::default())
        .await
        .expect("runs")
        .items;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].def_id, "before");
    assert!(runs[0].ready);
    assert_eq!(
        std::fs::read_to_string(saved).expect("still present"),
        "earlier output"
    );
    let key = o.copy.identity.key.clone();
    let reservation =
        o.f.db
            .read(move |tx| crate::windows_copy_store::copy(tx, &key))
            .await
            .expect("copy state");
    match change {
        ApprovalChange::Service => {
            assert_eq!(probes.load(Ordering::SeqCst), 0);
            assert!(reservation.is_none());
        }
        ApprovalChange::Metadata => {
            assert_eq!(probes.load(Ordering::SeqCst), 1);
            assert!(reservation.is_none());
        }
        ApprovalChange::Files => {
            assert_eq!(probes.load(Ordering::SeqCst), 2);
            let released = reservation.expect("reserved before checking files");
            assert!(released.writer.is_none() && released.revision.is_none());
        }
    }
    runtime.shutdown().await;
}

#[tokio::test]
async fn project_file_changed_during_service() {
    if in_a_fake_manager(module_path!(), "project_file_changed_during_service") {
        during_service(Edit::File).await;
    }
}

#[tokio::test]
async fn selected_definition_changed_during_service() {
    if in_a_fake_manager(module_path!(), "selected_definition_changed_during_service") {
        during_service(Edit::Local).await;
    }
}

#[tokio::test]
async fn secret_changed_during_service() {
    if in_a_fake_manager(module_path!(), "secret_changed_during_service") {
        during_service(Edit::Secret).await;
    }
}

#[tokio::test]
async fn an_unrelated_local_definition_does_not_block_the_reviewed_check() {
    if in_a_fake_manager(
        module_path!(),
        "an_unrelated_local_definition_does_not_block_the_reviewed_check",
    ) {
        during_service(Edit::Unrelated).await;
    }
}

async fn late_read(edit: Edit) {
    let f = reviewed().await;
    let (id, result) = dispatch(&f).await;
    assert_eq!(result.expect("normal workflow").id, id);
    let initial = f
        .runs
        .resolve_run_secrets(&id)
        .await
        .expect("original payload");
    assert!(initial.ends_with(b"DEMO=sample-one\0"));
    edit.apply(&f.runs, &f.project).await;
    assert!(matches!(
        f.runs.resolve_run_secrets(&id).await,
        Err(Fail::Domain(RuntimeError::StateChanged))
    ));
}

#[tokio::test]
async fn late_read_rejects_replaced_secrets() {
    if in_a_fake_manager(module_path!(), "late_read_rejects_replaced_secrets") {
        late_read(Edit::Secret).await;
    }
}

#[tokio::test]
async fn late_read_rejects_replaced_approval() {
    if in_a_fake_manager(module_path!(), "late_read_rejects_replaced_approval") {
        late_read(Edit::Approval).await;
    }
}

#[tokio::test]
async fn late_read_rejects_edited_local_definition() {
    if in_a_fake_manager(module_path!(), "late_read_rejects_edited_local_definition") {
        late_read(Edit::Local).await;
    }
}

#[tokio::test]
async fn late_read_rejects_edited_project_file() {
    if in_a_fake_manager(module_path!(), "late_read_rejects_edited_project_file") {
        late_read(Edit::File).await;
    }
}

#[tokio::test]
async fn direct_attempts_still_use_the_current_secret() {
    if !in_a_fake_manager(
        module_path!(),
        "direct_attempts_still_use_the_current_secret",
    ) {
        return;
    }
    let f = reviewed().await;
    let run = f
        .runs
        .start(StartRun {
            owner: None,
            project_id: Some(f.project.clone()),
            id: "check".into(),
            worktree: None,
        })
        .await
        .expect("direct start");
    Edit::Secret.apply(&f.runs, &f.project).await;
    let payload = f
        .runs
        .resolve_run_secrets(&run.id)
        .await
        .expect("direct payload");
    assert!(payload.ends_with(b"DEMO=sample-two\0"));
}

#[tokio::test]
async fn an_admitted_secret_survives_reopening_without_persisting_the_command() {
    if !in_a_fake_manager(
        module_path!(),
        "an_admitted_secret_survives_reopening_without_persisting_the_command",
    ) {
        return;
    }
    let key = Key::random();
    let unlock = devbox_protocol::secrets::Unlock {
        key: key.bytes().to_vec(),
    };
    let f = reviewed_with(key).await;
    let (store, mut workflow, permit) = claim(&f).await;
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("review");
    let run = f
        .runs
        .start_workflow_check(check, permit)
        .await
        .expect("accepted");
    workflow.steps[0].state = devbox_workflows::StepState::Running;
    workflow.steps[0].run_id = Some(run.id.clone());
    workflow.steps[0].attempt_id = run.attempt_id;
    store.update(workflow, 3).await.expect("delivery consumed");

    let config = f.runs.execution().expect("execution").clone();
    let (db, reopened) = f.reopen_runtime(config.clone());
    let id = run.id.clone();
    let clean: bool = db
        .read(move |tx| {
            tx.query_row(
                "SELECT instr(body,'sample-one')=0 AND instr(body,'fixture-command')=0
             FROM runtime_runs WHERE id=?1",
                [id],
                |r| r.get(0),
            )
        })
        .await
        .expect("stored run");
    assert!(clean);
    let secrets = Arc::new(SecretsService::new(db, config.paths));
    secrets.unlock(unlock).await.expect("same key");
    let reopened = reopened.with_secrets(secrets.clone());
    let payload = reopened
        .resolve_run_secrets(&run.id)
        .await
        .expect("still reviewed");
    assert!(payload.ends_with(b"DEMO=sample-one\0"));
    // Re-sealing identical plaintext changes the revision too.
    set(&secrets, "sample-one").await;
    assert!(matches!(
        reopened.resolve_run_secrets(&run.id).await,
        Err(Fail::Domain(RuntimeError::StateChanged))
    ));
}

#[tokio::test]
async fn local_checks_do_not_require_approval_for_an_unrelated_project_command() {
    if !in_a_fake_manager(
        module_path!(),
        "local_checks_do_not_require_approval_for_an_unrelated_project_command",
    ) {
        return;
    }
    let f = checkout().await;
    f.write("[[task]]\nid='other'\ncommand='not reviewed'\n");
    f.define("check", "true", SaveTo::ThisPc).await;
    let (_, _, permit) = claim(&f).await;
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("local");
    assert_eq!(check.definitions(), ["check"]);
    f.runs
        .start_workflow_check(check, permit)
        .await
        .expect("local only");
}
