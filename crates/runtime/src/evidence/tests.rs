use crate::{
    evidence_model::*,
    exit_record::{ExitRecord, ExitSource},
    fake_manager_test_support::in_a_fake_manager,
    personal_run_tests::fixture,
    service_tests::Fixture,
    *,
};
use std::process::Command;

fn owned_git(f: &Fixture) {
    let root = f.root.path().join("repo");
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(&root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .expect("git");
        assert!(result.status.success(), "{result:?}");
    };
    git(&["init", "--quiet", "--template="]);
    std::fs::write(root.join("input"), "a").expect("file");
    git(&["add", "input"]);
    git(&["commit", "-qm", "input"]);
}

fn target(f: &Fixture, name: &str) -> StartRun {
    StartRun {
        owner: None,
        project_id: Some(f.project.clone()),
        id: name.into(),
        worktree: None,
    }
}
fn id(run: &Run) -> RunId {
    RunId {
        run_id: run.id.clone(),
    }
}
async fn end(f: &Fixture, run: &Run, code: i32) {
    let mut row = f.runs.stored(&run.id).await.expect("row");
    let attempt = row.run.attempt_id.clone().unwrap_or_else(|| "owned".into());
    let at = exit_record::now_ms();
    row.run.attempt_id = Some(attempt.clone());
    row.run.state = if code == 0 {
        RunState::Exited
    } else {
        RunState::Failed
    };
    row.run.ended_ms = Some(at);
    row.run.exit = Some(ExitRecord {
        attempt_id: attempt,
        code: Some(code),
        signal: None,
        ended_ms: at,
        by: ExitSource::Wrapper,
        service_result: None,
    });
    f.runs.save_run(&row).await.expect("finish");
}

#[tokio::test]
async fn status_tracks_the_worktree_at_start_end_and_read() {
    if !in_a_fake_manager(
        module_path!(),
        "status_tracks_the_worktree_at_start_end_and_read",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    f.define("check", "true", SaveTo::ThisPc).await;
    let file = f.root.path().join("repo/input");
    let first = f.runs.start(target(&f, "check")).await.expect("start");
    end(&f, &first, 0).await;
    let passed = f.runs.evidence(id(&first)).await.expect("passed");
    assert_eq!(passed.validity, EvidenceValidity::Current);
    std::fs::write(&file, "b").expect("edit");
    assert!(
        f.runs
            .recheck(passed.recheck.expect("review"))
            .await
            .is_err(),
        "a stale review cannot execute changed code"
    );
    let old = f.runs.evidence(id(&first)).await.expect("after");
    assert_eq!(old.validity, EvidenceValidity::ChangedAfter);
    let second = f.runs.start(target(&f, "check")).await.expect("start");
    std::fs::write(&file, "c").expect("midflight");
    end(&f, &second, 0).await;
    let changed = f.runs.evidence(id(&second)).await.expect("during");
    assert_eq!(changed.validity, EvidenceValidity::ChangedDuring);
    let previous = changed.before.expect("before");
    assert_eq!(previous.head, changed.after.expect("after").head);
}

#[tokio::test]
async fn a_recheck_has_a_different_id_and_an_old_approval_cannot_run_a_new_definition() {
    if !in_a_fake_manager(
        module_path!(),
        "a_recheck_has_a_different_id_and_an_old_approval_cannot_run_a_new_definition",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    f.define("one", "true", SaveTo::ThisPc).await;
    f.define("two", "false", SaveTo::ThisPc).await;
    f.define("three", "false", SaveTo::ThisPc).await;
    let first = f.runs.start(target(&f, "one")).await.expect("one");
    end(&f, &first, 1).await;
    let other = f.runs.start(target(&f, "two")).await.expect("two");
    end(&f, &other, 1).await;
    let third = f.runs.start(target(&f, "three")).await.expect("three");
    end(&f, &third, 1).await;
    let review = f
        .runs
        .evidence(id(&first))
        .await
        .expect("review")
        .recheck
        .expect("expected");
    let again = f.runs.recheck(review.clone()).await.expect("approved");
    assert_ne!(again.id, first.id);
    end(&f, &again, 0).await;
    let relation = f.runs.lineage(id(&again)).await.expect("previous");
    assert_eq!(relation.previous.as_deref(), Some(first.id.as_str()));
    assert_eq!(relation.origin, RunOrigin::Recheck);
    assert_eq!(
        f.runs
            .evidence(id(&first))
            .await
            .expect("original")
            .rechecks,
        std::slice::from_ref(&again.id)
    );
    let proof = f.runs.evidence(id(&again)).await.expect("final");
    assert_eq!(proof.unresolved.len(), 2);
    for prior in [&other.id, &third.id] {
        assert!(
            proof
                .unresolved
                .iter()
                .any(|failure| &failure.run_id == prior)
        );
    }
    assert_eq!(
        f.runs
            .evidence(id(&other))
            .await
            .expect("unrelated")
            .run
            .state,
        RunState::Failed
    );
    let old = RunDef::Task(TaskDef {
        id: "one".into(),
        command: "true".into(),
        ..Default::default()
    });
    let updated = RunDef::Task(TaskDef {
        id: "one".into(),
        command: "echo different".into(),
        ..Default::default()
    });
    f.runs
        .define(DefineRun {
            owner: None,
            project_id: Some(f.project.clone()),
            def: updated,
            save_to: SaveTo::ThisPc,
            expected: None,
            expect: Some(DefineExpectation::Existing(Box::new(Definition {
                source: DefinitionSource::ThisPc,
                def: old,
            }))),
        })
        .await
        .expect("edit command");
    assert_eq!(
        f.runs
            .evidence(id(&first))
            .await
            .expect("definition")
            .validity,
        EvidenceValidity::ChangedAfter
    );
    assert!(f.runs.recheck(review).await.is_err());
}

#[tokio::test]
async fn a_failed_prerequisite_is_linked_even_when_the_requested_node_never_started() {
    if !in_a_fake_manager(
        module_path!(),
        "a_failed_prerequisite_is_linked_even_when_the_requested_node_never_started",
    ) {
        return;
    }
    let f = fixture().await;
    f.define("setup", "exit 1", SaveTo::ThisPc).await;
    let task = RunDef::Task(TaskDef {
        id: "build".into(),
        command: "true".into(),
        depends_on: vec!["setup".into()],
        ..Default::default()
    });
    f.runs
        .define(DefineRun {
            owner: None,
            project_id: Some(f.project.clone()),
            def: task,
            save_to: SaveTo::ThisPc,
            expected: None,
            expect: None,
        })
        .await
        .expect("dependent");
    let error = f
        .runs
        .start(target(&f, "build"))
        .await
        .expect_err("no start");
    let devbox_protocol::Fail::Domain(RuntimeError::DependencyFailed {
        id: failed, run_id, ..
    }) = error
    else {
        panic!("{error:?}")
    };
    assert_eq!(failed, "setup");
    let actual = f
        .runs
        .lineage(RunId {
            run_id: run_id.clone(),
        })
        .await
        .expect("cause");
    assert_eq!(actual.blocked[0].requested, "build");
    assert_eq!(actual.blocked[0].blocked_by, run_id);
    let items = f
        .runs
        .runs(RunsQuery {
            project_id: Some(f.project.clone()),
            limit: 10,
            ..Default::default()
        })
        .await
        .expect("runs")
        .items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].def_id, "setup");
}

#[tokio::test]
async fn a_reused_service_retains_its_original_run_and_definition() {
    if !in_a_fake_manager(
        module_path!(),
        "a_reused_service_retains_its_original_run_and_definition",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    let define = |def| DefineRun {
        owner: None,
        project_id: Some(f.project.clone()),
        def,
        save_to: SaveTo::ThisPc,
        expected: None,
        expect: None,
    };
    let service = |cmd: &str| {
        RunDef::Service(ServiceDef {
            id: "web".into(),
            command: cmd.into(),
            ..Default::default()
        })
    };
    f.runs
        .define(define(service("true")))
        .await
        .expect("service");
    f.runs
        .define(define(RunDef::Task(TaskDef {
            id: "check".into(),
            command: "true".into(),
            depends_on: vec!["web".into()],
            ..Default::default()
        })))
        .await
        .expect("dependent");
    let first = f.runs.start(target(&f, "check")).await.expect("first");
    let original = f
        .runs
        .lineage(id(&first))
        .await
        .expect("lineage")
        .dependencies
        .remove(0);
    assert!(!original.reused);
    f.runs
        .define(define(service("echo revised")))
        .await
        .expect("revise service");
    let second = f.runs.start(target(&f, "check")).await.expect("second");
    let reused = f
        .runs
        .lineage(id(&second))
        .await
        .expect("lineage")
        .dependencies
        .remove(0);
    assert!(reused.reused);
    assert_eq!(reused.run_id, original.run_id);
    assert_eq!(reused.attempt_id, original.attempt_id);
    assert_eq!(reused.changed_definition, Some(true));
    end(&f, &second, 0).await;
    let proof = f
        .runs
        .evidence(id(&second))
        .await
        .expect("reused older definition");
    assert!(proof.before.is_some());
    assert_eq!(proof.validity, EvidenceValidity::Unknown);
}

#[tokio::test]
async fn a_check_criterion_never_borrows_a_success_from_another_folder_or_before_a_failure() {
    if !in_a_fake_manager(
        module_path!(),
        "a_check_criterion_never_borrows_a_success_from_another_folder_or_before_a_failure",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    f.define("check", "true", SaveTo::ThisPc).await;
    let first = f.runs.start(target(&f, "check")).await.expect("start");
    end(&f, &first, 0).await;
    let cwd = f.root.path().join("repo").display().to_string();
    let proof = f
        .runs
        .criterion_run(
            &CriterionScope::default(),
            "agent",
            &f.project,
            &cwd,
            "check",
        )
        .await
        .expect("query")
        .expect("matching");
    assert_eq!(proof.validity, EvidenceValidity::Current);
    assert!(
        f.runs
            .criterion_run(
                &CriterionScope::default(),
                "agent",
                &f.project,
                "/some-other-dir",
                "check"
            )
            .await
            .expect("query")
            .is_none()
    );
    let second = f.runs.start(target(&f, "check")).await.expect("again");
    end(&f, &second, 1).await;
    let latest = f
        .runs
        .criterion_run(
            &CriterionScope::default(),
            "agent",
            &f.project,
            &cwd,
            "check",
        )
        .await
        .expect("query")
        .expect("new");
    assert_eq!(latest.run.id, second.id);
    assert_eq!(latest.run.state, RunState::Failed);
}

#[tokio::test]
async fn retry_cannot_follow_a_directory_replacement_or_resolve_a_later_restart() {
    if !in_a_fake_manager(
        module_path!(),
        "retry_cannot_follow_a_directory_replacement_or_resolve_a_later_restart",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    f.define("check", "true", SaveTo::ThisPc).await;
    let first = f.runs.start(target(&f, "check")).await.expect("original");
    end(&f, &first, 1).await;
    let review = f
        .runs
        .evidence(id(&first))
        .await
        .expect("read")
        .recheck
        .expect("offer");
    let second = f.runs.recheck(review.clone()).await.expect("retry");
    end(&f, &second, 0).await;
    let replacement = f.runs.restart(id(&first)).await.expect("manual restart");
    end(&f, &replacement, 1).await;
    let now = f.runs.evidence(id(&first)).await.expect("new attempt");
    assert!(now.rechecks.is_empty());
    assert_eq!(now.unresolved.len(), 1);
    assert!(
        f.runs
            .lineage(id(&second))
            .await
            .expect("old attempt")
            .previous
            .is_none()
    );
    assert!(f.runs.recheck(review).await.is_err());
    let review = now.recheck.expect("new review");
    let folder = f.root.path().join("repo");
    std::fs::rename(&folder, f.root.path().join("original")).expect("move");
    std::fs::create_dir(&folder).expect("swap");
    assert!(f.runs.recheck(review).await.is_err());
}

#[tokio::test]
async fn a_later_blocked_request_invalidates_an_earlier_criterion() {
    if !in_a_fake_manager(
        module_path!(),
        "a_later_blocked_request_invalidates_an_earlier_criterion",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    f.define("check", "true", SaveTo::ThisPc).await;
    let first = f.runs.start(target(&f, "check")).await.expect("start");
    end(&f, &first, 0).await;
    let cwd = f.root.path().join("repo").display().to_string();
    let blocked = BlockedStart {
        requested: "check".into(),
        origin: RunOrigin::Direct,
        blocked_by: first.id.clone(),
        attempt_id: first.attempt_id.clone(),
        at_ms: exit_record::now_ms(),
    };
    f.runs
        .blocked_start(first, blocked, vec![("check".into(), cwd.clone())])
        .await
        .expect("failure");
    assert!(
        f.runs
            .criterion_run(
                &CriterionScope::default(),
                "agent",
                &f.project,
                &cwd,
                "check"
            )
            .await
            .expect("criterion")
            .is_none()
    );
}

#[tokio::test]
async fn a_relative_check_in_the_same_worktree_counts_but_nested_repositories_do_not() {
    if !in_a_fake_manager(
        module_path!(),
        "a_relative_check_in_the_same_worktree_counts_but_nested_repositories_do_not",
    ) {
        return;
    }
    let f = fixture().await;
    owned_git(&f);
    let cwd = f.root.path().join("repo");
    let app = cwd.join("app");
    std::fs::create_dir(&app).expect("relative directory");
    f.runs
        .define(DefineRun {
            owner: None,
            project_id: Some(f.project.clone()),
            def: RunDef::Task(TaskDef {
                id: "check".into(),
                command: "true".into(),
                cwd: Some("app".into()),
                ..Default::default()
            }),
            save_to: SaveTo::ThisPc,
            expected: None,
            expect: None,
        })
        .await
        .expect("subfolder");
    let run = f.runs.start(target(&f, "check")).await.expect("start");
    end(&f, &run, 0).await;
    let proof = f
        .runs
        .criterion_run(
            &CriterionScope::default(),
            "agent",
            &f.project,
            cwd.to_str().expect("root"),
            "check",
        )
        .await
        .expect("result")
        .expect("scoped");
    assert_eq!(proof.validity, EvidenceValidity::Current);
    std::fs::create_dir(app.join(".git")).expect("nested checkout");
    let uncertain = f
        .runs
        .criterion_run(
            &CriterionScope::default(),
            "agent",
            &f.project,
            cwd.to_str().expect("root"),
            "check",
        )
        .await
        .expect("result")
        .expect("scoped");
    assert_ne!(uncertain.validity, EvidenceValidity::Current);
}
