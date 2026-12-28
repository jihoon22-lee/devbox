use super::*;
use crate::problem_store::MAX_PROBLEMS;
use std::io::Write;

#[tokio::test]
async fn a_full_project_replays_skipped_diagnostics_after_old_rows_retire() {
    for live in [false, true] {
        let root = tempfile::tempdir().expect("owned directory");
        let service = ObserveService::default();
        let hub = Hub::new();
        let old = run(root.path(), "old", "one");
        let mut recent = run(root.path(), "recent", "one");
        recent.started_ms = 2;
        service
            .apply_problem_batch(
                old,
                (1..=MAX_PROBLEMS as u32).map(problem).collect(),
                false,
                &hub,
            )
            .expect("fill");
        std::fs::write(
            &recent.path,
            record("s", &attempt_marker("one")) + &record("e", "foo.ts(7,1): error latest"),
        )
        .expect("fixture");
        let scan = || async {
            let batch = service.read_problem_batch(&recent).await.expect("read");
            let count = batch.problems.len();
            service
                .commit_problem_batch(recent.clone(), batch, live, &hub)
                .await
                .expect("record");
            count
        };
        assert_eq!(scan().await, 1);
        assert_eq!(scan().await, 0, "no replay until space is available");
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&recent.path)
            .expect("owned log");
        for line in 8..=10 {
            file.write_all(record("e", &format!("foo.ts({line},1): error next")).as_bytes())
                .expect("append");
            assert_eq!(scan().await, 0, "a growing log must also wait for space");
        }
        for i in 0..if live { 128 } else { 127 } {
            let mut filler = run(root.path(), &format!("empty-{i}"), "one");
            filler.started_ms = 3 + i;
            service
                .apply_problem_batch(filler, vec![], false, &hub)
                .expect("rotate");
        }
        // Cancellation after reading must not consume the postponed diagnostics.
        assert_eq!(
            service
                .read_problem_batch(&recent)
                .await
                .expect("cancelled")
                .problems
                .len(),
            4
        );
        assert_eq!(scan().await, 4);
        assert_eq!(scan().await, 0);
        let result = service
            .problem_result(ProblemsQuery {
                project_id: "project".into(),
                cursor: None,
                limit: None,
            })
            .expect("current");
        assert_eq!(result.items.len(), 4);
        for (row, line) in result.items.iter().zip(7..=10) {
            assert_eq!(row.source, "run:recent");
            assert_eq!(row.line, line);
        }
        assert!(recent.path.is_file());
        service.shutdown().await;
    }
}

#[tokio::test]
async fn a_partial_tail_waits_for_capacity_but_a_new_attempt_can_replace_its_old_rows() {
    let dir = tempfile::tempdir().expect("owned directory");
    let service = ObserveService::default();
    let hub = Hub::new();
    let mut active = run(dir.path(), "active", "one");
    service
        .record_problem_batch(
            active.clone(),
            (1..=MAX_PROBLEMS as u32).map(problem).collect(),
            false,
            true,
            &hub,
        )
        .expect("fill");
    let text = record("s", &attempt_marker("one")) + &record("e", "foo.ts(1,1): error over");
    std::fs::write(&active.path, text + "unfinished").expect("partial log");
    let batch = service.read_problem_batch(&active).await.expect("scan");
    assert_eq!(batch.problems.len(), 1);
    service
        .commit_problem_batch(active.clone(), batch, true, &hub)
        .await
        .expect("record limit");
    let next = service.read_problem_batch(&active).await.expect("defer");
    assert!(next.problems.is_empty(), "capacity is still exhausted");
    active.attempt_id = Some("two".into());
    std::fs::write(
        &active.path,
        record("s", &attempt_marker("two")) + &record("e", "foo.ts(6,1): error new"),
    )
    .expect("replace attempt");
    let batch = service.read_problem_batch(&active).await.expect("new scan");
    assert_eq!(batch.problems.len(), 1);
    assert_eq!(batch.problems[0].line, 6);
    service
        .commit_problem_batch(active, batch, true, &hub)
        .await
        .expect("record replacement");
    let result = service
        .problem_result(ProblemsQuery {
            project_id: "project".into(),
            cursor: None,
            limit: None,
        })
        .expect("current");
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].line, 6);
    service.shutdown().await;
}
