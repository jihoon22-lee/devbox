use super::*;
use devbox_harness::adapter::TurnBy;

/// What `submit` answers, with the write it was asked in.
async fn answered(
    f: &Fixture,
    id: &str,
    request: &str,
    text: &str,
    how: SubmitHow,
) -> (String, i32) {
    let p = SubmitInstruction {
        id: id.into(),
        request_id: request.into(),
        generation: 1,
        content: said_text(text),
        how,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(id, move |tx, chat, task| {
        // Checking capacity and choosing the next place must share the same
        // queue snapshot, even when there is a full MiB of pending bodies.
        let reads = || {
            Ok::<_, rusqlite::Error>(
                tx.prepare_cached(chats::UNFINISHED)?
                    .reset_status(rusqlite::StatementStatus::Run),
            )
        };
        reads()?;
        let result = match submit(tx, chat, task, &p, FEATURES, &paths, true) {
            Ok(_) => "stored".to_owned(),
            Err(Refusal::Domain(error)) => format!("{error:?}"),
            Err(Refusal::Sql(error)) => return Err(error),
        };
        Ok((result, reads()?))
    })
    .await
}

#[tokio::test]
async fn a_quiet_turn_cannot_be_steered() {
    let f = Fixture::new();
    f.running("a").await;
    let quiet = event(Event::TurnStarted {
        turn: "t1".into(),
        by: TurnBy::User,
        quiet: true,
    });
    f.apply("a", vec![quiet]).await;
    let steer = SubmitHow::Steer { turn: "t1".into() };
    let (answer, _) = answered(&f, "a", "s", "go", steer).await;
    assert!(answer.starts_with("SteerUnavailable"), "{answer}");
    assert!(queue(&f, "a").await.items.is_empty());
}

#[tokio::test]
async fn the_reservations_hold_one_mebibyte_together() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    let most = "x".repeat(64 * 1024);
    for number in 0..16 {
        let request = format!("r{number}");
        let (answer, reads) = answered(&f, "a", &request, &most, SubmitHow::Queue).await;
        assert_eq!(answer, "stored", "{number}");
        assert_eq!(reads, 1);
    }
    let (answer, reads) = answered(&f, "a", "r0", &most, SubmitHow::Queue).await;
    assert_eq!(answer, "stored");
    assert_eq!(reads, 0, "an existing request needs no size check");
    let (answer, reads) = answered(&f, "a", "over", "x", SubmitHow::Queue).await;
    assert!(answer.starts_with("InputTooLarge"), "{answer}");
    assert_eq!(reads, 1, "one read of a full queue");
    assert_eq!(queue(&f, "a").await.items.len(), 16);
}

#[tokio::test]
async fn a_row_that_cannot_be_read_holds_nothing_up() {
    let f = Fixture::new();
    f.starting("a").await;
    asked(&f, "a", "broken", SubmitHow::Send).await;
    asked(&f, "a", "behind", SubmitHow::Queue).await;
    f.write("a", |tx, chat, _| {
        tx.execute(
            "UPDATE agents_instructions SET body='{' WHERE id='broken'",
            [],
        )?;
        chat.record.process = ChatProcess::On;
        Ok(())
    })
    .await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("behind"));
    f.write("a", |tx, _, _| {
        tx.execute(
            "UPDATE agents_instructions SET state='accepted' WHERE id='behind'",
            [],
        )?;
        Ok(())
    })
    .await;
    let (answer, _) = answered(&f, "a", "typed", "go", SubmitHow::Send).await;
    assert_eq!(answer, "stored");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("typed"));
    let shown = queue(&f, "a").await;
    assert!(shown.items.iter().any(|row| row.id == "broken"));
}
