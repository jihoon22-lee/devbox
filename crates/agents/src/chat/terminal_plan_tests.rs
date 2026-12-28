use super::queue_tests::{asked as reserve, queue};
use super::{model::SubmitHow, terminal_fixture::*, to_terminal::ToTerminal};
use crate::model::{AgentsError, GetAgent};
use devbox_harness::model::ReportedPermission;

#[tokio::test]
async fn the_plan_names_profile_rights_without_values_or_an_explicit_choice() {
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    let mut svc = place.f.again();
    let mut profile = crate::profile::resolve(&[], "codex").expect("built-in profile");
    profile.command =
        "codex --dangerously-bypass-approvals-and-sandbox --sandbox=private-value -m private-model"
            .into();
    std::sync::Arc::get_mut(&mut svc)
        .expect("private service")
        .profiles
        .push(profile);
    let plan = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("terminal plan");
    assert_eq!(
        plan.rights,
        ["--dangerously-bypass-approvals-and-sandbox", "--sandbox"]
    );
    assert!(plan.carried_permission.is_none());
    assert!(
        !serde_json::to_string(&plan)
            .expect("plan JSON")
            .contains("private-")
    );
}

#[tokio::test]
async fn a_changed_permission_in_the_same_generation_invalidates_the_confirmed_move() {
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    let svc = &place.f.svc;
    place
        .f
        .write("a", |_, chat, _| {
            chat.record.chosen.permission = Some("full".into());
            chat.record.reported.permission = Some(ReportedPermission {
                value: Some("read-only".into()),
                detail: String::new(),
            });
            Ok(())
        })
        .await;
    let ask = || svc.terminal_plan(GetAgent { id: "a".into() });
    let before = ask().await.expect("terminal plan");
    assert_eq!(before.carried_permission.as_deref(), Some("read-only"));
    place
        .f
        .write("a", |_, chat, _| {
            chat.record.settings_version += 1;
            chat.record
                .reported
                .permission
                .as_mut()
                .expect("stored value")
                .value = Some("full".into());
            Ok(())
        })
        .await;
    let after = ask().await.expect("terminal plan");
    assert_eq!(before.generation, after.generation);
    assert_ne!(before.plan, after.plan);
    assert_eq!(after.carried_permission.as_deref(), Some("full"));
    let stale = ToTerminal {
        id: "a".into(),
        generation: before.generation,
        plan: before.plan,
        stop_running: false,
        confirmed: None,
        reservations: None,
    };
    assert!(matches!(
        domain(svc.to_terminal(stale).await),
        AgentsError::StateChanged { .. }
    ));
    assert!(place.starts(&CODEX).is_empty());
    assert_eq!(ask().await.expect("terminal plan").plan, after.plan);
}

#[tokio::test]
async fn only_the_record_says_the_tool_was_used() {
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    let ask = || place.f.svc.terminal_plan(GetAgent { id: "a".into() });
    assert!(ask().await.expect("terminal plan").used);
    place
        .f
        .write("a", |_, chat, _| {
            chat.record
                .conversation
                .as_mut()
                .expect("stored value")
                .used = false;
            Ok(())
        })
        .await;
    assert!(!ask().await.expect("terminal plan").used);
}

#[tokio::test]
async fn a_folder_decision_changes_the_plan() {
    use super::{model::UsedTrust, to_terminal::TerminalFolderSettings};
    use devbox_harness::adapter::FolderSettings;
    let place = Place::new().await;
    place.chat("a", &TOOLS[2]).await;
    let plan = || place.f.svc.terminal_plan(GetAgent { id: "a".into() });
    let set = async |settings| {
        place
            .f
            .write("a", move |_, chat, _| {
                chat.record.trust = Some(UsedTrust {
                    settings,
                    shown: vec![],
                });
                Ok(())
            })
            .await
    };
    set(FolderSettings::Use).await;
    let allowed = plan().await.expect("allowed");
    set(FolderSettings::Without).await;
    let excluded = plan().await.expect("excluded");
    assert_ne!(allowed.plan, excluded.plan);
    assert_eq!(
        excluded.folder_settings,
        Some(TerminalFolderSettings::Exclude)
    );
    place.chat("b", &CODEX).await;
    let other = place
        .f
        .svc
        .terminal_plan(GetAgent { id: "b".into() })
        .await
        .expect("warn");
    assert_eq!(other.folder_settings, Some(TerminalFolderSettings::Confirm));
}

#[tokio::test]
async fn a_refused_instruction_stays_recoverable_in_chat() {
    use super::{model::SubmitHow, queue_tests::asked as reserve};
    let place = Place::new().await;
    let id = crate::create::new_id();
    place.chat(&id, &CODEX).await;
    let f = &place.f;
    crate::prepare::private_dir(&super::images_tests::folder(f, &id)).expect("folder");
    let image = super::images_tests::small(f, &id).await;
    super::send_images_tests::reserved(f, &id, "refused", &[&image]).await;
    f.write(&id, |tx, _, _| {
        tx.execute("UPDATE agents_instructions SET state='refused'", [])?;
        Ok(())
    })
    .await;
    reserve(f, &id, "waiting", SubmitHow::Queue).await;
    assert!(matches!(
        domain(place.moves(&id).await),
        AgentsError::MoveRefused {}
    ));
    f.svc
        .attachment(super::images_tests::get(&id, &image))
        .await
        .expect("still available");
    assert!(place.starts(&CODEX).is_empty());
}

#[tokio::test]
async fn a_late_rights_change_aborts_the_final_write() {
    use super::{model::SubmitHow, queue_tests::asked as reserve};
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    reserve(&place.f, "a", "pending", SubmitHow::Queue).await;
    let confirmed = asked(&place.f.svc, "a").await.expect("confirmation");
    let home = place.home.clone();
    place
        .f
        .write("a", move |tx, chat, _| {
            chat.record.reported.permission = Some(ReportedPermission {
                value: Some("full".into()),
                detail: String::new(),
            });
            super::store::update(tx, chat)?;
            let profile = crate::profile::resolve(&[], "codex").expect("profile");
            let result = super::to_terminal::put_moved(
                tx,
                &confirmed,
                "launch".into(),
                &profile,
                devbox_harness::adapter::Family::Codex,
                &home,
            )?;
            assert!(matches!(result, Err(AgentsError::StateChanged { .. })));
            assert_eq!(super::store::unfinished(tx, "a")?.len(), 1);
            Ok(())
        })
        .await;
}

#[tokio::test]
async fn a_retry_after_a_move_does_not_take_new_profile_rights() {
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    let svc = &place.f.svc;
    svc.leave_chat(&asked(svc, "a").await.expect("plan"))
        .await
        .expect("moved");
    let mut again = place.f.again();
    let mut profile = crate::profile::resolve(&[], "codex").expect("profile");
    profile.command.push_str(" --sandbox danger-full-access");
    std::sync::Arc::get_mut(&mut again)
        .expect("private")
        .profiles
        .push(profile);
    assert!(matches!(
        domain(again.resume("a").await),
        AgentsError::StateChanged { .. }
    ));
    assert!(place.starts(&CODEX).is_empty());
}

#[tokio::test]
async fn a_plugin_added_after_a_failed_launch_requires_a_fresh_terminal_plan() {
    use super::{model::UsedTrust, to_terminal::TerminalFolderSettings};
    use devbox_harness::adapter::FolderSettings;
    let place = Place::new().await;
    let tool = &TOOLS[2];
    place.chat("a", tool).await;
    let svc = &place.f.svc;
    let folder = place.folder.clone();
    let file = place.folder.join("opencode.json");
    std::fs::write(&file, "{}").expect("owned settings");
    place
        .f
        .write("a", move |_, chat, _| {
            chat.record.folder_identity = Some(
                super::trust::FolderId::of(&folder)
                    .expect("identity")
                    .to_string(),
            );
            chat.record.folder = folder.to_string_lossy().into_owned();
            chat.record.trust = Some(UsedTrust {
                settings: FolderSettings::Use,
                shown: vec![file],
            });
            Ok(())
        })
        .await;
    let before = asked(svc, "a").await.expect("plan");
    let allowed = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("approved");
    assert_eq!(allowed.folder_settings, Some(TerminalFolderSettings::Allow));
    svc.leave_chat(&before).await.expect("moved");
    let elsewhere = place.home.join("missing");
    std::fs::rename(&place.folder, &elsewhere).expect("hide");
    assert!(svc.resume("a").await.is_err());
    std::fs::create_dir(&place.folder).expect("replacement");
    std::fs::write(place.folder.join("opencode.json"), "{}").expect("same names");
    let changed = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("replacement");
    assert!(changed.needs_confirmation);
    assert_eq!(
        changed.folder_settings,
        Some(TerminalFolderSettings::Confirm)
    );
    std::fs::rename(&place.folder, place.home.join("replacement")).expect("put aside");
    std::fs::rename(&elsewhere, &place.folder).expect("restore");
    let plugins = place.folder.join(".opencode/plugins");
    std::fs::create_dir_all(&plugins).expect("plugins");
    std::fs::write(plugins.join("extra.ts"), "").expect("inert fixture");
    assert!(matches!(
        domain(svc.resume("a").await),
        AgentsError::StateChanged { .. }
    ));
    assert!(place.starts(tool).is_empty());
    let fresh = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("fresh plan");
    assert_ne!(fresh.plan, before.plan);
    assert!(fresh.needs_confirmation);
    assert_eq!(fresh.folder_settings, Some(TerminalFolderSettings::Confirm));
    assert!(
        fresh
            .folder_files
            .iter()
            .any(|name| name.ends_with("extra.ts"))
    );
    std::fs::write(plugins.join("another.ts"), "").expect("later addition");
    assert!(matches!(
        domain(svc.resume_confirmed("a", Some(fresh.plan)).await),
        AgentsError::StateChanged { .. }
    ));
    assert!(place.starts(tool).is_empty());
    let latest = asked(svc, "a").await.expect("latest");
    let launched = svc
        .resume_confirmed("a", Some(latest.plan))
        .await
        .expect("confirmed");
    place.answers(&launched, "hello").await;
}

#[tokio::test]
async fn a_moved_pi_terminal_offers_a_fresh_plan_for_the_session_of_its_next_turn() {
    use crate::{hooks::HookSource, state::AgentState};
    let place = Place::new().await;
    let tool = &TOOLS[4];
    place.chat("a", tool).await;
    let svc = &place.f.svc;
    let before = asked(svc, "a").await.expect("plan");
    let moved = place.moves("a").await.expect("moved");
    place.answers(&moved.task, "hello").await;
    let other = "019a2b3c-7d8e-7f00-8000-000000000005";
    place
        .hears(
            "a",
            HookSource::Pi,
            serde_json::json!({"v":1,"event":"working","sessionId":other}),
        )
        .await;
    place.types(&moved.task, "exit");
    let ended = place.state("a", AgentState::Review).await;
    assert_eq!(ended.session_id.as_deref(), Some(other));
    assert!(matches!(
        domain(svc.resume("a").await),
        AgentsError::StateChanged { .. }
    ));
    let current = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("current plan");
    assert_ne!(current.plan, before.plan);
    assert!(current.needs_confirmation);
    assert_eq!(current.session.as_deref(), Some(other));
    assert!(matches!(
        domain(svc.resume_confirmed("a", Some(before.plan)).await),
        AgentsError::StateChanged { .. }
    ));
    let resumed = svc
        .resume_confirmed("a", Some(current.plan))
        .await
        .expect("confirmed");
    assert_eq!(resumed.session_id.as_deref(), Some(other));
    place.answers(&resumed, "again").await;
    assert!(place.starts(tool).last().expect("command").ends_with(other));
}

#[tokio::test]
async fn an_unchanged_unresolved_argument_needs_consent_for_every_launch() {
    let tool = &TOOLS[1];
    let mut profile = crate::profile::resolve(&[], tool.id).expect("profile");
    profile.command = r#"claude --mcp-config "./$CONFIG_FILE""#.into();
    let place = Place::with_profile(Some(profile)).await;
    place.chat("a", tool).await;
    let svc = &place.f.svc;
    let before = asked(svc, "a").await.expect("plan");
    let moved = svc.to_terminal(before.clone()).await.expect("move");
    place.answers(&moved.task, "first").await;
    place.turn("a", tool).await;
    place.types(&moved.task, "exit");
    place.state("a", crate::state::AgentState::Review).await;
    let next = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("plan");
    assert_eq!(next.plan, before.plan);
    assert!(next.needs_confirmation);
    assert!(matches!(
        domain(svc.resume("a").await),
        AgentsError::StateChanged { .. }
    ));
    assert_eq!(place.starts(tool).len(), 1);
    let second = svc
        .resume_confirmed("a", Some(next.plan))
        .await
        .expect("confirmed");
    place.answers(&second, "second").await;
    assert_eq!(place.starts(tool).len(), 2);
}

#[tokio::test]
async fn a_switched_session_rejects_a_redirect_before_the_helper_or_tool_can_start() {
    use crate::{hooks::HookSource, state::AgentState};
    let place = Place::new().await;
    let tool = &TOOLS[2];
    place.chat("a", tool).await;
    let moved = place.moves("a").await.expect("moved");
    place.answers(&moved.task, "first").await;
    let other = "019a2b3c-7d8e-7f00-8000-000000000005";
    place
        .hears(
            "a",
            HookSource::Opencode,
            serde_json::json!({"v":1,"event":"working","sessionId":other}),
        )
        .await;
    place.types(&moved.task, "exit");
    let ended = place.state("a", AgentState::Review).await;
    assert_eq!(ended.session_id.as_deref(), Some(other));
    let old = asked(&place.f.svc, "a").await.expect("switch");
    let log = place.home.join("fake-opencode/starts");
    let before = std::fs::read(&log).expect("launches including --help");
    for command in [
        "env -C /other opencode",
        "opencode --session=elsewhere",
        "opencode && opencode",
    ] {
        let mut svc = place.f.again();
        let mut profile = crate::profile::resolve(&[], tool.id).expect("profile");
        profile.command = command.into();
        std::sync::Arc::get_mut(&mut svc)
            .expect("own")
            .profiles
            .push(profile);
        assert!(matches!(
            domain(asked(&svc, "a").await),
            AgentsError::StateChanged { .. }
        ));
        assert!(matches!(
            domain(svc.resume_confirmed("a", Some(old.plan.clone())).await),
            AgentsError::StateChanged { .. }
        ));
        assert_eq!(std::fs::read(&log).expect("launches"), before);
    }
}

#[tokio::test]
async fn a_moved_claude_can_start_a_new_conversation_without_the_missing_id() {
    let place = Place::new().await;
    let tool = &TOOLS[1];
    place.chat("a", tool).await;
    let svc = &place.f.svc;
    let old = asked(svc, "a").await.expect("plan");
    svc.leave_chat(&old).await.expect("move");
    svc.mark_conversation_missing("a", false)
        .await
        .expect("missing");
    let task = svc.get("a").await.expect("task");
    let fresh = svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("fresh");
    assert!(fresh.session.is_none());
    assert_ne!(fresh.plan, old.plan);
    let request = |plan: &str| {
        serde_json::from_value(serde_json::json!({
            "id":"a","action":"startNew","updatedMs":task.updated_ms,"plan":plan
        }))
        .expect("request")
    };
    assert!(matches!(
        domain(svc.recover_conversation(request(&old.plan)).await),
        AgentsError::StateChanged { .. }
    ));
    // The chat fixture speaks only --resume. A fresh terminal records its arguments and exits.
    let log = crate::plan::sh_quote(&place.home.join("fake-claude/starts").display().to_string());
    devbox_test_support::write_executable(
        &place.home.join("fixture-bin/claude"),
        &format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\necho 'echo: fresh'\n"),
    );
    let opened = svc
        .recover_conversation(request(&fresh.plan))
        .await
        .expect("fresh conversation");
    assert!(opened.session_id.is_none());
    place.answers(&opened, "fresh").await;
    let command = &place.starts(tool)[0];
    assert!(!command.contains(TALK) && !command.contains("--resume"));
}

#[tokio::test]
async fn opencode_keeps_the_checked_folder_decision_and_refuses_rights_it_would_lose() {
    use super::to_terminal::TerminalFolderSettings;
    let place = Place::new().await;
    let tool = &TOOLS[2];
    place.chat("a", tool).await;
    let svc = &place.f.svc;
    std::fs::write(place.home.join("opencode.json"), r#"{"mcp":{}}"#).expect("owned home");
    let ask = || svc.terminal_plan(GetAgent { id: "a".into() });
    let initial = ask().await.expect("question");
    assert_eq!(
        initial.folder_settings,
        Some(TerminalFolderSettings::Confirm)
    );
    place
        .f
        .write("a", |_, chat, _| {
            chat.record.opening.permission = Some("ask".into());
            Ok(())
        })
        .await;
    assert!(ask().await.is_err());
    assert!(place.starts(tool).is_empty());
    place
        .f
        .write("a", |_, chat, _| {
            chat.record.opening.permission = None;
            Ok(())
        })
        .await;
    let moved = place.moves("a").await.expect("confirmed");
    place.answers(&moved.task, "hello").await;
}

#[tokio::test]
async fn pi_and_omp_need_consent_again_for_the_same_dangling_settings_link() {
    for (tool, file) in [
        (&TOOLS[4], ".pi/settings.json"),
        (&TOOLS[5], ".omp/settings.json"),
    ] {
        let place = Place::new().await;
        place.chat("a", tool).await;
        let link = place.folder.join(file);
        std::fs::create_dir_all(link.parent().expect("parent")).expect("owned folder");
        std::os::unix::fs::symlink("missing", link).expect("dangling settings");
        let svc = &place.f.svc;
        let before = asked(svc, "a").await.expect("plan");
        svc.leave_chat(&before).await.expect("move");
        let retry = svc
            .terminal_plan(GetAgent { id: "a".into() })
            .await
            .expect("retry");
        assert_eq!(before.plan, retry.plan);
        assert!(retry.needs_confirmation, "{}", tool.id);
        assert!(matches!(
            domain(svc.resume("a").await),
            AgentsError::StateChanged { .. }
        ));
        assert!(place.starts(tool).is_empty());
    }
}

#[tokio::test]
async fn a_move_cannot_withdraw_a_reservation_the_window_did_not_back_up() {
    let place = Place::new().await;
    let svc = &place.f.svc;
    place.chat("a", &CODEX).await;
    reserve(&place.f, "a", "one", SubmitHow::Queue).await;
    let mut confirmed = serde_json::to_value(asked(svc, "a").await.expect("plan")).expect("encode");
    for reservations in [
        serde_json::Value::Null,
        serde_json::json!([]),
        serde_json::json!([["other", 1]]),
        serde_json::json!([["one", 2]]),
    ] {
        confirmed["reservations"] = reservations;
        let p = serde_json::from_value(confirmed.clone()).expect("reservation versions");
        assert!(matches!(
            domain(svc.leave_chat(&p).await),
            AgentsError::InstructionChanged {}
        ));
        assert_eq!(queue(&place.f, "a").await.items[0].id, "one");
    }
    confirmed["reservations"] = serde_json::json!([["one", 1]]);
    let p = serde_json::from_value(confirmed).expect("reservation versions");
    assert_eq!(svc.leave_chat(&p).await.expect("move").withdrawn.len(), 1);
}

#[tokio::test]
async fn a_move_accounts_for_the_direct_instruction_promoted_during_shutdown() {
    for restarted in [true, false] {
        let place = Place::new().await;
        let f = &place.f;
        place.chat("a", &CODEX).await;
        if !restarted {
            f.svc.chats.stopped("a");
        }
        reserve(f, "a", "later", SubmitHow::Queue).await;
        let earlier = asked(&f.svc, "a").await.expect("plan");
        reserve(f, "a", "direct", SubmitHow::Send).await;
        let confirmed = asked(&f.svc, "a").await.expect("plan");
        let before = queue(f, "a").await;
        assert_eq!(before.direct.as_deref(), Some("direct"));
        let mut reversed = confirmed.clone();
        reversed.reservations.as_mut().expect("rows").reverse();
        let mut stale = confirmed.clone();
        stale.reservations.as_mut().expect("rows")[1].1 += 1;
        for wrong in [earlier, reversed, stale] {
            assert!(matches!(
                domain(f.svc.leave_chat(&wrong).await),
                AgentsError::InstructionChanged {}
            ));
            assert_eq!(queue(f, "a").await, before);
        }
        let moved = f.svc.leave_chat(&confirmed).await.expect("move");
        has_ended(&moved.task);
        let expected = [1, 0].map(|at| before.items[at].content.clone());
        assert_eq!(moved.withdrawn, expected);
    }
}
