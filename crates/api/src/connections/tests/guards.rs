use super::*;
use std::sync::atomic::Ordering;

async fn question(f: &Setup) -> ExternalTask {
    f.s.fetch(ExternalFetch {
        id: f.c.id.clone(),
        version: f.c.version,
        remote_id: "q".into(),
        previous: None,
    })
    .await
    .expect("owned question")
}
async fn continuation(f: &Setup, key: &str, cancel: bool) -> ConnectionCommit {
    let mut intent = f.intent("answer");
    intent.previous = Some(key.into());
    intent.previous_update = Some(f.settled(key).await.header.update);
    if cancel {
        intent.input = None;
    }
    f.review(intent).await
}

#[tokio::test]
async fn a_different_question_in_the_same_context_invalidates_the_open_dialog() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let question = question(&f).await;
    for cancel in [false, true] {
        let action = continuation(&f, &question.header.id, cancel).await;
        f.server.scenario.store(1, Ordering::SeqCst);
        assert!(matches!(
            f.s.commit(action, cancel).await,
            Err(Fail::Domain(ConnectionError::Refused {
                reason: ExternalFault::Changed
            }))
        ));
    }
    f.server.scenario.store(2, Ordering::SeqCst);
    let updated =
        f.s.fetch(ExternalFetch {
            id: f.c.id.clone(),
            version: 1,
            remote_id: "q".into(),
            previous: Some(question.header.id.clone()),
        })
        .await;
    assert!(updated.is_err());
    assert_eq!(
        f.settled(&question.header.id)
            .await
            .snapshot
            .context_id
            .as_deref(),
        Some("thread")
    );
    assert!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .all(|v| v["method"] == "GetTask")
    );
}

#[tokio::test]
async fn multiple_windows_and_new_lookups_cannot_redeliver_an_uncertain_answer() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    f.server.scenario.store(3, Ordering::SeqCst);
    let one = question(&f).await;
    let two = question(&f).await;
    let (a, b) = (
        continuation(&f, &one.header.id, false).await,
        continuation(&f, &two.header.id, false).await,
    );
    let (left, right) = tokio::join!(f.s.commit(a, false), f.s.commit(b, false));
    assert_ne!(left.is_ok(), right.is_ok());
    let received = left.or(right).expect("one claim");
    assert_eq!(
        f.settled(&received.header.id).await.header.delivery,
        ExternalDelivery::Unconfirmed
    );
    let more = question(&f).await;
    let again = continuation(&f, &more.header.id, false).await;
    assert!(f.s.commit(again, false).await.is_err());
    assert_eq!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .filter(|v| v["method"] == "SendMessage")
            .count(),
        1
    );
    f.server.scenario.store(1, Ordering::SeqCst);
    let next = question(&f).await;
    let p = continuation(&f, &next.header.id, false).await;
    let reply = f.s.commit(p, false).await.expect("different question");
    assert_eq!(
        f.settled(&reply.header.id).await.header.delivery,
        ExternalDelivery::Unconfirmed
    );
    assert_eq!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .filter(|v| v["method"] == "SendMessage")
            .count(),
        2
    );
}

#[tokio::test]
async fn answering_without_a_status_message_does_not_consume_a_later_cancel() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    f.server.scenario.store(10, Ordering::SeqCst);
    let original = question(&f).await;
    assert!(original.snapshot.status_id.is_none());
    let intent = continuation(&f, &original.header.id, false).await;
    let received = f.s.commit(intent, false).await.expect("send");
    let running = f.settled(&received.header.id).await;
    assert_eq!(running.header.state, ExternalState::Working);
    assert_eq!(running.header.delivery, ExternalDelivery::Observed);
    let cancel = continuation(&f, &running.header.id, true).await;
    let stopped = f.s.commit(cancel, true).await.expect("cancel working task");
    assert_eq!(
        f.settled(&stopped.header.id).await.header.state,
        ExternalState::Canceled
    );
    let log = f.server.log.lock().expect("log");
    for method in ["SendMessage", "CancelTask"] {
        assert_eq!(log.iter().filter(|v| v["method"] == method).count(), 1);
    }
}

#[tokio::test]
async fn renaming_a_connection_does_not_release_an_unconfirmed_reply() {
    let mut f = Setup::new(ExternalProtocol::A2a, true).await;
    f.server.scenario.store(3, Ordering::SeqCst);
    let original = question(&f).await;
    let intent = continuation(&f, &original.header.id, false).await;
    let received = f.s.commit(intent, false).await.expect("initial delivery");
    assert_eq!(
        f.settled(&received.header.id).await.header.delivery,
        ExternalDelivery::Unconfirmed
    );
    let mut config = f.c.config.clone();
    config.name = "renamed".into();
    f.c =
        f.s.save(SaveConnection {
            id: f.c.id.clone(),
            expect: f.c.version,
            config,
        })
        .await
        .expect("rename");
    f.c = f.s.probe(f.key()).await.expect("verify same destination");
    let refreshed = question(&f).await;
    let retry = continuation(&f, &refreshed.header.id, false).await;
    assert!(matches!(
        f.s.commit(retry, false).await,
        Err(Fail::Domain(ConnectionError::Refused {
            reason: ExternalFault::Changed
        }))
    ));
    assert_eq!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .filter(|v| v["method"] == "SendMessage")
            .count(),
        1
    );
}

#[tokio::test]
async fn rotating_a_secret_at_the_same_name_or_adding_a_new_mask_invalidates_an_approval() {
    let f = Setup::new(ExternalProtocol::AgUi, true).await;
    for (name, value) in [
        ("FIXTURE_TOKEN", "different-account-55123"),
        ("SECOND", "the-original-text"),
    ] {
        let p = f.review(f.intent("the-original-text")).await;
        f.s.secrets
            .set(SetSecret {
                name: name.into(),
                value: value.into(),
            })
            .await
            .expect("update value");
        assert!(f.s.commit(p, false).await.is_err());
    }
    assert!(f.server.log.lock().expect("log").is_empty());
}

#[tokio::test]
async fn newly_sensitive_fields_are_not_revealed_from_saved_summaries() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let prior = question(&f).await;
    for (name, value) in [("DESCRIPTION", "Owned"), ("REMOTE", "q")] {
        f.s.secrets
            .set(SetSecret {
                name: name.into(),
                value: value.into(),
            })
            .await
            .expect("register value");
    }
    let observed =
        f.s.list(ListConnections { after: None })
            .await
            .expect("masked list");
    assert!(
        !serde_json::to_string(&observed)
            .expect("list")
            .contains("Owned")
    );
    let page =
        f.s.history(ConnectionHistory {
            id: f.c.id.clone(),
            origin: None,
            before: None,
        })
        .await
        .expect("summary");
    assert!(page.items[0].remote_id.is_none());
    assert!(
        f.s.task(ExternalKey {
            connection: f.c.id.clone(),
            task: prior.header.id
        })
        .await
        .is_err()
    );
}

#[tokio::test]
async fn lost_dispatch_is_persistently_reconciled_before_history_and_manual_fetch() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let mut task = question(&f).await;
    let key = task.header.id.clone();
    task.header.delivery = ExternalDelivery::Pending;
    task.header.operation = ExternalOperation::Resume;
    f.s.db
        .write(move |tx| store::update(tx, &task))
        .await
        .expect("lost caller after commit");
    let page =
        f.s.history(ConnectionHistory {
            id: f.c.id.clone(),
            origin: None,
            before: None,
        })
        .await
        .expect("history");
    assert_eq!(page.items[0].delivery, ExternalDelivery::Unconfirmed);
    assert!(
        f.s.db
            .read(store::interrupted)
            .await
            .expect("reconcile")
            .is_empty()
    );
    let updated =
        f.s.fetch(ExternalFetch {
            id: f.c.id.clone(),
            version: 1,
            remote_id: "q".into(),
            previous: Some(key),
        })
        .await
        .expect("refresh");
    assert_eq!(updated.header.delivery, ExternalDelivery::Unconfirmed);
    assert_eq!(updated.header.state, ExternalState::InputRequired);
    assert!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .all(|v| v["method"] == "GetTask")
    );
}

#[tokio::test]
async fn archived_connections_remain_pageable_without_occupying_active_slots() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let mut c = f.c.clone();
    c.archived = true;
    c.info = None;
    c.config.secret_ref = None;
    c.config.write = false;
    c.config.endpoint.clear();
    f.s.db
        .write(move |tx| {
            for _ in 0..66 {
                c.id = uuid();
                store::put_connection(tx, &c)?;
            }
            assert_eq!(store::connection_count(tx)?, 1);
            Ok(())
        })
        .await
        .expect("archive");
    let first =
        f.s.list(ListConnections { after: None })
            .await
            .expect("first");
    assert_eq!(first.items.len(), 51);
    assert_eq!(first.items.first(), Some(&f.c));
    assert!(first.next.is_some());
    let second =
        f.s.list(ListConnections { after: first.next })
            .await
            .expect("later");
    assert_eq!(second.items.len(), 16);
    assert!(second.next.is_none());
    assert!(
        second
            .items
            .iter()
            .all(|b| b.archived && !first.items.iter().any(|a| a.id == b.id))
    );
}

#[tokio::test]
async fn data_only_followups_use_the_current_status_message_even_as_history_changes() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    for scenario in [4, 5, 6] {
        f.server.scenario.store(scenario, Ordering::SeqCst);
        let task = question(&f).await;

        assert_eq!(
            task.snapshot.status_id.as_deref(),
            Some(if scenario == 6 {
                "request-two"
            } else {
                "request-one"
            })
        );
        let request = continuation(&f, &task.header.id, false).await;
        let result = f.s.commit(request, false).await;
        if scenario == 5 {
            assert!(result.is_err(), "same request with abbreviated history");
        } else {
            let accepted = result.expect("distinct input request");
            let reply = f.settled(&accepted.header.id).await;
            assert_eq!(reply.header.delivery, ExternalDelivery::Unconfirmed);
        }
    }
    assert_eq!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .filter(|v| v["method"] == "SendMessage")
            .count(),
        2
    );
}

#[tokio::test]
async fn credentials_changed_during_a_read_prevent_recording_an_unmasked_response() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    for step in 0..3 {
        f.server.scenario.store(7, Ordering::SeqCst);
        let s = f.s.clone();
        let id = f.c.id.clone();
        let read = tokio::spawn(async move {
            match step {
                0 => s.probe(ConnectionKey { id, version: 1 }).await.is_err(),
                1 => s
                    .fetch(ExternalFetch {
                        id,
                        version: 1,
                        remote_id: "q".into(),
                        previous: None,
                    })
                    .await
                    .is_err(),
                _ => s
                    .remote(ConnectionRead {
                        id,
                        version: 1,
                        page: None,
                    })
                    .await
                    .is_err(),
            }
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while f.server.scenario.load(Ordering::SeqCst) != 8 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("peer waiting to return");
        f.s.secrets
            .set(SetSecret {
                name: format!("CHANGED_{step}"),
                value: format!("new-sensitive-value-{step}"),
            })
            .await
            .expect("updated filter");
        f.server.scenario.store(9, Ordering::SeqCst);
        assert!(
            read.await.expect("reader"),
            "must not return data from this read"
        );
    }
    let page =
        f.s.history(ConnectionHistory {
            id: f.c.id.clone(),
            origin: None,
            before: None,
        })
        .await
        .expect("history");
    assert!(page.items.is_empty());
}

#[tokio::test]
async fn selection_before_a_local_refresh_cannot_authorize_the_next_question() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let first = question(&f).await;
    let mut intent = f.intent("answer");
    intent.previous = Some(first.header.id.clone());
    intent.previous_update = Some(first.header.update);
    f.server.scenario.store(1, Ordering::SeqCst);
    let _second =
        f.s.fetch(ExternalFetch {
            id: f.c.id.clone(),
            version: 1,
            remote_id: "q".into(),
            previous: Some(first.header.id),
        })
        .await
        .expect("new request");
    assert!(matches!(
        f.s.preview(intent).await,
        Err(Fail::Domain(ConnectionError::Refused {
            reason: ExternalFault::Changed
        }))
    ));
    assert!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .all(|v| v["method"] == "GetTask")
    );
}

#[tokio::test]
async fn interrupted_streams_reserve_room_for_the_longer_terminal_state() {
    let f = Setup::new(ExternalProtocol::AgUi, true).await;
    let filter = f.s.filter().await.expect("filter");
    let mut progress = ExternalSnapshot {
        state: ExternalState::Working,
        events: vec![ExternalEvent {
            id: None,
            name: None,
            text: String::new(),
            kind: ExternalEventKind::Answer,
        }],
        ..Default::default()
    };
    let base = serde_json::to_vec(&progress).expect("base").len();
    progress.events[0].text = "x".repeat(MAX_SNAPSHOT - base);
    assert_eq!(
        filter.snapshot(progress.clone()),
        Err(ExternalFault::TooLarge)
    );
    progress.events[0].text.truncate(MAX_SNAPSHOT - base - 64);
    let mut recovered = filter.snapshot(progress).expect("space");
    recovered.state = ExternalState::Disconnected;
    assert!(filter.snapshot(recovered).is_ok());
}
