use super::*;
use devbox_protocol::Topic;

const RULED: &str = "────────────\n›\n────────────\n  fixture · /owned";

async fn running(ended: bool) -> fixture::Watched {
    let watched = fixture::Watched::new(false, None).await;
    let mut task = watched.task().await;
    task.follow_ups.push(crate::model::FollowUp {
        text: "owned instruction\ncontinue".into(),
        at_ms: 42,
        instruction_id: Some("sent".into()),
        delivery: Some(InstructionDelivery::Delivered),
    });
    let mut binding = watched.binding().await;
    binding.codex_ready = Some(
        serde_json::from_value(serde_json::json!({
            "checked_ms":42, "file":null, "instruction":"sent",
            "ended":ended.then(||serde_json::json!({
                "thread":"new","turn":"done","started_ms":999,"offset":5,
                "rollout":"owned","from_launch":true,"message":null
            }))
        }))
        .expect("saved boundary"),
    );
    watched
        .svc
        .db
        .write(move |tx| {
            store::put(tx, &task)?;
            store::put_binding(tx, "a", &binding)
        })
        .await
        .expect("sent");
    watched
}

#[tokio::test]
async fn a_quiet_prompt_ends_a_turn_whose_report_proved_nothing() {
    let start = Instant::now();
    let mut watched = running(true).await;
    let mut rx = watched.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    for sec in [0, 2, 9] {
        watched.read(RULED, start + Duration::from_secs(sec)).await;
        assert_eq!(watched.task().await.state, AgentState::Running);
    }
    for sec in [10, 20] {
        watched.read(RULED, start + Duration::from_secs(sec)).await;
        let task = watched.task().await;
        assert_eq!(task.state, AgentState::Idle);
        assert_eq!(
            task.attention.as_ref().expect("screen").kind,
            "estimatedIdle"
        );
        assert!(
            watched
                .svc
                .attention(crate::ListAgents::default())
                .await
                .expect("inbox")
                .items
                .is_empty()
        );
        assert_eq!(
            task.attention.expect("notice").message,
            "다음 지시를 기다립니다"
        );
    }
    assert_eq!(fixture::notices(&mut rx).len(), 1);
    let binding = watched.binding().await;
    assert!(binding.codex_ready.is_none());
    assert!(binding.matches("new", "done"));
    assert_eq!(binding.turn_started_ms, Some(42));

    let mut other = running(false).await;
    other.read(RULED, start).await;
    other.read(RULED, start + Duration::from_secs(30)).await;
    assert_eq!(other.task().await.state, AgentState::Running);
}

#[tokio::test]
async fn a_working_screen_a_question_or_the_sent_text_in_the_box_ends_nothing() {
    for (capture, state) in [
        (
            screen(include_str!("../tests/fixtures/codex-0.164.0/working.txt")).to_owned(),
            AgentState::Running,
        ),
        (
            screen(include_str!("../tests/fixtures/codex-0.164.0/trust.txt")).to_owned(),
            AgentState::Waiting,
        ),
        (
            RULED.replace('›', "› owned   instruction"),
            AgentState::Running,
        ),
        (
            RULED.replace('›', "› [Pasted Content 1200 chars]"),
            AgentState::Running,
        ),
    ] {
        let mut watched = running(true).await;
        let start = Instant::now();
        for sec in [0, 2, 10, 20] {
            watched
                .read(&capture, start + Duration::from_secs(sec))
                .await;
        }
        assert_eq!(watched.task().await.state, state);
        assert!(watched.binding().await.codex_ready.is_some());
    }
    let mut watched = running(true).await;
    let start = Instant::now();
    for sec in (0..32).step_by(2) {
        watched
            .read(
                &format!("{}\n{RULED}", sec / 8),
                start + Duration::from_secs(sec),
            )
            .await;
        assert_eq!(watched.task().await.state, AgentState::Running);
    }
}

#[tokio::test]
async fn a_resumed_codex_without_the_shortcuts_hint_becomes_idle() {
    let mut watched = fixture::Watched::new(true, None).await;
    let start = Instant::now();
    watched.read(RULED, start).await;
    watched.read(RULED, start + QUIET).await;
    assert_eq!(watched.task().await.state, AgentState::Idle);
    assert!(!watched.binding().await.resumed_session);
}

#[tokio::test]
async fn a_divider_above_the_plain_prompt_allows_resume_and_quiet_completion() {
    let ready = screen(include_str!(
        "../tests/fixtures/codex-0.167.0/resume-ready.txt"
    ))
    .replace("› Ask", "────────────\n• Answer\n› Ask");
    let start = Instant::now();
    let mut resumed = fixture::Watched::new(true, None).await;
    resumed.read(&ready, start).await;
    resumed.read(&ready, start + QUIET).await;
    assert_eq!(resumed.task().await.state, AgentState::Idle);
    assert!(!resumed.binding().await.resumed_session);
    let mut watched = running(true).await;
    for sec in [0, 2, 9, 10] {
        watched.read(&ready, start + Duration::from_secs(sec)).await;
        assert_eq!(
            watched.task().await.state,
            if sec < 10 {
                AgentState::Running
            } else {
                AgentState::Idle
            }
        );
    }
}

#[tokio::test]
async fn ordinary_drafts_allow_quiet_completion_but_an_approval_still_waits() {
    let approval = screen(include_str!(
        "../tests/fixtures/codex-0.166.0/approval-exec.txt"
    ));
    let start = Instant::now();
    for text in [
        "Yes, proceed with the tests",
        "1. Yes, proceed (y)",
        "explain how to submit",
    ] {
        let dialog = approval.replace("1. Yes, proceed (y)", text);
        for capture in [
            RULED.replace('›', &format!("› {text}")),
            format!("› {text}\n  ? for shortcuts"),
        ] {
            let mut watched = running(true).await;
            watched.read(&capture, start).await;
            watched.read(&capture, start + QUIET).await;
            assert_eq!(watched.task().await.state, AgentState::Running);
            watched
                .read(&capture, start + Duration::from_secs(10))
                .await;
            assert_eq!(watched.task().await.state, AgentState::Idle);
        }
        let mut watched = running(true).await;
        for sec in [0, 2, 10] {
            watched
                .read(&dialog, start + Duration::from_secs(sec))
                .await;
        }
        assert_eq!(watched.task().await.state, AgentState::Waiting);
        assert!(watched.binding().await.codex_ready.is_some());
    }
}

#[tokio::test]
async fn bare_plain_prompt_after_resume_still_requires_shortcuts() {
    let mut watched = fixture::Watched::new(true, None).await;
    let start = Instant::now();
    for (capture, state) in [
        ("›", AgentState::Running),
        ("›\n  ? for shortcuts", AgentState::Idle),
    ] {
        watched.read(capture, start).await;
        watched.read(capture, start + QUIET).await;
        assert_eq!(watched.task().await.state, state);
    }
}
