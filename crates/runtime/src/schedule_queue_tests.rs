use super::*;
use crate::personal_run_tests::{fixture, folder, save};
use std::{sync::OnceLock, time::Duration};
use tokio::sync::Notify;

pub(super) async fn scheduled(f: &Fixture, id: &str, task: &str) {
    f.runs
        .define(DefineRun {
            expected: None,
            expect: None,
            owner: Some(RunOwner::Personal),
            project_id: None,
            save_to: SaveTo::ThisPc,
            def: RunDef::Schedule(ScheduleDef {
                id: id.into(),
                task: task.into(),
                cron: "* * * * * *".into(),
                tz: Some("UTC".into()),
                missed: MissedPolicy::RunOnce,
            }),
        })
        .await
        .expect("schedule");
    confirm(f, id, BASE).await;
}

#[tokio::test]
async fn review_a_later_schedule_gets_a_turn_while_the_first_is_preparing() {
    let f = fixture().await;
    for id in ["a", "b"] {
        save(&f, id, &folder(&f, id), &[]).await;
        scheduled(&f, &format!("schedule-{id}"), id).await;
    }
    let now = Arc::new(AtomicI64::new(BASE + 1000));
    let started = Arc::new(Mutex::new(vec![]));
    let scheduler = make_scheduler(&f, now.clone(), started.clone());
    let gate = Arc::new([Notify::new(), Notify::new()]);
    let first = crate::personal_schedule::COMPARED.scope(gate.clone(), scheduler.tick(false));
    let second = async {
        gate[0].notified().await;
        now.store(BASE + 2000, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(3), async {
            scheduler.tick(false).await.expect("next scan");
            loop {
                if !started.lock().expect("started").is_empty() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the second schedule must not wait");
        assert_eq!(started.lock().expect("started")[0][0].id(), "b");
        gate[1].notify_one();
    };
    let (one, ()) = tokio::join!(first, second);
    one.expect("first scan");
    scheduler.drain().await;
}

#[tokio::test]
async fn review_old_claim_retry_leaves_new_work_alone() {
    static BUSY: OnceLock<Notify> = OnceLock::new();
    let f = fixture().await;
    let insert = |at| {
        format!(
            r#"INSERT INTO runtime_schedule_claims(owner,schedule_id,task,at_ms,result) VALUES('personal','daily','task',{at},'"claimed"')"#
        )
    };
    let old = insert(1);
    f.db.write(move |tx| {
        tx.execute_batch(&old)?;
        tx.busy_handler(Some(|_| {
            BUSY.get_or_init(Notify::new).notify_one();
            false
        }))
    })
    .await
    .expect("old claim");
    let other = rusqlite::Connection::open(f.root.path().join("index.db")).expect("fixture");
    other.execute_batch("BEGIN IMMEDIATE").expect("hold writer");
    let (_, ()) = tokio::join!(f.runs.settle_open_claims(), async {
        BUSY.get_or_init(Notify::new).notified().await;
        other.execute_batch(&insert(2)).expect("later claim");
        other.execute_batch("COMMIT").expect("release writer");
    });
    let outcomes: Vec<_> = restart::claims(&f)
        .await
        .into_iter()
        .map(|(_, _, o)| o)
        .collect();
    assert_eq!(
        outcomes,
        [ScheduleOutcome::Unknown, ScheduleOutcome::Claimed]
    );
}

#[tokio::test]
async fn review_project_read_cannot_suspend_personal_timers() {
    let f = fixture().await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    scheduled(&f, "daily", "task").await;
    let gate = Arc::new([Notify::new(), Notify::new()]);
    let now = Arc::new(AtomicI64::new(BASE));
    let started = Arc::new(Mutex::new(vec![]));
    let mut scheduler = make_scheduler(&f, now.clone(), started.clone());
    scheduler.project_gate = Some(gate.clone());
    let watch = tokio::spawn(scheduler.start());
    gate[0].notified().await;
    now.store(BASE + 1000, Ordering::SeqCst);
    f.runs.changed(&RunOwner::Personal, f.db.rev());
    tokio::time::timeout(Duration::from_secs(4), async {
        while started.lock().expect("started").is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("personal runs during suspended project read");
    gate[1].notify_one();
    watch.await.expect("watch").expect("started").stop().await;
}
