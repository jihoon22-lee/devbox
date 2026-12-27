use super::*;
use crate::problem_store::MAX_PROBLEMS;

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
            1
        );
        assert_eq!(scan().await, 1);
        assert_eq!(scan().await, 0);
        let result = service
            .problem_result(ProblemsQuery {
                project_id: "project".into(),
                cursor: None,
                limit: None,
            })
            .expect("current");
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].source, "run:recent");
        assert_eq!(result.items[0].line, 7);
        assert!(recent.path.is_file());
        service.shutdown().await;
    }
}
