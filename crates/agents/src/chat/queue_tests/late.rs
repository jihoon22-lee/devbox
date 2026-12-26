use super::*;

#[tokio::test]
async fn an_end_after_an_earlier_stop_tells_of_the_unsent_instruction() {
    let f = Fixture::new();
    answering(&f, "a", true).await;
    f.apply("a", vec![ended("t1", TurnEnd::Interrupted)]).await;
    asked(&f, "a", "late", SubmitHow::Send).await;
    f.apply("a", vec![over(false)]).await;
    let note = f.task("a").await.attention.expect("note");
    assert_eq!(note.message, "도구가 종료되어 지시를 보내지 못했습니다");
}

#[tokio::test]
async fn a_late_steer_finished_between_turns_releases_the_reservation() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    asked(&f, "a", "second", SubmitHow::Steer { turn: "t1".into() }).await;
    asked(&f, "a", "third", SubmitHow::Queue).await;
    f.apply("a", vec![ended("t1", TurnEnd::Quiet)]).await;
    assert_eq!(
        f.instruction("second").await.state,
        InstructionState::Unknown
    );
    let accepted = Event::Accepted {
        instruction: "second".into(),
    };
    let finished = Event::Finished {
        instruction: "second".into(),
    };
    f.apply("a", vec![event(accepted), event(finished)]).await;
    assert!(f.row("a").await.record.awaiting_turn.is_none());
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("third"));
}
