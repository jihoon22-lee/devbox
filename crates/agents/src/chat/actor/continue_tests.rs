use super::*;
use crate::{TrustAnswer, TrustChoice, chat::queue_tests::send_next};
use devbox_harness::adapter::ChatWork;

#[tokio::test]
async fn trust_cannot_swallow_the_stop_of_the_reservation() {
    reserved(true, true).await;
}

#[tokio::test]
async fn setting_the_old_value_back_ends_only_the_reopening() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, false).await;
    asked(&f, "a", "reserved", SubmitHow::Queue).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    rest(&f, "c").await;
    let version = f.row("a").await.record.settings_version;
    let change = settings_tests::set(SettingKey::Permission, "narrow");
    actor
        .configure(settings_tests::request("a", version, change), false)
        .await
        .expect("restore");
    let q = queue(&f, "a").await;
    assert!(!q.reopening);
    assert_eq!(q.paused, Some(PauseReason::Seats));
    submit(&f, "a").await.expect("direct");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("send-a"));
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: "send-a".into(),
            }),
            started("one"),
            completed("one"),
        ],
    )
    .await;
    assert_eq!(send_next(&f, "a").await, None);
    crate::chat::queue_tests::changed(&f, "a", QueueChange::Resume)
        .await
        .expect("continue");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("reserved"));
}

async fn ask(actor: &mut Actor, request: ChangeQueue) -> crate::service::Result<ChatQueue> {
    let (reply, answer) = oneshot::channel();
    actor.handle(ActorMessage::Queue { request, reply }).await;
    answer.await.expect("answer")
}

async fn retry(folder: bool) {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    rest(&f, "c").await;
    let before = queue(&f, "a").await;
    let mut request = resume();
    if folder {
        let dir = f.svc.paths.home.join("a/.synthetic");
        std::fs::create_dir_all(&dir).expect("settings");
        std::fs::write(dir.join("config.json"), "{}").expect("file");
        let Err(Fail::Domain(AgentsError::FolderTrust { digest, .. })) =
            ask(&mut actor, request.clone()).await
        else {
            panic!("folder")
        };
        request.trust = Some(TrustAnswer {
            digest: "stale".into(),
            answer: TrustChoice::Without,
        });
        assert!(matches!(
            ask(&mut actor, request.clone()).await,
            Err(Fail::Domain(AgentsError::FolderTrust { .. }))
        ));
        request.trust.as_mut().expect("folder answer").digest = digest;
    } else {
        f.write("a", |_, chat, _| {
            chat.record.work = Some(vec![ChatWork {
                id: "a".into(),
                command: "test".into(),
                turn: None,
                process: false,
                can_cancel: None,
                subagent: false,
            }]);
            Ok(())
        })
        .await;
        let Err(Fail::Domain(AgentsError::WorkRunning { state, .. })) =
            ask(&mut actor, request.clone()).await
        else {
            panic!("work")
        };
        request.stop_running = true;
        request.confirmed = Some(state);
        f.write("a", |_, chat, _| {
            chat.record.work.as_mut().expect("work")[0].id = "b".into();
            Ok(())
        })
        .await;
        let Err(Fail::Domain(AgentsError::WorkRunning { state, .. })) =
            ask(&mut actor, request.clone()).await
        else {
            panic!("changed work")
        };
        request.confirmed = Some(state);
    }
    assert!(actor.link.is_some());
    assert_eq!(queue(&f, "a").await, before);
    assert_eq!(f.row("a").await.record.process, ChatProcess::On);
    let stored = f.svc.gate.stop(Fault::ReopenStored);
    let (reply, answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor.handle(ActorMessage::Queue { request, reply }).await;
    });
    answer.await.expect("reply").expect("answer advances once");
    stored.reached().await;
    let row = f.row("a").await;
    assert_eq!(row.generation, 2);
    assert!(row.record.blocked_reopen.is_none());
    job.abort();
}

#[tokio::test]
async fn live_continue_uses_the_work_answer() {
    retry(false).await;
}

#[tokio::test]
async fn live_continue_uses_the_folder_answer() {
    retry(true).await;
}
