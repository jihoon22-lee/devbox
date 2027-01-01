use super::*;
use crate::chat::test_fixture::Fixture;
use crate::model::Attention;
use crate::state::AgentState;

async fn inbox(f: &Fixture) -> Vec<AttentionItem> {
    f.svc
        .attention(ListAgents::default())
        .await
        .expect("inbox")
        .items
}

async fn announce(f: &Fixture, id: &str, kind: &'static str, seq: u64) {
    f.write(id, move |tx, _, task| {
        task.state = match kind {
            "input" | "output" => AgentState::Waiting,
            "failed" => AgentState::Failed,
            _ => AgentState::Idle,
        };
        task.attention = Some(Attention {
            kind: kind.into(),
            message: "same".into(),
            at_ms: 100,
            seq: Some(seq),
            previous_idle: None,
            request: None,
        });
        if kind == "idle" {
            remember_result(tx, &task.id, &format!("turn:{seq}"), 100, "result")?;
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_question_survives_reopen_and_only_a_new_request_or_failure_breaks_snooze() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    assert!(inbox(&f).await.is_empty());
    announce(&f, "a", "input", 1).await;
    let first = inbox(&f).await.remove(0);
    let until = now_ms() + 60_000;
    f.svc
        .snooze(SnoozeTask {
            id: "a".into(),
            mark: first.mark.clone(),
            until_ms: Some(until),
        })
        .await
        .expect("snooze");
    announce(&f, "a", "input", 1).await;
    assert_eq!(
        f.again()
            .attention(ListAgents::default())
            .await
            .expect("reopen")
            .items[0]
            .until_ms,
        Some(until)
    );
    announce(&f, "a", "input", 2).await;
    let current = inbox(&f).await.remove(0);
    assert_eq!(current.until_ms, None);
    assert_ne!(current.mark, first.mark);
    assert!(
        f.svc
            .snooze(SnoozeTask {
                id: "a".into(),
                mark: first.mark,
                until_ms: Some(until)
            })
            .await
            .is_err()
    );
    f.svc
        .snooze(SnoozeTask {
            id: "a".into(),
            mark: current.mark,
            until_ms: Some(until),
        })
        .await
        .expect("snooze newer");
    announce(&f, "a", "failed", 3).await;
    let failure = inbox(&f).await.remove(0);
    assert_eq!(failure.kind, AttentionKind::Failed);
    assert_eq!(failure.until_ms, None);
}

#[tokio::test]
async fn reading_is_idempotent_and_does_not_consume_the_next_answer() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    announce(&f, "a", "idle", 1).await;
    let answer = inbox(&f).await.remove(0);
    assert!(answer.unread);
    let read = MarkRead {
        id: answer.id,
        mark: answer.mark,
    };
    f.svc.mark_read(read.clone()).await.expect("read");
    f.svc.mark_read(read.clone()).await.expect("other window");
    assert!(!inbox(&f).await.iter().any(|a| a.unread));
    announce(&f, "a", "idle", 2).await;
    assert!(f.svc.mark_read(read).await.is_err());
    assert!(inbox(&f).await[0].unread);
    announce(&f, "a", "output", 3).await;
    assert_eq!(inbox(&f).await[0].kind, AttentionKind::Estimated);
}

#[tokio::test]
async fn a_later_answer_observes_the_timer_but_a_failure_interrupts_it() {
    let f = Fixture::new();
    f.chat("child", AgentState::Idle).await;
    announce(&f, "child", "idle", 1).await;
    let mark = inbox(&f).await.remove(0).mark;
    let until = now_ms() + 60_000;
    f.svc
        .snooze(SnoozeTask {
            id: "child".into(),
            mark,
            until_ms: Some(until),
        })
        .await
        .expect("timer");
    announce(&f, "child", "idle", 2).await;
    let updated = inbox(&f).await.remove(0);
    assert_eq!(updated.until_ms, Some(until));
    f.svc
        .snooze(SnoozeTask {
            id: "child".into(),
            mark: updated.mark,
            until_ms: None,
        })
        .await
        .expect("clear");
    assert_eq!(inbox(&f).await[0].until_ms, None);
}

#[tokio::test]
async fn folder_confirmation_is_an_input_even_on_an_old_idle_record() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |_, chat, task| {
        crate::chat::trust::stop_for_trust(chat, task, 22);
        task.attention.as_mut().expect("trust").kind = "idle".into();
        Ok(())
    })
    .await;
    let entry = inbox(&f).await.remove(0);
    assert_eq!(entry.kind, AttentionKind::Request);
    let shared = f.svc.list(ListAgents::default()).await.expect("shared");
    assert!(shared.inbox.is_none());
    let shown = f
        .svc
        .list_with_inbox(ListAgents::default())
        .await
        .expect("list");
    assert_eq!(shown.inbox.expect("joined"), vec![entry]);
}

#[tokio::test]
async fn acknowledging_a_failure_cannot_unread_the_prior_answer() {
    let f = Fixture::new();
    f.chat("task", AgentState::Idle).await;
    for (kind, seq) in [("idle", 1), ("failed", 2)] {
        announce(&f, "task", kind, seq).await;
        let item = inbox(&f).await.remove(0);
        assert!(item.unread);
        f.svc
            .mark_read(MarkRead {
                id: item.id,
                mark: item.mark,
            })
            .await
            .expect("read");
    }
    f.write("task", |_, _, task| {
        task.state = AgentState::Running;
        task.attention = None;
        Ok(())
    })
    .await;
    assert!(!inbox(&f).await.iter().any(|notice| notice.unread));
}
