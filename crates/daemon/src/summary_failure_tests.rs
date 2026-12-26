use super::*;

fn failure(project: &str, what: Failed, when: &str) -> Failure {
    Failure {
        project_id: (project != "개인").then(|| project.into()),
        project: project.into(),
        what,
        at_ms: at(when),
    }
}

#[tokio::test]
async fn failed_runs_and_schedules_of_the_day_are_listed_once() {
    let run = |kind, id: &str| Failed::Run {
        kind,
        id: id.into(),
        run_id: format!("r{}", id.len()),
    };
    let schedule = |id: &str| Failed::Schedule {
        id: id.into(),
        run_id: (id == "nightly").then(|| "r11".into()),
    };
    let fake = Fake {
        failures: vec![
            failure(
                "p",
                run(RunKind::Task, "build"),
                "2026-10-21T09:00:00+09:00",
            ),
            failure("p", run(RunKind::Task, "old"), "2026-10-20T09:00:00+09:00"),
            failure(
                "p",
                run(RunKind::Scheduled, "nightly-job"),
                "2026-10-21T03:00:00+09:00",
            ),
            failure("p", schedule("nightly"), "2026-10-21T03:00:00+09:00"),
            failure("q", schedule("hourly"), "2026-10-21T04:00:00+09:00"),
            failure("q", schedule("weekly"), "2026-10-14T04:00:00+09:00"),
        ],
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(
        out.contains("  - p: [build](devbox:run/r5) (작업)\n"),
        "{out}"
    );
    assert!(
        out.contains("  - p: [nightly-job](devbox:run/r11) (예약 실행)\n"),
        "{out}"
    );
    assert!(out.contains("  - q: 예약 hourly\n"), "{out}");
    for absent in ["old", "예약 nightly\n", "weekly"] {
        assert!(!out.contains(absent), "{absent}: {out}");
    }
}

#[tokio::test]
async fn the_day_summary_names_personal_failures() {
    let home = tempfile::tempdir().expect("owned home");
    let services = crate::build_services_for_test(home.path());
    let ended = at("2026-10-21T15:00:00+09:00");
    let body = serde_json::json!({"run":{"id":"own","projectId":null,"defId":"backup",
        "kind":"scheduled","state":"failed","exit":null,"startedMs":ended,"endedMs":ended,
        "restarts":0,"unit":"devbox-test-own.service","ready":false,"pid":null,"port":null,
        "attemptId":null},"restart":"no","start_limit":null,"worktree":null,
        "start_limit_notified":false})
    .to_string();
    services
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES('own','personal',NULL,?1,?2)",
                (ended, &body),
            )
        })
        .await
        .expect("recorded run");
    // Its folder is gone at the due time: the schedule fails before it has a run.
    let folder = home.path().canonicalize().expect("owned folder");
    for def in [
        serde_json::json!({"kind":"task","id":"backup","command":"true","cwd":folder}),
        serde_json::json!({"kind":"schedule","id":"daily","task":"backup","cron":"0 15 * * *"}),
        serde_json::json!({"kind":"task","id":"report","command":"true","cwd":folder}),
        serde_json::json!({"kind":"schedule","id":"nightly","task":"report","cron":"0 15 * * *"}),
    ] {
        let request = devbox_runtime::DefineRun {
            expected: None,
            owner: Some(devbox_runtime::RunOwner::Personal),
            project_id: None,
            def: serde_json::from_value(def).expect("definition"),
            save_to: devbox_runtime::SaveTo::ThisPc,
            expect: None,
        };
        services.runs.define(request).await.expect("saved");
    }
    services
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result,run_id)
                 VALUES('personal',NULL,'nightly',?1,'report','\"failed\"',NULL),
                       ('personal',NULL,'daily',?1,'backup','\"failed\"','own')",
                [ended],
            )
        })
        .await
        .expect("failed claim");
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&Live { s: services }, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(
        out.contains("  - 개인: [backup](devbox:run/own) (예약 실행)\n"),
        "{out}"
    );
    assert!(!out.contains("예약 daily"), "{out}");
    assert!(out.contains("  - 개인: 예약 nightly\n"), "{out}");
}

#[tokio::test]
async fn a_personal_failure_hides_no_projects_schedule() {
    let when = "2026-10-21T15:00:00+09:00";
    let scheduled = Failed::Run {
        kind: RunKind::Scheduled,
        id: "backup".into(),
        run_id: "own".into(),
    };
    // A project that happens to carry the name the personal runs are listed under.
    let mut project = failure(
        "개인",
        Failed::Schedule {
            id: "nightly".into(),
            run_id: Some("own".into()),
        },
        when,
    );
    project.project_id = Some("p".into());
    let fake = Fake {
        failures: vec![failure("개인", scheduled, when), project],
        ..Fake::default()
    };
    let out = compose(&fake, &day("2026-10-21"), at(when))
        .await
        .expect("compose");
    assert!(out.contains("  - 개인: 예약 nightly\n"), "{out}");
}

#[tokio::test]
async fn the_day_summary_counts_other_failed_schedules_per_owner() {
    let when = "2026-10-21T15:00:00+09:00";
    let schedule = |project: &str, id: &str| {
        failure(
            project,
            Failed::Schedule {
                id: id.into(),
                run_id: None,
            },
            when,
        )
    };
    let fake = Fake {
        failures: vec![
            schedule("개인", "daily"),
            schedule("p", "weekly"),
            schedule("개인", "nightly"),
            schedule("개인", "backup"),
            schedule("p", "daily"),
        ],
        ..Fake::default()
    };
    let out = compose(&fake, &day("2026-10-21"), at(when))
        .await
        .expect("compose");
    assert!(out.contains("  - 개인: 예약 daily 외 2개\n"), "{out}");
    assert!(out.contains("  - p: 예약 weekly 외 1개\n"), "{out}");
    assert_eq!(out.matches(": 예약 ").count(), 2);
}
