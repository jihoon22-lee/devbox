//! Refusals at the last consent check must never signal the host or its work.
use super::*;
use tokio::time::{Duration, timeout};

async fn stop_with_output(stall: bool) {
    let f = family().await;
    let _ = child(&f, ChatProcess::On).await;
    let mut host = crate::chat::actor::idle_tests::scripted(&f, "a", true, true).await;
    let _held = f
        .svc
        .hold_chat(&f.task("a").await, false, None)
        .await
        .expect("hold");
    let scanned = f.svc.gate.stop(Fault::WorkScanned);
    let (notify, scan) = oneshot::channel();
    *f.svc.gate.before_scan_barrier.lock().expect("owned gate") = Some((2, notify));
    let svc = f.svc.clone();
    let stopping = tokio::spawn(async move { svc.chats.stop("a").await });
    timeout(Duration::from_secs(5), scan)
        .await
        .expect("process scan")
        .expect("connected");
    // Fill one byte-limited batch without changing the work facts.
    host.say(1, "reported", &format!("{}{{}}", " ".repeat(1024 * 1024)));
    host.say(
        2,
        "turnStarted",
        r#"{"turn":"new","by":"tool","quiet":false}"#,
    );
    scanned.reached().await;
    if stall {
        let (inside, entered) = oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        let db = f.svc.db.clone();
        let writer = tokio::spawn(async move {
            db.write(move |_| {
                inside.send(()).expect("waiting");
                released
                    .recv_timeout(Duration::from_secs(20))
                    .expect("release");
                Ok(())
            })
            .await
            .expect("writer");
        });
        entered.await.expect("stalled writer");
        scanned.release();
        tokio::task::yield_now().await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(11)).await;
        tokio::task::yield_now().await;
        tokio::time::resume();
        release.send(()).expect("unblock writer");
        writer.await.expect("joined");
    } else {
        scanned.release();
    }
    let refused = stopping.await.expect("stop");
    if stall {
        assert!(matches!(refused, Err(Fail::Internal(_))), "{refused:?}");
        host.say(3, "reported", "{}");
        timeout(Duration::from_secs(5), async {
            while f.row("a").await.applied_seq < 3 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("later output applied without an app request");
    } else {
        assert!(
            matches!(
                refused,
                Err(Fail::Domain(AgentsError::WorkRunning { turn: true, .. }))
            ),
            "{refused:?}"
        );
    }
    let row = f.row("a").await;
    assert_eq!(row.record.turn.expect("queued turn").id, "new");
    assert_eq!(row.record.process, ChatProcess::On);
    assert!(host.lines.try_recv().is_err(), "no close command");
}

#[tokio::test]
async fn round_three_a_full_batch_cannot_hide_a_queued_turn() {
    stop_with_output(false).await;
}

#[tokio::test]
async fn round_three_a_deadline_during_the_flush_keeps_the_host_connected() {
    stop_with_output(true).await;
}

#[tokio::test]
async fn round_two_progress_does_not_restart_the_process_scan() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let host = hosted(&f, &mut actor, true, true).await;
    let scanned = f.svc.gate.stop(Fault::WorkScanned);
    let checking = tokio::spawn(async move { actor.check_ending(None).await });
    scanned.reached().await;
    let second = f.svc.gate.stop(Fault::WorkScanned);
    host.say(10, "reported", "{}");
    let stream = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(2));
        for seq in 11..5000 {
            tick.tick().await;
            host.say(seq, "reported", "{}");
        }
    });
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    scanned.release();
    tokio::select! {
        result = checking => result.expect("check").expect("stable work"),
        () = second.reached() => panic!("progress restarted the whole scan"),
    }
    stream.abort();
}

#[derive(Clone, Copy)]
enum Interruption {
    Shutdown,
    Deadline,
    Flush,
}

async fn interrupted(why: Interruption) {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    rest(&f, "c").await;
    let mut process = tokio::process::Command::new("sleep")
        .arg("180")
        .env("DEVBOX_AGENT_ID", "a")
        .env("DEVBOX_INSTANCE", f.svc.paths.instance.as_str())
        .kill_on_drop(true)
        .spawn()
        .expect("owned process");
    let current = f.svc.still_running(&f.task("a").await).await;
    assert!(current.total > 0);
    let mut request = resume();
    request.stop_running = true;
    request.confirmed = Some(current.state);
    let gate = f.svc.gate.stop(if matches!(why, Interruption::Deadline) {
        Fault::WorkScanned
    } else {
        Fault::EndCheck
    });
    let (reply, answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor.handle(ActorMessage::Queue { request, reply }).await;
        actor
    });
    gate.reached().await;
    assert_eq!(counts(&f).await, (3, 2));
    if matches!(why, Interruption::Shutdown) {
        f.svc.stop.cancel();
    } else if matches!(why, Interruption::Flush) {
        f.svc
            .db
            .write(|tx| {
                tx.execute_batch(
                    "CREATE TEMP TABLE attempts(first INTEGER);
             INSERT INTO attempts VALUES(total_changes()+2);
             CREATE TEMP TRIGGER fail_flush BEFORE UPDATE ON core_meta
             WHEN total_changes()=(SELECT first FROM attempts)
             BEGIN INSERT INTO attempts VALUES(0); SELECT RAISE(FAIL,'flush'); END;",
                )
            })
            .await
            .expect("interrupt one flush");
    }
    if !matches!(why, Interruption::Deadline) {
        gate.release();
    }
    let reply = timeout(Duration::from_secs(25), answer)
        .await
        .expect("bounded")
        .expect("reply");
    let alive = process.try_wait().expect("status").is_none();
    if alive {
        process.kill().await.expect("owned process");
    }
    assert!(alive, "the confirmed process survived a failed check");
    assert!(reply.is_err(), "no reopening");
    let _actor = job.await.expect("actor");
    assert!(host.lines.try_recv().is_err(), "no close command");
    assert_eq!(counts(&f).await, (3, 1));
    let row = f.row("a").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.process, ChatProcess::On);
    assert_eq!(row.record.blocked_reopen, Some(PauseReason::Seats));
}

#[tokio::test]
async fn round_two_shutdown_refuses_the_retry_and_releases_capacity() {
    interrupted(Interruption::Shutdown).await;
}

#[tokio::test]
async fn round_two_a_failed_final_flush_is_not_a_resisting_host() {
    interrupted(Interruption::Flush).await;
}

#[tokio::test]
async fn round_two_a_hung_scan_gives_the_seat_back() {
    interrupted(Interruption::Deadline).await;
}
