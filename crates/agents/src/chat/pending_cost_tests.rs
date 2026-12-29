//! Keep the SQLite statement cost separate from a full chat change. This uses
//! the normal file-backed database, SQLite options, serialization and announcements.
use super::*;
use crate::chat::{
    apply_fixture::{ended, event, started},
    queue_tests::{asked, send_next},
};
use devbox_harness::adapter::{Event, TurnEnd};
use std::time::Instant;

async fn settled(f: &Fixture) {
    f.write("a", |tx, _, _| {
        tx.execute_batch(
            "WITH RECURSIVE ids(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM ids WHERE n<10000)
             INSERT INTO agents_instructions SELECT 'old-'||n,'a',n,'accepted',1,'h','{}' FROM ids",
        )
    })
    .await;
}

#[tokio::test]
#[ignore = "measure reservation writes over 10,000 settled instructions"]
async fn measure_pending_instruction_changes() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    settled(&f).await;
    let counts = f
        .svc
        .db
        .read(|tx| {
            let mut times = Vec::new();
            for _ in 0..90 {
                let start = Instant::now();
                let values = chats::waiting(tx, "a")?;
                times.push(start.elapsed().as_nanos());
                assert_eq!(values, (0, false));
            }
            Ok(times)
        })
        .await
        .expect("count");
    println!("pending-count ns={counts:?}");

    let mut measurements = Vec::new();
    for index in 0..93 {
        let mut statements = 0;
        let mut elapsed = 0;
        for (version, state) in [
            InstructionState::Queued,
            InstructionState::Sending,
            InstructionState::Accepted,
        ]
        .into_iter()
        .enumerate()
        {
            let mut row = instruction(&format!("trial-{index}"), state);
            row.version += version as u32;
            let start = Instant::now();
            statements += f
                .write("a", move |tx, chat, _| {
                    let start = Instant::now();
                    chats::put_instruction(tx, chat, &row)?;
                    Ok(start.elapsed().as_nanos())
                })
                .await;
            elapsed += start.elapsed().as_nanos();
            let summary = f.svc.get("a").await.expect("task").chat.expect("summary");
            assert_eq!(
                summary.waiting,
                u32::from(state == InstructionState::Queued)
            );
            assert!(!summary.unknown);
        }
        if index >= 3 {
            measurements.push([statements, elapsed]);
        }
    }
    println!("pending-statement-and-three-transactions ns={measurements:?}");
}

#[tokio::test]
#[ignore = "measure submit, send and acknowledge without an external tool"]
async fn measure_pending_path() {
    let f = Fixture::new();
    f.running("a").await;
    settled(&f).await;
    let mut measurements = Vec::new();
    for index in 0..93 {
        let request = format!("reservation-{index}");
        let accepted = event(Event::Accepted {
            instruction: request.clone(),
        });
        let start = Instant::now();
        asked(&f, "a", &request, SubmitHow::Queue).await;
        let queued = start.elapsed();
        let sent = send_next(&f, "a").await;
        let sending = start.elapsed();
        f.apply("a", vec![accepted]).await;
        let elapsed = start.elapsed();
        assert_eq!(sent, Some(request));
        let summary = f.svc.get("a").await.expect("task").chat.expect("summary");
        assert_eq!((summary.waiting, summary.unknown), (0, false));
        if index >= 3 {
            measurements.push([
                queued.as_nanos(),
                (sending - queued).as_nanos(),
                (elapsed - sending).as_nanos(),
            ]);
        }
        // Advance to the next idle turn outside the measurement.
        let turn = format!("turn-{index}");
        f.apply("a", vec![started(&turn), ended(&turn, TurnEnd::Completed)])
            .await;
    }
    println!("pending-submit-send-accept ns={measurements:?}");
}
