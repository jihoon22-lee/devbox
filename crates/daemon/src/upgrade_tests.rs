//! Upgrade the released schema as a whole, including the durable queue and a partial upgrade.
use super::migrations;
use devbox_core::{Db, Migration};

fn released(m: &Migration) -> bool {
    match m.domain {
        "projects" => m.version <= 3,
        "agents" => m.version <= 8,
        "runtime" => m.version <= 7,
        "api" => m.version == 1,
        "workflows" => false,
        _ => true,
    }
}

async fn check_preserved(db: &Db) {
    let count: i64 = db.read(|tx| tx.query_row(
        r#"SELECT (SELECT count(*) FROM agents_instructions WHERE id='q' AND state='queued' AND place=1 AND json_extract(body,'$.content.text')='queued text')
         + (SELECT count(*) FROM agents_instructions WHERE id='u' AND state='unknown' AND place=2 AND json_extract(body,'$.content.text')='unconfirmed')
         + (SELECT count(*) FROM runtime_schedule_state WHERE owner='project:p' AND id='schedule' AND cursor_ms=90 AND approval_stamp='confirmed' AND confirmed_digest='digest')
         + (SELECT count(*) FROM runtime_schedule_claims WHERE owner='project:p' AND schedule_id='schedule' AND at_ms=90 AND result='"claimed"' AND run_id IS NULL)
         + (SELECT count(*) FROM projects_projects WHERE id='p' AND name='sample')
         + (SELECT count(*) FROM runtime_runs WHERE id='r' AND def_id='test' AND json_extract(body,'$.run.state')='exited')
         + (SELECT count(*) FROM api_reviews WHERE digest='checked')"#, [], |r| r.get(0)))
        .await.expect("read old rows");
    assert_eq!(count, 7);
    let input: String = db
        .read(|tx| {
            tx.query_row(
                "SELECT body FROM agents_instructions WHERE id='u'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .expect("unconfirmed input");
    let stored: devbox_agents::StoredInstruction =
        serde_json::from_str(&input).expect("usable stored instruction");
    assert_eq!(stored.sent_ms, Some(4));
}

#[tokio::test]
async fn v120_recovers_a_partial_upgrade_and_does_not_replay_old_work() {
    let home = tempfile::tempdir().expect("fixture");
    let path = home.path().join("devbox.db");
    let backups = home.path().join("backups");
    let current = migrations();
    let old: Vec<_> = current.iter().copied().filter(released).collect();
    let db = Db::open(&path, &backups, "1.1.1", &old).expect("open released schema");
    db.write(|tx| tx.execute_batch(
        r#"INSERT INTO projects_projects VALUES('p','sample','/home/test/projects/sample',1,1,'');
         INSERT INTO agents_tasks(id,state,updated_ms,body) VALUES('a','idle',5,'{}');
         INSERT INTO agents_chats(id,generation,applied_seq,change,body) VALUES('a',1,3,1,'{}');
         INSERT INTO agents_instructions VALUES
          ('q','a',1,'queued',2,'hash','{"content":{"type":"text","text":"queued text"},"atMs":3}'),
          ('u','a',2,'unknown',1,'hash2','{"content":{"type":"text","text":"unconfirmed"},"atMs":5,"sentMs":4}');
         INSERT INTO runtime_schedule_state(owner,project_id,id,definition,cursor_ms,approval_stamp,confirmed_digest)
          VALUES ('project:p','p','schedule','{"def":{"task":"test"}}',90,'confirmed','digest');
         INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result)
          VALUES ('project:p','p','schedule',90,'test','"claimed"');
         INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES('r','project:p','p',3,
          '{"run":{"id":"r","projectId":"p","defId":"test","kind":"task","state":"exited","startedMs":3,"endedMs":4,"restarts":0,"unit":"test.service","ready":false},"restart":"no","start_limit_notified":false}');
         INSERT INTO api_reviews VALUES('project','sample','checked',3);"#))
        .await.expect("existing project, instruction, run and review");
    drop(db);
    let mut interrupted = current.clone();
    let last = interrupted
        .iter_mut()
        .find(|m| m.domain == "api" && m.version == 2)
        .expect("connections upgrade");
    last.sql = "CREATE TABLE partial_connection(id TEXT); INSERT INTO absent VALUES('x');";
    assert!(Db::open(&path, &backups, "1.2.0", &interrupted).is_err());
    let db = Db::open(&path, &backups, "1.2.0", &current)
        .expect("resume without replacing original backup");
    check_preserved(&db).await;
    let pending: i64 = db
        .read(|tx| {
            tx.query_row(
                "SELECT (SELECT count(*) FROM agents_attention)
             + (SELECT count(*) FROM runtime_evidence)
             + (SELECT count(*) FROM runtime_blocked)
             + (SELECT count(*) FROM projects_workspaces)
             + (SELECT count(*) FROM api_external_tasks)
             + (SELECT count(*) FROM workflow_deliveries)
             + (SELECT count(*) FROM sqlite_schema WHERE name='partial_connection')
             + (SELECT count(*) FROM pragma_foreign_key_check)",
                [],
                |r| r.get(0),
            )
        })
        .await
        .expect("all new tables");
    assert_eq!(pending, 0);
    drop(db);
    assert!(Db::open(&path, &backups, "1.1.1", &old).is_err());
    let saved = backups.join("devbox-pre-1.2.0.db");
    let restored = home.path().join("restored.db");
    std::fs::copy(saved, &restored).expect("preserve the backup");
    let original = Db::open(&restored, &home.path().join("restore"), "1.1.1", &old)
        .expect("read the pre-upgrade state");
    check_preserved(&original).await;
}

#[tokio::test]
async fn grants_and_claims_survive_restart_without_orphaning_authority() {
    let home = tempfile::tempdir().expect("fixture");
    let open = || {
        Db::open(
            &home.path().join("devbox.db"),
            &home.path().join("backups"),
            "1.2.0",
            &migrations(),
        )
        .expect("open workflow fixture")
    };
    let db = open();
    db.write_durable(|tx| {
        tx.execute_batch(
            "INSERT INTO workflow_definitions(id,version,body) VALUES('d',1,'{}');
             INSERT INTO workflow_runs(id,definition,version,updated_ms,state,body) VALUES('r','d',1,1,'waiting','{}');
             INSERT INTO workflow_steps(run_id,step,state,body) VALUES('r','s','waiting','{}');
             INSERT INTO workflow_grants(run_id,expires_ms,body) VALUES('r',5,'{}');
             INSERT INTO workflow_deliveries(run_id,step,cause,request,state,body) VALUES('r','s','event','one','pending','{}');",
        )
    })
    .await
    .expect("claim before delivery");
    drop(db);
    let db = open();
    for (cause, request) in [("event", "other"), ("next", "one")] {
        let duplicate = db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO workflow_deliveries(run_id,step,cause,request,state,body)
                 VALUES ('r','s',?1,?2,'pending','{}') ON CONFLICT DO NOTHING",
                    [cause, request],
                )
            })
            .await
            .expect("deduplicate");
        assert_eq!(duplicate.0, 0);
    }
    db.write(|tx| tx.execute_batch("DELETE FROM workflow_runs WHERE id='r'"))
        .await
        .expect("delete test run");
    let left: i64 = db
        .read(|tx| {
            tx.query_row(
                "SELECT (SELECT count(*) FROM workflow_steps)
             + (SELECT count(*) FROM workflow_grants) + (SELECT count(*) FROM workflow_deliveries)",
                [],
                |row| row.get(0),
            )
        })
        .await
        .expect("inspect dependents");
    assert_eq!(left, 0);
}
