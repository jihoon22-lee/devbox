//! A v1.1.0 deletion can leave an active chat without an incoming edge.
use super::*;

async fn open_sibling() -> Fixture {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    fs::create_dir(folder(&f)).expect("work folder");
    let fork = talk("fork", Some(1));
    let mut switched = terminal("switched", Some(2), "b");
    switched.continues = Some(fork.id.clone());
    let mut spent = talk("spent", Some(3));
    spent.continues = Some(switched.id.clone());
    let mut open = talk("open", None);
    open.continues = Some(fork.id.clone());
    for (mut task, initial) in [(fork, "a"), (switched, "a"), (spent, "b"), (open, "a")] {
        task.profile = "synth".into();
        task.location = TaskLocation::Directory;
        task.workdir = folder(&f).display().to_string();
        task.project_id = None;
        task.branch = None;
        task.base_branch = None;
        task.worktree_path = None;
        put(&f, task, had("synthetic", initial)).await;
    }
    f.svc.db.write(move |tx| {
        grant(tx, "spent", 3)?;
        store::set_request(tx, "open", "open-request", "hash")?;
        // Only b had a counter in v1.1.0. The open branch had no grant.
        tx.execute(
            "UPDATE agents_tasks SET body=json_remove(body,'$.continues') WHERE id IN ('open','switched')",
            [],
        )?;
        let fork = store::get(tx, "fork")?.expect("fork");
        store::delete(tx, "fork", &fork, 4)
    }).await.expect("v1.1.0 deletion");
    f
}

async fn enable_request(f: &Fixture) -> SetDelegation {
    f.write("open", |_, chat, task| {
        chat.record.folder = task.workdir.clone();
        chat.record.version = Some("1.0.0".into());
        chat.record.chosen.permission = Some("narrow".into());
        chat.record.reported.permission = Some(ReportedPermission {
            value: Some("narrow".into()),
            ..Default::default()
        });
        Ok(())
    })
    .await;
    SetDelegation {
        id: "open".into(),
        generation: 1,
        version: 0,
        enabled: true,
        pairs: vec![choice(&folder(f), "claude", "default")],
        trust: None,
        stop_running: false,
        confirmed: None,
    }
}

#[tokio::test]
async fn preview_reads_the_spent_budget_without_a_grant_or_repair() {
    let f = open_sibling().await;
    for dormant in [false, true] {
        if dormant {
            f.svc
                .db
                .write(|tx| {
                    grant(tx, "open", 0)?;
                    tx.execute(
                        "UPDATE agents_delegation SET version=0 WHERE parent='open'",
                        [],
                    )?;
                    Ok(())
                })
                .await
                .expect("pre-grant link");
        }
        let request = GetAgent { id: "open".into() };
        let revision = f.svc.db.rev();
        let budget = f.svc.delegation(request.clone()).await.expect("preview");
        assert_eq!(
            (
                budget.used,
                budget.version,
                budget.enabled,
                budget.pairs.len()
            ),
            (3, 0, false, 0)
        );
        assert!(
            !f.svc
                .conversation(request)
                .await
                .expect("conversation")
                .delegates
        );
        assert_eq!(f.svc.db.rev(), revision);
        assert_eq!(
            count(&f, "SELECT count(*) FROM agents_delegation").await,
            1 + u32::from(dormant)
        );
        assert_eq!(
            count(&f, "SELECT count(*) FROM agents_lines").await,
            1 + u32::from(dormant)
        );
    }
}

#[tokio::test]
async fn preview_refuses_conflicting_spent_lines_without_changing_history() {
    let f = open_sibling().await;
    f.svc
        .db
        .write(|tx| grant(tx, "switched", 2))
        .await
        .expect("second spent line");
    let revision = f.svc.db.rev();
    let request = GetAgent { id: "open".into() };
    assert!(matches!(
        f.svc.delegation(request.clone()).await,
        Err(Fail::Domain(AgentsError::PastUnavailable { .. }))
    ));
    assert!(
        !f.svc
            .conversation(request)
            .await
            .expect("conversation")
            .delegates
    );
    assert_eq!(f.svc.db.rev(), revision);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_delegation").await, 2);
    assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 5);
}

#[tokio::test]
async fn first_grant_on_the_open_sibling_keeps_the_spent_line() {
    for dormant in [false, true] {
        let f = open_sibling().await;
        if dormant {
            f.svc
                .db
                .write(|tx| {
                    grant(tx, "open", 0)?;
                    tx.execute(
                        "UPDATE agents_delegation SET version=0 WHERE parent='open'",
                        [],
                    )?;
                    Ok(())
                })
                .await
                .expect("pre-grant link");
        }
        let saved = f
            .svc
            .set_delegation(enable_request(&f).await)
            .await
            .expect("first explicit grant");
        assert_eq!(
            (saved.used, saved.version, saved.enabled, saved.pairs.len()),
            (3, 1, true, 1)
        );
        assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
        still_spent(&f, "open", false).await;
    }
}

#[tokio::test]
async fn first_grant_shares_the_two_live_seats_but_only_its_own_confirmed_target() {
    let f = open_sibling().await;
    for id in ["one", "two"] {
        conversation(&f, id, Some("spent"), AgentState::Running).await;
    }
    let previous = confirm(
        &f.svc,
        choice(&folder(&f), "synth", "narrow"),
        TrustChoice::Use,
    )
    .await;
    let body = serde_json::to_string(&Stored {
        pairs: vec![previous],
        next: 2,
        refused: None,
    })
    .expect("old settings");
    f.svc
        .db
        .write(move |tx| {
            tx.execute("UPDATE agents_lines SET used=2 WHERE line='spent'", [])?;
            tx.execute(
                "UPDATE agents_delegation SET body=?1 WHERE parent='spent'",
                [body],
            )?;
            for (index, id) in ["one", "two"].iter().enumerate() {
                tx.execute(
                    "INSERT INTO agents_children(parent,number,line,state,task,request,body)
                 VALUES ('spent',?1,'spent','bound',?2,?2,'{}')",
                    params![index + 1, id],
                )?;
            }
            Ok(())
        })
        .await
        .expect("two running children");
    let saved = f
        .svc
        .set_delegation(enable_request(&f).await)
        .await
        .expect("first grant");
    assert_eq!((saved.used, saved.version, saved.pairs.len()), (2, 1, 1));
    assert_eq!(saved.pairs[0].pair.profile, "claude");
    repairs::refuses_start(&f, "open", false, 2, No::Busy).await;
    f.svc
        .db
        .read(|tx| {
            let older = delegation(tx, "spent")?.expect("old grant");
            assert!(!older.enabled);
            assert_eq!(older.stored.pairs[0].pair.profile, "synth");
            let bridge = delegation(tx, "switched")?.expect("budget only");
            assert!(!bridge.enabled && bridge.stored.pairs.is_empty());
            assert_eq!(seats::running(tx, "spent", None)?.len(), 2);
            Ok(())
        })
        .await
        .expect("independent grants");
}

#[tokio::test]
async fn first_grant_refuses_conflicting_spent_lines_without_saving_a_target() {
    let f = open_sibling().await;
    f.svc
        .db
        .write(|tx| grant(tx, "switched", 2))
        .await
        .expect("second spent line");
    assert!(matches!(
        f.svc.set_delegation(enable_request(&f).await).await,
        Err(Fail::Domain(AgentsError::PastUnavailable { .. }))
    ));
    assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 5);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM agents_delegation WHERE parent='open'"
        )
        .await,
        0
    );
}

#[tokio::test]
async fn an_open_sibling_keeps_the_spent_line_after_v110_deleted_the_fork() {
    let f = open_sibling().await;
    f.svc
        .db
        .write(move |tx| {
            remove(tx, "spent")?;
            remove(tx, "switched")
        })
        .await
        .expect("delete both later entries");
    let saved = f
        .again()
        .delegation(GetAgent { id: "open".into() })
        .await
        .expect("surviving chat");
    assert_eq!(
        (saved.used, saved.enabled, saved.pairs.len()),
        (3, false, 0)
    );
}

#[tokio::test]
async fn an_unreadable_adapter_cannot_hide_an_exact_spent_conversation() {
    for delete in [false, true] {
        let f = severed(&[("first", "b", "b")]).await;
        f.svc
            .db
            .write(move |tx| {
                tx.execute("UPDATE agents_chats SET adapter='[' WHERE id='last'", [])?;
                if delete {
                    remove(tx, "last")?;
                }
                Ok(())
            })
            .await
            .expect("unreadable adapter");
        assert_spent_on_resume(&f).await;
    }
}
