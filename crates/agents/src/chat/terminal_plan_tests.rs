use super::{terminal_fixture::*, to_terminal::ToTerminal};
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
