use super::*;

async fn switched_parent(f: &Fixture) {
    // The chat originally talked to "first". Its terminal moved to "talk-parent"
    // before the continuation that got its first grant.
    let mut earlier = crate::past_tests::moved("old", Some(1), "talk-parent");
    earlier.profile = "synth".into();
    earlier.location = TaskLocation::Directory;
    earlier.workdir = folder(f).display().to_string();
    earlier.project_id = None;
    earlier.worktree_path = None;
    earlier.branch = None;
    earlier.base_branch = None;
    put(f, earlier, had("synthetic", "first")).await;
    f.write("parent", |_, _, task| {
        task.continues = Some("old".into());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn deleting_a_switched_continuation_keeps_the_spent_line_without_permission() {
    let f = family(&["a", "b", "c"], 3).await;
    switched_parent(&f).await;
    for id in ["a", "b", "c", "parent"] {
        close(&f, id, CloseHow::Ended).await;
    }
    f.svc
        .delete_one("parent", false)
        .await
        .expect("delete")
        .expect("closed");
    assert_eq!(
        count(&f, "SELECT count(*) FROM agents_lines WHERE used=3").await,
        1
    );
    let next = continued(&f, request("old")).await;
    let saved = f
        .svc
        .delegation(GetAgent {
            id: next.id.clone(),
        })
        .await
        .expect("line");
    assert_eq!(
        (saved.used, saved.enabled, saved.pairs.len()),
        (3, false, 0)
    );
    still_spent(&f, &next.id, true).await;
}

#[tokio::test]
async fn a_switched_line_cannot_spend_the_two_live_seats_twice() {
    let f = family(&["a", "b"], 2).await;
    switched_parent(&f).await;
    f.write("a", |_, _, task| {
        task.state = AgentState::Running;
        Ok(())
    })
    .await;
    close(&f, "parent", CloseHow::Ended).await;
    let next = continued(&f, request("old")).await;
    let saved = f
        .svc
        .delegation(GetAgent {
            id: next.id.clone(),
        })
        .await
        .expect("line");
    assert_eq!(
        (saved.used, saved.enabled, saved.pairs.len()),
        (2, false, 0)
    );
    assert_eq!(running(&f).await, 2);
    repairs::refuses_start(&f, &next.id, true, 2, No::Busy).await;
    assert_eq!(used(&f).await, 2);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
}

#[tokio::test]
async fn deleting_the_granted_continuation_before_its_successor_preserves_the_older_session() {
    let f = family(&[], 3).await;
    switched_parent(&f).await;
    close(&f, "parent", CloseHow::Ended).await;
    let second = continued(&f, request("parent")).await;
    close(&f, &second.id, CloseHow::Ended).await;
    for id in ["parent", &second.id] {
        f.svc
            .delete_one(id, false)
            .await
            .expect("delete")
            .expect("closed");
    }
    assert_eq!(used(&f).await, 3);
    let next = continued(&f, request("old")).await;
    still_spent(&f, &next.id, true).await;
}

#[tokio::test]
async fn a_changed_terminal_session_cannot_resume_using_only_the_stale_chat_id() {
    let f = Fixture::new();
    let earlier = crate::past_tests::moved("old", Some(1), "new-session");
    let mut next = talk("next", None);
    next.continues = Some(earlier.id.clone());
    put(&f, earlier, had("synthetic", "first")).await;
    put(&f, next.clone(), had("synthetic", "first")).await;
    f.svc
        .db
        .write(move |tx| {
            assert!(matches!(
                crate::delegation::ends::start(tx, &mut next, None)?,
                Err(AgentsError::PastUnavailable { .. })
            ));
            assert!(delegation(tx, &next.id)?.is_none());
            Ok(())
        })
        .await
        .expect("reject stale identity");
}

#[tokio::test]
async fn a_terminal_id_alone_cannot_join_different_pi_history_files() {
    use crate::delegation::ends;
    use devbox_harness::adapter::rpc::Record;
    let f = Fixture::new();
    let record = |file: &str| {
        serde_json::to_string(&Record {
            id: "s".into(),
            file: folder(&f).join(file),
            folder: folder(&f),
        })
        .expect("record")
    };
    let prior = crate::past_tests::moved("prior", Some(1), "s");
    let other = crate::past_tests::moved("other", Some(2), "s");
    let mut next = talk("next", None);
    put(&f, prior, had("pi", &record("prior.jsonl"))).await;
    put(&f, other, had("pi", &record("other.jsonl"))).await;
    put(&f, next.clone(), had("pi", &record("other.jsonl"))).await;
    f.svc.db.write(move |tx| {
        tx.execute_batch(r#"INSERT INTO agents_lines VALUES ('spent',3);
            INSERT INTO agents_delegation VALUES ('prior','spent',1,0,'{"next":1,"pairs":[],"refused":null}');"#)?;
        next.continues = Some("prior".into());
        assert!(matches!(
            ends::start(tx, &mut next, None)?,
            Err(AgentsError::PastUnavailable { .. })
        ));
        next.continues = Some("other".into());
        ends::start(tx, &mut next, None)?.expect("other record");
        let link = delegation(tx, "next")?.expect("new counter");
        assert_ne!(link.line, "spent");
        assert_eq!(link.version, 0);
        Ok(())
    }).await.expect("separate records");
}

#[tokio::test]
async fn a_middle_entry_can_disappear_before_the_first_grant() {
    use crate::delegation::ends;
    let f = Fixture::new();
    let first = crate::past_tests::moved("first", Some(1), "b");
    let mut middle = crate::past_tests::moved("middle", Some(2), "c");
    middle.continues = Some(first.id.clone());
    let mut last = talk("last", Some(3));
    last.continues = Some(middle.id.clone());
    let mut next = talk("next", None);
    for (item, session) in [(&first, "a"), (&middle, "b"), (&last, "c")] {
        put(&f, item.clone(), had("synthetic", session)).await;
    }
    f.svc
        .db
        .write(move |tx| {
            for row in [&mut middle, &mut last] {
                ends::start(tx, row, None)?.expect("continuation");
                let kept = delegation(tx, &row.id)?.expect("line");
                assert_eq!(
                    (kept.version, kept.enabled, kept.stored.pairs.len()),
                    (0, false, 0)
                );
                ends::parent_ends(tx, &row.id)?;
                assert_eq!(delegation(tx, &row.id)?.expect("link").version, 0);
            }
            ends::forget(tx, &middle.id)?;
            store::delete(tx, &middle.id, &middle, 4)?;
            let line = delegation(tx, "last")?.expect("linked").line;
            // A later grant uses all of its starts and is deleted as well.
            tx.execute(
                "UPDATE agents_delegation SET enabled=1,version=1 WHERE parent='last'",
                [],
            )?;
            tx.execute("UPDATE agents_lines SET used=3 WHERE line=?1", [&line])?;
            ends::forget(tx, &last.id)?;
            store::delete(tx, &last.id, &last, 5)?;
            // The new reservation gets its edge only when the user selects the first entry.
            next.continues = Some(first.id);
            store::put(tx, &next)?;
            crate::past_tests::insert_chat(tx, &next.id, had("synthetic", "b").expect("chat"))?;
            ends::start(tx, &mut next, None)?.expect("earliest terminal");
            let current = delegation(tx, &next.id)?.expect("counter");
            assert_eq!(current.line, line);
            assert!(!current.enabled && current.stored.pairs.is_empty());
            assert_eq!(current.version, 1);
            Ok(())
        })
        .await
        .expect("chain");
    let service = f.again();
    let result = service
        .delegation(GetAgent { id: "next".into() })
        .await
        .expect("restart");
    assert_eq!(
        (result.used, result.enabled, result.pairs.len()),
        (3, false, 0)
    );
}

#[tokio::test]
async fn neither_an_unrelated_tool_nor_a_different_terminal_session_inherits_the_line() {
    for (tool, session) in [("claude", "talk-parent"), ("synthetic", "another-session")] {
        let f = family(&[], 3).await;
        let mut earlier = crate::past_tests::moved("old", Some(1), session);
        earlier.profile = "synth".into();
        put(&f, earlier, had(tool, "first")).await;
        f.write("parent", |_, _, task| {
            task.continues = Some("old".into());
            Ok(())
        })
        .await;
        close(&f, "parent", CloseHow::Ended).await;
        f.svc
            .delete_one("parent", false)
            .await
            .expect("delete")
            .expect("closed");
        assert_eq!(count(&f, "SELECT count(*) FROM agents_delegation").await, 0);
        assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 0);
    }
}
