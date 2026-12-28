use super::*;

#[tokio::test]
async fn storage_is_opt_in_and_measures_only_owned_regular_files_and_history_bytes() {
    let f = Fixture::new().await;
    let runs = f.root.path().join("runs");
    std::fs::create_dir(&runs).expect("runs");
    put(&f.db, vec![stored("one", &f.project, "한글", 1)]).await;
    let bytes: u64 =
        f.db.read(|tx| {
            tx.query_row(
                "SELECT length(CAST(body AS BLOB)) FROM runtime_runs WHERE id='one'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .expect("bytes");
    let summary = f
        .runs
        .summary(RunSummaryQuery::default())
        .await
        .expect("ordinary");
    let json = serde_json::to_value(summary).expect("json");
    assert!(json.get("storage").is_none());
    std::fs::write(runs.join("one.log"), "가").expect("data");
    std::fs::write(runs.join("two.log"), "logs").expect("data");
    std::fs::write(runs.join("one.exit"), "not a log").expect("data");
    std::fs::write(runs.join("name.extra.log"), "ignored").expect("unrelated");
    std::fs::create_dir(runs.join("directory.log")).expect("nested");
    #[cfg(unix)]
    std::os::unix::fs::symlink(runs.join("one.log"), runs.join("link.log")).expect("link");
    let measured = f.runs.measure_storage(runs.clone()).await.expect("summary");
    let usage = measured.storage.expect("storage");
    assert!(usage.rows >= u64::from(measured.active));
    assert_eq!((usage.rows, usage.record_bytes), (1, bytes));
    assert_eq!((usage.log_files, usage.log_bytes), (2, 7));
    assert_eq!(
        std::fs::read_to_string(runs.join("one.log")).expect("preserved"),
        "가"
    );
    let empty = f
        .runs
        .measure_storage(f.root.path().join("absent"))
        .await
        .expect("no logs")
        .storage
        .expect("measurement");
    assert_eq!(
        (empty.log_files, empty.log_bytes, empty.partial),
        (0, 0, false)
    );
    let partial = f
        .runs
        .measure_storage(runs.join("one.log"))
        .await
        .expect("bad directory")
        .storage
        .expect("measurement");
    assert!(partial.partial);
    assert_eq!(partial.rows, 1);
}
