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
