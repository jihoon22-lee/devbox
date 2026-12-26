use super::*;

#[tokio::test]
async fn a_parent_needs_the_confirmed_model_and_effort() {
    for (model, effort) in [(Some("other"), None), (None, Some("high")), (None, None)] {
        let f = child("default").await;
        f.write("a", move |tx, chat, _| {
            if model.is_none() && effort.is_none() {
                tx.execute_batch(
                    "UPDATE agents_children SET body=json_set(body,'$.confirmed.pair.settings.model','explicit');
                     UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].pair.settings.model','explicit')",
                )?;
            }
            chat.record.chosen.model = model.map(str::to_owned);
            chat.record.chosen.effort = effort.map(str::to_owned);
            Ok(())
        }).await;
        let reply = send(&f, "changed").await;
        assert!(
            reply.contains("model or effort") && reply.contains("restore"),
            "{reply}"
        );
        assert_eq!(instructions(&f).await, 0);
        again_tests::submit(&f, "a")
            .await
            .expect("the user's own instruction");
    }
}

#[tokio::test]
async fn confirming_only_a_new_model_lets_the_parent_use_that_choice() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.chosen.model = Some("other".into());
        Ok(())
    })
    .await;
    f.write("p", |_, chat, task| {
        task.profile = "codex".into();
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let mut pair = f
        .svc
        .delegation(crate::GetAgent { id: "p".into() })
        .await
        .expect("target")
        .pairs
        .remove(0)
        .pair;
    pair.settings.model = Some("other".into());
    let choice = crate::delegation::PairChoice {
        id: Some(pair.id),
        name: pair.name,
        profile: pair.profile,
        settings: pair.settings,
        place: pair.place,
        shared: pair.shared,
        confirm: true,
        step: Some(pair.step),
    };
    f.svc
        .set_delegation(crate::SetDelegation {
            id: "p".into(),
            generation: 1,
            version: 1,
            enabled: true,
            pairs: vec![choice],
            stop_running: false,
            confirmed: None,
            trust: None,
        })
        .await
        .expect("confirmed again");
    assert_eq!(send(&f, "confirmed").await, "Sent.");
}
