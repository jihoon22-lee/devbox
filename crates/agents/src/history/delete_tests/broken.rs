use super::*;

#[tokio::test]
async fn a_broken_task_does_not_stop_the_others() {
    let f = service().await;
    let work = Path::new("/owned/work");
    let mut ids = vec![];
    for title in ["하나", "둘", "셋"] {
        ids.push(seed(&f, title, work, "답").await);
    }
    let broken = ids[1].clone();
    let write = f
        .svc
        .db
        .write(move |tx| tx.execute("UPDATE agents_tasks SET body='{' WHERE id=?1", [broken]));
    write.await.expect("break");
    let mut told = f.svc.hub.subscribe(AgentsHistoryDeletedTopic::NAME);
    let asked = DeleteHistory {
        ids: ids.clone(),
        confirmed_cleanup: vec![],
    };
    let answer = f.svc.delete_history(asked).await;
    assert!(matches!(answer, Err(Fail::Internal(_))), "{answer:?}");
    let asked = GetDeleted { ids: ids.clone() };
    let gone = f.svc.deleted(asked).await.expect("deleted");
    assert_eq!(gone.ids, [ids[0].clone(), ids[2].clone()]);
    let Some(HubMessage::Event { payload, .. }) = soon(told.recv()).await else {
        panic!("no event");
    };
    assert_eq!(&*payload, serde_json::to_string(&gone).expect("json"));
    assert!(folder(&f, &ids[1]).join("run.sh").is_file());
}
