//! Filters, pages and timing of `runtime.overview`.
use crate::{
    overview_tests::{add, all, ask, claim, define, ids, put, schedule, service, stored, task},
    service::PAGE_BYTES,
    service_tests::Fixture,
    *,
};
use devbox_protocol::Fail;

fn invalid_cursor(result: Result<Overview, Fail<RuntimeError>>) {
    assert!(matches!(
        result,
        Err(Fail::Domain(RuntimeError::InvalidCursor))
    ));
}

#[tokio::test]
async fn pages_come_from_one_read() {
    let f = Fixture::new().await;
    define(
        &f,
        &f.project,
        (0..300).map(|n| task(&format!("t{n:03}"))).collect(),
    )
    .await;
    let next = |cursor: &Option<OverviewCursor>| OverviewQuery {
        cursor: cursor.clone(),
        ..all()
    };

    let first = ask(&f, all()).await;
    assert_eq!(first.rows.len(), 256);
    f.db.write(|_| Ok(())).await.expect("a note was saved");
    let second = ask(&f, next(&first.next_cursor)).await;
    assert_eq!(second.rows.len(), 44);
    assert_eq!(second.next_cursor, None);
    assert_eq!(
        (second.rev, second.read_ms),
        (first.rev.clone(), first.read_ms)
    );
    assert_eq!(second.rows[0].id, "t256");

    let mut past = first.next_cursor.clone().expect("cursor");
    past.offset = 300;
    invalid_cursor(f.runs.overview(next(&Some(past))).await);

    f.runs
        .save_run(&stored(
            "ended",
            &f.project,
            "t000",
            1,
            RunKind::Task,
            RunState::Exited,
        ))
        .await
        .expect("a run ended");
    invalid_cursor(f.runs.overview(next(&first.next_cursor)).await);

    let oldest = ask(&f, all()).await.next_cursor;
    for _ in 0..4 {
        ask(&f, all()).await;
    }
    invalid_cursor(f.runs.overview(next(&oldest)).await);

    let renamed = ask(&f, all()).await.next_cursor;
    add(&f, "another").await;
    invalid_cursor(f.runs.overview(next(&renamed)).await);
}

#[tokio::test]
async fn a_page_stays_within_its_byte_budget() {
    let f = Fixture::new().await;
    // Each row names its definition twice, so 256 of these would be 2 MiB.
    let definition = "d".repeat(4_000);
    put(
        &f,
        (0..200)
            .map(|n| {
                let id = format!("run-{n:03}");
                stored(
                    &id,
                    &f.project,
                    &definition,
                    1,
                    RunKind::Task,
                    RunState::Running,
                )
            })
            .collect(),
    )
    .await;

    let mut listed = Vec::new();
    let mut cursor = None;
    loop {
        let page = ask(&f, OverviewQuery { cursor, ..all() }).await;
        let bytes = serde_json::to_vec(&page).expect("page").len();
        assert!(bytes <= PAGE_BYTES, "{bytes}");
        cursor = page.next_cursor.clone();
        if cursor.is_some() {
            // Full: one more row would not have fitted.
            let row = serde_json::to_vec(&page.rows[0]).expect("row").len();
            assert!(bytes + 2 * row > PAGE_BYTES, "{bytes}");
            assert!(page.rows.len() < 256);
        }
        listed.extend(
            page.rows
                .into_iter()
                .map(|row| row.run.expect("live").run.id),
        );
        if cursor.is_none() {
            break;
        }
    }
    let expected: Vec<_> = (0..200).map(|n| format!("run-{n:03}")).collect();
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn a_snapshot_left_idle_for_thirty_seconds_is_dropped() {
    let f = Fixture::new().await;
    define(
        &f,
        &f.project,
        (0..300).map(|n| task(&format!("t{n:03}"))).collect(),
    )
    .await;
    let cursor = ask(&f, all()).await.next_cursor;
    let next = || OverviewQuery {
        cursor: cursor.clone(),
        ..all()
    };

    f.runs.pages.age(std::time::Duration::from_secs(29));
    // Using it starts the thirty seconds again.
    ask(&f, next()).await;
    f.runs.pages.age(std::time::Duration::from_secs(29));
    ask(&f, next()).await;
    f.runs.pages.age(std::time::Duration::from_secs(30));
    invalid_cursor(f.runs.overview(next()).await);
}

#[tokio::test]
async fn filters_select_and_bind_the_cursor() {
    let f = Fixture::new().await;
    define(
        &f,
        &f.project,
        vec![
            service("web"),
            task("build"),
            task("t"),
            schedule("nightly", "t"),
            schedule("unknown", "t"),
            schedule("weekly", "t"),
        ],
    )
    .await;
    let mut failed = stored("f", &f.project, "build", 1, RunKind::Task, RunState::Exited);
    failed.run.exit = Some(exit_record::ExitRecord {
        attempt_id: "a".into(),
        code: Some(1),
        signal: None,
        ended_ms: 2,
        by: exit_record::ExitSource::Wrapper,
        service_result: None,
    });
    let live = stored(
        "l",
        &f.project,
        "web",
        1,
        RunKind::Service,
        RunState::Running,
    );
    put(&f, vec![failed, live]).await;
    claim(&f, &f.project, "nightly", 1, ScheduleOutcome::Failed, "f").await;
    claim(&f, &f.project, "unknown", 1, ScheduleOutcome::Unknown, "f").await;
    claim(&f, &f.project, "weekly", 1, ScheduleOutcome::Claimed, "f").await;

    let text = OverviewQuery {
        text: Some("WE".into()),
        ..all()
    };
    assert_eq!(ids(&ask(&f, text).await), ["web", "weekly"]);
    let kinds = OverviewQuery {
        kinds: vec![OverviewGroup::Schedule],
        ..all()
    };
    assert_eq!(ids(&ask(&f, kinds).await), ["nightly", "unknown", "weekly"]);
    let states = |state| OverviewQuery {
        states: vec![state],
        ..all()
    };
    assert_eq!(
        ids(&ask(&f, states(OverviewState::Failed)).await),
        ["build", "nightly"]
    );
    assert_eq!(
        ids(&ask(&f, states(OverviewState::Live)).await),
        ["web", "weekly"]
    );
    assert_eq!(
        ids(&ask(&f, states(OverviewState::Other)).await),
        ["t", "unknown"]
    );
    let long = OverviewQuery {
        text: Some("x".repeat(500)),
        ..all()
    };
    assert!(ask(&f, long).await.rows.is_empty());

    define(
        &f,
        &f.project,
        (0..300).map(|n| task(&format!("z{n:03}"))).collect(),
    )
    .await;
    let cursor = ask(&f, all()).await.next_cursor;
    assert!(cursor.is_some());
    invalid_cursor(
        f.runs
            .overview(OverviewQuery {
                text: Some("z".into()),
                cursor,
                ..all()
            })
            .await,
    );
}

/// `DEVBOX_MEASURE=1`, with `TMPDIR` on a real disk: the database is large.
#[tokio::test]
#[ignore = "measures by hand"]
async fn overview_budget() {
    if std::env::var_os("DEVBOX_MEASURE").is_none() {
        return;
    }
    let f = Fixture::new().await;
    let mut projects = vec![f.project.clone()];
    for n in 1..20 {
        projects.push(add(&f, &format!("p{n:02}")).await);
    }
    for project in &projects {
        define(
            &f,
            project,
            (0..30).map(|n| task(&format!("t{n:02}"))).collect(),
        )
        .await;
    }
    f.db.write(|tx| {
        for n in 0..200 {
            crate::store::define(tx, &RunOwner::Personal, &task(&format!("mine-{n:03}")))?;
        }
        Ok(())
    })
    .await
    .expect("personal definitions");
    for chunk in 0..20_u64 {
        put(
            &f,
            (0..10_000_u64)
                .map(|n| {
                    let n = chunk * 10_000 + n;
                    let project = &projects[(n % 20) as usize];
                    let definition = format!("t{:02}", n / 20 % 30);
                    let state = if n % 20_000 == 0 {
                        RunState::Running
                    } else {
                        RunState::Exited
                    };
                    stored(
                        &format!("run-{n:06}"),
                        project,
                        &definition,
                        n,
                        RunKind::Task,
                        state,
                    )
                })
                .collect(),
        )
        .await;
    }
    let mut times = Vec::new();
    for _ in 0..100 {
        let started = std::time::Instant::now();
        ask(&f, all()).await;
        times.push(started.elapsed());
    }
    times.sort();
    eprintln!(
        "overview p50={:?} p95={:?} max={:?}",
        times[49], times[94], times[99]
    );
    assert!(times[94] <= std::time::Duration::from_millis(300));
}
