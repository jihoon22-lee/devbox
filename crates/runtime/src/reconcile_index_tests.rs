use super::*;
use std::collections::HashSet;

const INSTANCE: &str = "test-task-7";

#[tokio::test]
async fn a_damaged_sort_column_cannot_block_recovery_of_another_owner() {
    let f = Fixture::new().await;
    let other = other_project(&f).await;
    let mut live = stored("live", &other, "task", 20);
    live.run.state = RunState::Running;
    live.run.unit = unit("live");
    let mut loaded = stored("loaded", &f.project, "task", 10);
    loaded.run.unit = unit("loaded");
    put(&f.db, vec![live, loaded]).await;
    f.db.write(|tx| {
        tx.execute(
            "UPDATE runtime_runs SET started_ms='bad-time' WHERE id='loaded'",
            [],
        )?;
        let units = HashSet::from([unit("loaded")]);
        assert_eq!(
            run_store::reconcile_candidate_ids(tx, INSTANCE, &units)?,
            ["live", "loaded"]
        );
        Ok(())
    })
    .await
    .expect("fall back to the validated body timestamp");
}

fn unit(id: &str) -> String {
    format!("devbox-{INSTANCE}-run-{id}.service")
}

#[tokio::test]
async fn startup_keeps_loaded_and_live_rows_once_and_checks_the_full_owned_unit() {
    let f = Fixture::new().await;
    let mut rows = Vec::new();
    for (id, started, live) in [
        ("first", 20, true),
        ("also-loaded", 15, true),
        ("a", 10, false),
        ("b", 10, true),
        ("older", 5, false),
        ("absent", 30, false),
        ("wrong", 40, false),
        ("swapped", 50, false),
        ("unrelated", 60, false),
    ] {
        let mut row = stored(id, &f.project, "task", started);
        if live {
            row.run.state = RunState::Running;
        }
        row.run.unit = match id {
            "wrong" => unit("swapped"),
            "swapped" => unit("wrong"),
            "unrelated" => "devbox-other-run-unrelated.service".into(),
            _ => unit(id),
        };
        rows.push(row);
    }
    put(&f.db, rows).await;
    f.db.read(|tx| {
        let units = HashSet::from([
            unit("also-loaded"),
            unit("a"),
            unit("older"),
            unit("wrong"),
            unit("missing"),
            "devbox-other-run-unrelated.service".into(),
            "devbox-test-task-7-run-absent.scope".into(),
        ]);
        assert_eq!(
            run_store::reconcile_candidate_ids(tx, INSTANCE, &units)?,
            ["first", "also-loaded", "a", "b", "older"]
        );
        Ok(())
    })
    .await
    .expect("ordered candidates");
}

/// Report the cost of the real decoding and ordering path with a file-backed
/// database. The ordinary suite checks the plans and results without a clock.
#[tokio::test]
#[ignore = "measure startup over 100,000 completed runs on disk"]
async fn measure_startup_candidate_selection() {
    for size in [10_000, 100_000] {
        let f = Fixture::new().await;
        let project = f.project.clone();
        f.db.write(move |tx| {
            for i in 0..size + 10 {
                let id = format!("{i:032x}");
                let mut row = stored(&id, &project, "task", i);
                row.run.unit = unit(&id);
                if i >= size {
                    row.run.state = RunState::Running;
                }
                run_store::put(tx, &row)?;
            }
            Ok(())
        })
        .await
        .expect("history");
        let samples =
            f.db.read(move |tx| {
                let units = [12, 33, 84, 85, size + 3, size + 7]
                    .map(|i| unit(&format!("{i:032x}")))
                    .into();
                let expected: Vec<_> = (size..size + 10)
                    .rev()
                    .chain([85, 84, 33, 12])
                    .map(|i| format!("{i:032x}"))
                    .collect();
                let mut samples = Vec::new();
                for _ in 0..90 {
                    let start = std::time::Instant::now();
                    let actual = run_store::reconcile_candidate_ids(tx, INSTANCE, &units)?;
                    samples.push(start.elapsed().as_micros());
                    assert_eq!(actual, expected);
                }
                Ok(samples)
            })
            .await
            .expect("measure");
        println!("completed={size} candidates=14 micros={samples:?}");
    }
}
