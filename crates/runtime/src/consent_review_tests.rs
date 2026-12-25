use super::*;

#[tokio::test]
async fn review_edit_and_delete_sync_their_changes() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE saved_with(level INTEGER);
         CREATE TRIGGER edited AFTER UPDATE ON runtime_definitions
         BEGIN INSERT INTO saved_with SELECT synchronous FROM pragma_synchronous; END;
         CREATE TRIGGER removed AFTER DELETE ON runtime_definitions
         BEGIN INSERT INTO saved_with SELECT synchronous FROM pragma_synchronous; END;",
            )
        })
        .await
        .expect("triggers");
    save(&h.f, step(&h.f, "first", "echo changed", &[])).await;
    assert_eq!(h.preview().await.state, ScheduleUse::Changed);
    confirm(&h.f, "daily", BASE).await;
    h.f.runs
        .undefine(UndefineRun {
            owner: Some(RunOwner::Personal),
            project_id: None,
            id: "daily".into(),
            expected: None,
        })
        .await
        .expect("remove");
    assert_eq!(confirmed(&h.f).await, None);
    let levels: Vec<i64> =
        h.f.db
            .read(|tx| {
                tx.prepare("SELECT level FROM saved_with")?
                    .query_map([], |row| row.get(0))?
                    .collect()
            })
            .await
            .expect("levels");
    assert_eq!(levels, [2, 2]);
}
