//! The history fixture also has an enabled parent and a deleted child.
use super::*;

pub(super) async fn seed_child(f: &Fixture, id: &str) -> String {
    // Leave the second child's news in place until the parent is deleted.
    let other = seed(f, "other", Path::new("/owned/other"), "second answer").await;
    let remaining = other.clone();
    let child = seed(f, "child", Path::new("/owned/work"), "answer").await;
    let (parent, bound) = (id.to_owned(), child.clone());
    f.svc
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO agents_lines VALUES ('line',3)", [])?;
            tx.execute(
                "INSERT INTO agents_delegation VALUES (?1,'line',1,1,?2)",
                [&parent, r#"{"next":1,"pairs":[],"refused":null}"#],
            )?;
            tx.execute(
                "INSERT INTO agents_calls VALUES (?1,1,'one','turn','hash','told','{}')",
                [&parent],
            )?;
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,body)
                VALUES (?1,1,'line','bound',?2,'request',json_object('child',?2)),
                       (?1,2,'line','bound',?3,'second',json_object('child',?3))",
                [&parent, &bound, &remaining],
            )?;
            tx.execute(
                "INSERT INTO agents_news(parent,number,task,generation,what,mark,at_ms,taken)
                VALUES (?1,1,?2,1,'finished','child',1,1),(?1,2,?3,1,'finished','other',2,1)",
                [&parent, &bound, &remaining],
            )?;
            tx.execute(
                "UPDATE agents_tasks SET body=json_set(body,'$.delegatedBy',?1) WHERE id IN (?2,?3)",
                [&parent, &bound, &remaining],
            )
        })
        .await
        .expect("delegation");
    assert_eq!(delete(f, &[&child]).await, all_deleted(&[&child]));
    assert_eq!(tables(&everywhere(f, &child).await), ["agents_deleted"]);
    let used = f
        .svc
        .db
        .read(|tx| tx.query_row("SELECT used FROM agents_lines", [], |r| r.get::<_, u32>(0)));
    assert_eq!(used.await.expect("used"), 3);
    other
}
