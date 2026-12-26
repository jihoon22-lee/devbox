use super::*;
use crate::chat::test_fixture::Fixture;
use crate::{AgentMode, state::AgentState};
use devbox_harness::model::ChosenSettings;
use devbox_protocol::Fail;

fn save(name: &str) -> SavePreset {
    SavePreset {
        id: None,
        version: None,
        name: name.into(),
        profile: "synth".into(),
        mode: AgentMode::Chat,
        settings: ChosenSettings {
            model: Some("first".into()),
            ..Default::default()
        },
    }
}

fn edit(of: &AgentPreset, name: &str) -> SavePreset {
    SavePreset {
        id: Some(of.id.clone()),
        version: Some(of.version),
        ..save(name)
    }
}

async fn names(f: &Fixture) -> Vec<String> {
    let list = f.svc.presets(NoParams {}).await.expect("list");
    list.items.into_iter().map(|preset| preset.name).collect()
}

fn refused<T: std::fmt::Debug>(result: crate::service::Result<T>) -> AgentsError {
    match result {
        Err(Fail::Domain(error)) => error,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_preset_changed_elsewhere_is_not_overwritten() {
    let f = Fixture::new();
    let made = f.svc.preset_save(save("Fix")).await.expect("new");
    assert_eq!(made.version, 1);
    let mut first = edit(&made, "Fix");
    first.settings.model = Some("second".into());
    let kept = f.svc.preset_save(first).await.expect("first edit");
    assert_eq!(kept.version, 2);

    let mut late = edit(&made, "Late");
    late.settings.model = Some("third".into());
    let error = refused(f.svc.preset_save(late).await);
    assert!(matches!(error, AgentsError::PresetChanged {}), "{error:?}");
    let stale = DeletePreset {
        id: made.id.clone(),
        version: made.version,
    };
    let error = refused(f.svc.preset_delete(stale).await);
    assert!(matches!(error, AgentsError::PresetChanged {}), "{error:?}");
    // Version 0 is what no stored one has, and is not a way to make one.
    for id in [made.id.as_str(), "unknown", "no such/id"] {
        let mut zero = save("Zero");
        (zero.id, zero.version) = (Some(id.into()), Some(0));
        let error = refused(f.svc.preset_save(zero).await);
        assert!(
            matches!(error, AgentsError::PresetChanged {}),
            "{id}: {error:?}"
        );
    }
    let list = f.svc.presets(NoParams {}).await.expect("list");
    assert_eq!(list.items, std::slice::from_ref(&kept));

    let current = DeletePreset {
        id: kept.id.clone(),
        version: kept.version,
    };
    f.svc.preset_delete(current).await.expect("delete");
    // A removed one is a changed one.
    let error = refused(f.svc.preset_save(edit(&kept, "Fix")).await);
    assert!(matches!(error, AgentsError::PresetChanged {}), "{error:?}");
    assert!(names(&f).await.is_empty());
}

#[tokio::test]
async fn names_differ_by_more_than_case() {
    let f = Fixture::new();
    let review = f.svc.preset_save(save(" 리뷰 ")).await.expect("Korean");
    assert_eq!(review.name, "리뷰");
    let fix = f.svc.preset_save(save("Fix")).await.expect("English");
    for name in ["리뷰 ", "fix"] {
        let error = refused(f.svc.preset_save(save(name)).await);
        assert!(matches!(error, AgentsError::PresetNameTaken {}), "{name}");
    }
    let error = refused(f.svc.preset_save(edit(&review, "FIX")).await);
    assert!(
        matches!(error, AgentsError::PresetNameTaken {}),
        "{error:?}"
    );
    // Its own name is not another one's.
    f.svc
        .preset_save(edit(&fix, "FIX"))
        .await
        .expect("new case");
    f.svc.preset_save(save("apple")).await.expect("third");
    assert_eq!(names(&f).await, ["apple", "FIX", "리뷰"]);
}

#[tokio::test]
async fn a_shape_that_cannot_be_kept_is_refused() {
    let f = Fixture::new();
    let long = "가".repeat(60);
    f.svc.preset_save(save(&long)).await.expect("60 characters");
    let mut cli = save("cli");
    cli.mode = AgentMode::Cli;
    let mut half = save("half");
    half.version = Some(1);
    let mut control = save("model");
    control.settings.model = Some("a\nb".into());
    let mut path = save("path");
    path.profile = String::new();
    for bad in [
        save("  "),
        save(&"가".repeat(61)),
        save("a\tb"),
        cli.clone(),
        half,
        control,
        path,
    ] {
        let shown = format!("{bad:?}");
        let error = refused(f.svc.preset_save(bad).await);
        assert!(matches!(error, AgentsError::InvalidInput), "{shown}");
    }
    cli.settings = ChosenSettings::default();
    cli.profile = "my tool.v2".into();
    f.svc.preset_save(cli).await.expect("command line");
}

#[tokio::test]
async fn the_51st_preset_is_refused() {
    let f = Fixture::new();
    let mut last = None;
    for n in 0..50 {
        let made = f.svc.preset_save(save(&format!("p{n}"))).await;
        last = Some(made.expect("room"));
    }
    let error = refused(f.svc.preset_save(save("one more")).await);
    assert!(
        matches!(error, AgentsError::PresetLimit { limit: 50 }),
        "{error:?}"
    );
    let last = last.expect("made");
    f.svc
        .preset_save(edit(&last, "renamed"))
        .await
        .expect("an edit");
}

#[tokio::test]
async fn an_unreadable_preset_does_not_hide_the_others() {
    let f = Fixture::new();
    let broken = f.svc.preset_save(save("Broken")).await.expect("first");
    f.svc.preset_save(save("Whole")).await.expect("second");
    let id = broken.id.clone();
    f.svc
        .db
        .write(move |tx| tx.execute("UPDATE agents_presets SET body='{}' WHERE id=?1", [id]))
        .await
        .expect("another shape");
    assert_eq!(names(&f).await, ["Whole"]);
    // It holds its name until it is deleted.
    let error = refused(f.svc.preset_save(save("broken")).await);
    assert!(
        matches!(error, AgentsError::PresetNameTaken {}),
        "{error:?}"
    );
    let delete = DeletePreset {
        id: broken.id,
        version: broken.version,
    };
    f.svc.preset_delete(delete).await.expect("delete");
    f.svc.preset_save(save("broken")).await.expect("free again");
    assert_eq!(names(&f).await, ["broken", "Whole"]);
}

#[tokio::test]
async fn a_deleted_preset_leaves_tasks_alone() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    let body = async || {
        f.svc
            .db
            .read(|c| {
                c.query_row(
                    "SELECT CAST(body AS BLOB) FROM agents_tasks WHERE id='a'",
                    [],
                    |row| row.get::<_, Vec<u8>>(0),
                )
            })
            .await
            .expect("body")
    };
    let before = body().await;
    let made = f.svc.preset_save(save("Fix")).await.expect("new");
    let kept = f.svc.preset_save(edit(&made, "Fix 2")).await.expect("edit");
    let delete = DeletePreset {
        id: kept.id,
        version: kept.version,
    };
    f.svc.preset_delete(delete).await.expect("delete");
    assert_eq!(body().await, before);
}
