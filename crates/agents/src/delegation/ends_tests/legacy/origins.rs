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

async fn two_running(f: &Fixture) {
    for id in ["one", "two"] {
        conversation(f, id, Some("spent"), AgentState::Running).await;
    }
    let previous = confirm(
        &f.svc,
        choice(&folder(f), "synth", "narrow"),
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
}

#[tokio::test]
async fn first_grant_shares_the_two_live_seats_but_only_its_own_confirmed_target() {
    let f = open_sibling().await;
    two_running(&f).await;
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

// v1.1.0 could grant the open sibling its own counter before the update.
async fn enabled_sibling() -> (Fixture, SetDelegation) {
    let f = open_sibling().await;
    let mut request = enable_request(&f).await;
    request.version = 1;
    let target = confirm(&f.svc, request.pairs[0].clone(), TrustChoice::Use).await;
    let body = serde_json::to_string(&Stored {
        pairs: vec![target],
        next: 2,
        refused: None,
    })
    .expect("own target");
    f.svc
        .db
        .write(move |tx| {
            grant(tx, "open", 0)?;
            tx.execute(
                "UPDATE agents_delegation SET enabled=1,body=?1 WHERE parent='open'",
                [body],
            )?;
            Ok(())
        })
        .await
        .expect("v1.1.0 grant on another line");
    (f, request)
}

#[tokio::test]
async fn legacy_enabled_grant_cannot_start_a_fourth_child() {
    let (f, _) = enabled_sibling().await;
    repairs::refuses_start(&f, "open", false, 3, crate::delegation::run::failed()).await;
    assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 3);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_children").await, 0);
}

#[tokio::test]
async fn legacy_enabled_grant_cannot_take_a_third_live_seat() {
    let (f, _) = enabled_sibling().await;
    two_running(&f).await;
    repairs::refuses_start(&f, "open", false, 2, crate::delegation::run::failed()).await;
    assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 2);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_children").await, 2);
}

#[tokio::test]
async fn legacy_enabled_settings_allow_revocation_without_advertising_a_fresh_budget() {
    let (f, mut request) = enabled_sibling().await;
    let revision = f.svc.db.rev();
    let id = GetAgent { id: "open".into() };
    let saved = f.svc.delegation(id).await.expect("settings");
    assert_eq!(f.svc.db.rev(), revision);
    assert!(saved.enabled && saved.step.is_none());
    assert_eq!(saved.version, 1);
    assert!(saved.budget_uncertain);
    request.enabled = false;
    request.pairs.clear();
    let off = f.svc.set_delegation(request).await.expect("switch off");
    assert!(!off.enabled && off.step.is_none());
    assert_eq!(off.version, 2);
    assert!(off.budget_uncertain);
}

#[tokio::test]
async fn legacy_enabled_settings_reject_changes_and_reactivation_without_a_write() {
    for disable in [false, true] {
        let (f, mut request) = enabled_sibling().await;
        if disable {
            let mut off = request.clone();
            off.enabled = false;
            off.pairs.clear();
            request.version = f.svc.set_delegation(off).await.expect("switch off").version;
        }
        let revision = f.svc.db.rev();
        assert!(matches!(
            f.svc.set_delegation(request).await,
            Err(Fail::Domain(AgentsError::PastUnavailable { .. }))
        ));
        assert_eq!(f.svc.db.rev(), revision);
        assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 2);
    }
}

#[tokio::test]
async fn legacy_enabled_child_view_flags_the_conflict() {
    let (f, _) = enabled_sibling().await;
    let list = f
        .svc
        .children(GetAgent { id: "open".into() })
        .await
        .expect("list");
    assert!(list.enabled);
    assert_eq!(
        serde_json::to_value(list).expect("view")["budgetUncertain"],
        true
    );
}

async fn local_child(f: &Fixture, state: AgentState) {
    conversation(f, "local", Some("open"), state).await;
    f.svc
        .db
        .write(|tx| {
            let grant = delegation(tx, "open")?.expect("old grant");
            let body = serde_json::to_string(&Body {
                checkout: None,
                call: "local".into(),
                turn: "turn".into(),
                generation: 1,
                pair: grant.stored.pairs[0].pair.id.clone(),
                confirmed: grant.stored.pairs[0].clone(),
            })
            .expect("local seat");
            tx.execute("UPDATE agents_lines SET used=1 WHERE line='open'", [])?;
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,body)
             VALUES ('open',1,'open','bound','local','local',?1)",
                [body],
            )?;
            Ok(())
        })
        .await
        .expect("local child");
}

#[tokio::test]
async fn legacy_enabled_direct_input_to_a_closed_parents_child_observes_the_open_sibling() {
    use crate::delegation::again::{self, Full};
    let (f, _) = enabled_sibling().await;
    two_running(&f).await;
    local_child(&f, AgentState::Running).await;
    f.write("one", |_, _, task| {
        task.state = AgentState::Idle;
        Ok(())
    })
    .await;
    let room = async || {
        f.svc
            .db
            .read(|tx| again::room(tx, "one"))
            .await
            .expect("room")
    };
    let Err(Full::Seats(running)) = room().await else {
        panic!("the other branch is still open");
    };
    assert_eq!(running.len(), 2);
    f.write("two", |_, _, task| {
        task.state = AgentState::Idle;
        Ok(())
    })
    .await;
    room().await.expect("one free seat across the branches");
    f.write("two", |_, _, task| {
        task.state = AgentState::Running;
        Ok(())
    })
    .await;
    close(&f, "open", CloseHow::Ended).await;
    room().await.expect("no open parent");
}

#[tokio::test]
async fn legacy_enabled_direct_input_counts_the_other_lines_live_seats_only() {
    use crate::delegation::again::{self, Full};
    let (f, _) = enabled_sibling().await;
    two_running(&f).await;
    local_child(&f, AgentState::Idle).await;
    let room = async || {
        f.svc
            .db
            .read(|tx| again::room(tx, "local"))
            .await
            .expect("room")
    };
    let Err(Full::Seats(running)) = room().await else {
        panic!("a third simultaneous child could wake");
    };
    assert_eq!(
        running.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["one", "two"]
    );
    f.write("one", |_, _, task| {
        task.state = AgentState::Idle;
        Ok(())
    })
    .await;
    room()
        .await
        .expect("a user can wake a child when one seat is free");
}

#[tokio::test]
async fn legacy_enabled_child_is_visible_and_stoppable_but_cannot_get_more_instructions() {
    let (f, _) = enabled_sibling().await;
    local_child(&f, AgentState::Running).await;
    f.write("open", |tx, chat, _| {
        chat.record.turn = Some(OpenTurn {
            id: "turn".into(),
            by: TurnBy::User,
            started_ms: 1,
            quiet: false,
        });
        tx.execute_batch(
            "INSERT INTO agents_calls VALUES ('open',1,'stop','turn','hash','asked','{}');",
        )
    })
    .await;
    let view = f
        .svc
        .children(GetAgent { id: "open".into() })
        .await
        .expect("list");
    assert_eq!(view.children.len(), 1);
    assert_eq!(view.children[0].task.as_deref(), Some("local"));
    assert_eq!(view.children[0].state, crate::ChildState::Running);
    f.svc
        .db
        .write(|tx| {
            let from = Caller {
                parent: "open".into(),
                generation: 1,
                turn: "turn".into(),
                call: "stop".into(),
            };
            assert_eq!(
                crate::delegation::stop::halt_from(tx, &from, 1)?,
                Ok(Some("local".into()))
            );
            assert!(crate::delegation::stop::pending(tx, "local")?);
            assert!(seats::target(tx, "open", "t1")?.is_err());
            Ok(())
        })
        .await
        .expect("stop only");
}

#[tokio::test]
async fn legacy_enabled_grant_still_works_with_an_unrelated_spent_line() {
    let (f, request) = enabled_sibling().await;
    f.write("open", |_, chat, _| {
        chat.record.conversation.as_mut().expect("identity").id = "unrelated".into();
        Ok(())
    })
    .await;
    let saved = f.svc.set_delegation(request).await.expect("own settings");
    assert!(saved.enabled && saved.step.is_some());
    assert_eq!(saved.used, 0);
    let pair = saved.pairs[0].pair.id.clone();
    assert!(
        serde_json::to_value(saved)
            .expect("settings")
            .get("budgetUncertain")
            .is_none()
    );
    two_running(&f).await;
    local_child(&f, AgentState::Idle).await;
    f.svc
        .db
        .read(move |tx| {
            assert!(seats::target(tx, "open", &pair)?.is_ok());
            crate::delegation::again::room(tx, "local")?.expect("unrelated running children");
            Ok(())
        })
        .await
        .expect("own target");
}

#[tokio::test]
async fn legacy_enabled_mcp_list_cannot_offer_a_fresh_budget() {
    let (f, _) = enabled_sibling().await;
    assert!(
        crate::delegation::text::list(&f.svc, "open".into())
            .await
            .is_none()
    );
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
