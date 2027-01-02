use super::*;
use crate::{chat::test_fixture::Fixture, state::AgentState, task_info::CriterionSource};
use devbox_core::HubMessage;
use devbox_secrets::{SetSecret, crypto::Key, mask::MASK};
use serde_json::json;

const ID: &str = "01cb4ca4-235a-406d-8695-4da12465e942";

fn plain(known: &Known, text: &str) -> MaskedText {
    let masked = known.mask(text);
    MaskedText {
        text: masked.text,
        count: masked.count,
    }
}

async fn fixture() -> (Fixture, SecretsService) {
    let f = Fixture::new();
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(devbox_secrets::MIGRATIONS[0].sql)?;
            tx.execute_batch(
                "INSERT INTO projects_projects(id,name,path,added_ms) VALUES
           ('p','Project','/owned-bundle-p',1),('q','Other','/owned-bundle-q',1);",
            )
        })
        .await
        .expect("fixtures");
    let secrets = SecretsService::with_key(
        f.svc.db.clone(),
        f.svc.paths.clone(),
        Key::from_bytes([3; 32]),
    )
    .await
    .expect("test store");
    (f, secrets)
}

fn get(id: &str) -> GetAgent {
    GetAgent { id: id.into() }
}

fn selected() -> ContextBundle {
    use sha2::{Digest, Sha256};
    let hash = format!("{:x}", Sha256::digest(b"sample"));
    serde_json::from_value(json!({
      "id":ID,"version":0,"projectId":"p","name":"Selected",
      "sources":[{"kind":"note","target":"today.md","root":"/vault","start":7,"end":7,
          "startColumn":0,"endColumn":6,"revision":hash,"excerpt":"sample","projectId":"q"}],
      "recipe":{"instruction":"explain","profile":"codex","workflowId":"review",
        "criteria":[
            {"label":"read","source":{"kind":"manual","checked":true}},
            {"label":"review","source":{"kind":"review","reviewed":true}},
            {"label":"test","source":{"kind":"check","definition":"check"}}
        ]}
    }))
    .expect("selected input")
}

#[tokio::test]
async fn selected_sources_keep_both_projects_but_never_carry_a_verdict() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    let mut events = s.hub.subscribe("agents.bundles_changed");
    let saved = s
        .save_bundle(selected(), &secrets, plain)
        .await
        .expect("save");
    assert_eq!((saved.count, saved.has_recipe, saved.version), (1, true, 1));
    assert!(matches!(
        events.recv().await,
        Some(HubMessage::Event { .. })
    ));
    let page = s.bundles(&secrets, plain).await.expect("headers");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, ID);
    assert!(
        serde_json::to_value(&page.items[0])
            .expect("header")
            .get("sources")
            .is_none()
    );
    let restored = f
        .again()
        .bundle(get(ID), &secrets, plain)
        .await
        .expect("read");
    assert_eq!(restored.project_id.as_deref(), Some("p"));
    let source = &restored.sources[0];
    assert_eq!(source.project_id.as_deref(), Some("q"));
    assert_eq!(source.root.as_deref(), Some("/vault"));
    assert_eq!(source.start_column, Some(0));
    assert_eq!(source.revision, selected().sources[0].revision);
    let recipe = restored.recipe.expect("recipe");
    assert_eq!(
        recipe.criteria[0].source,
        CriterionSource::Manual { checked: false }
    );
    assert_eq!(
        recipe.criteria[1].source,
        CriterionSource::Review { reviewed: false }
    );
    assert_eq!(
        recipe.criteria[2].source,
        CriterionSource::Check {
            definition: "check".into()
        }
    );
    assert_eq!(recipe.workflow_id.as_deref(), Some("review"));
}

#[tokio::test]
async fn another_excerpts_hash_is_never_saved_or_returned_as_current() {
    let (f, secrets) = fixture().await;
    let mut value = selected();
    let hash = value.sources[0].revision.clone();
    value.sources[0].excerpt = "Sample".into();
    f.svc
        .save_bundle(value, &secrets, plain)
        .await
        .expect("preserve selection");
    const READ: &str =
        "SELECT json_extract(body,'$.sources[0].revision') FROM agents_bundles WHERE id=?1";
    let revision: String = f
        .svc
        .db
        .read(|tx| tx.query_row(READ, [ID], |row| row.get(0)))
        .await
        .expect("stored");
    assert_eq!(revision, "unknown");
    const DAMAGE: &str =
        "UPDATE agents_bundles SET body=json_set(body,'$.sources[0].revision',?2) WHERE id=?1";
    f.svc
        .db
        .write(move |tx| tx.execute(DAMAGE, params![ID, hash]))
        .await
        .expect("stale on disk");
    let restored = f.svc.bundle(get(ID), &secrets, plain).await.expect("read");
    assert_eq!(restored.sources[0].revision, "unknown");
    assert_eq!(restored.sources[0].excerpt, "Sample");
}

#[tokio::test]
async fn save_delete_and_project_changes_obey_the_original_version() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    let mut missing = selected();
    missing.sources[0].project_id = Some("gone".into());
    assert!(matches!(
        s.save_bundle(missing, &secrets, plain).await,
        Err(Fail::Domain(AgentsError::ProjectNotFound { .. }))
    ));
    let mut original = selected();
    s.save_bundle(original.clone(), &secrets, plain)
        .await
        .expect("insert");
    assert!(matches!(
        s.save_bundle(original.clone(), &secrets, plain).await,
        Err(Fail::Domain(AgentsError::ListChanged))
    ));
    original.version = 1;
    let mut moved = original.clone();
    moved.project_id = Some("q".into());
    assert!(matches!(
        s.save_bundle(moved, &secrets, plain).await,
        Err(Fail::Domain(AgentsError::ListChanged))
    ));
    let (a, b) = tokio::join!(
        s.save_bundle(original.clone(), &secrets, plain),
        s.save_bundle(original.clone(), &secrets, plain)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let remove = |version| DeleteBundle {
        id: ID.into(),
        version,
    };
    assert!(matches!(
        s.delete_bundle(remove(1)).await,
        Err(Fail::Domain(AgentsError::ListChanged))
    ));
    let mut events = s.hub.subscribe("agents.bundles_changed");
    let done = s.delete_bundle(remove(2)).await.expect("remove");
    assert!(
        matches!(events.recv().await,Some(HubMessage::Event {rev,..}) if rev.to_string()==done.rev)
    );
    assert!(s.save_bundle(original, &secrets, plain).await.is_err());
    assert!(
        s.bundles(&secrets, plain)
            .await
            .expect("empty")
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn secrets_are_masked_before_storage_and_again_on_read_or_refused_when_locked() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    let locked = SecretsService::new(s.db.clone(), s.paths.clone());
    let mut source = selected();
    let before = "owned-bundle-canary";
    let after = "late-bundle-canary";
    source.name = format!("{before} {after}");
    source.sources[0].excerpt = source.name.clone();
    let recipe = source.recipe.as_mut().expect("recipe");
    recipe.instruction = source.name.clone();
    recipe.criteria[0].label = source.name.clone();
    secrets
        .set(SetSecret {
            name: "FIXTURE_ONE".into(),
            value: before.into(),
        })
        .await
        .expect("before");
    assert!(matches!(
        s.save_bundle(source.clone(), &locked, plain).await,
        Err(Fail::Domain(AgentsError::SecretsLocked))
    ));
    let saved = s
        .save_bundle(source, &secrets, plain)
        .await
        .expect("masked");
    assert_eq!(saved.name, format!("{MASK} {after}"));
    let saved: String =
        s.db.read(|tx| {
            tx.query_row("SELECT body FROM agents_bundles WHERE id=?1", [ID], |row| {
                row.get(0)
            })
        })
        .await
        .expect("body");
    assert!(!saved.contains(before));
    assert!(matches!(
        s.bundles(&locked, plain).await,
        Err(Fail::Domain(AgentsError::SecretsLocked))
    ));
    assert!(matches!(
        s.bundle(get(ID), &locked, plain).await,
        Err(Fail::Domain(AgentsError::SecretsLocked))
    ));
    secrets
        .set(SetSecret {
            name: "FIXTURE_TWO".into(),
            value: after.into(),
        })
        .await
        .expect("after");
    let visible = s
        .bundle(get(ID), &secrets, plain)
        .await
        .expect("masked again");
    let listed = s.bundles(&secrets, plain).await.expect("headers");
    assert_eq!(visible.sources[0].masked, Some(2));
    assert_eq!(visible.sources[0].revision, "unknown");
    assert!(
        !serde_json::to_string(&visible)
            .expect("output")
            .contains(after)
    );
    assert!(!listed.items[0].name.contains(after));
}

#[tokio::test]
async fn a_hidden_reference_is_never_retargeted_and_a_new_secret_invalidates_the_mask() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    let rev = s.db.rev();
    let mut original = selected();
    original.version = 1;
    let body = serde_json::to_string(&original).expect("encode");
    secrets
        .set(SetSecret {
            name: "PICKED_PATH".into(),
            value: "today.md".into(),
        })
        .await
        .expect("store");
    let change =
        s.db.write_checked(move |tx| save(tx, rev, original, body))
            .await
            .expect("transaction");
    assert!(matches!(change, Err(Refused::Changed)));
    assert!(matches!(
        s.save_bundle(selected(), &secrets, plain).await,
        Err(Fail::Domain(AgentsError::InvalidInput))
    ));
    assert!(
        s.bundles(&secrets, plain)
            .await
            .expect("headers")
            .items
            .is_empty()
    );
    let mut log = selected();
    log.sources[0].kind = crate::task_info::ContextKind::Log;
    log.sources[0].root = None;
    secrets
        .set(SetSecret {
            name: "PICKED_HASH".into(),
            value: log.sources[0].revision.clone(),
        })
        .await
        .expect("stored fingerprint");
    s.save_bundle(log, &secrets, plain)
        .await
        .expect("log name can be masked");
    let data = s.bundle(get(ID), &secrets, plain).await.expect("log");
    assert_eq!(data.sources[0].target, MASK);
    assert_eq!(data.sources[0].revision, "unknown");
}

#[tokio::test]
async fn a_damaged_record_can_be_removed_without_opening_it_or_a_missing_project() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    s.save_bundle(selected(), &secrets, plain)
        .await
        .expect("save");
    s.db.write(|tx| tx.execute("DELETE FROM projects_projects WHERE id='p'", []))
        .await
        .expect("project removed");
    let saved = s
        .bundle(get(ID), &secrets, plain)
        .await
        .expect("recover selection");
    assert!(matches!(
        s.save_bundle(saved, &secrets, plain).await,
        Err(Fail::Domain(AgentsError::ProjectNotFound { .. }))
    ));
    s.db.write(|tx| tx.execute("UPDATE agents_bundles SET body='unreadable record'", []))
        .await
        .expect("damaged");
    assert!(s.bundle(get(ID), &secrets, plain).await.is_err());
    let header = s
        .bundles(&secrets, plain)
        .await
        .expect("list damaged")
        .items
        .remove(0);
    s.delete_bundle(DeleteBundle {
        id: header.id,
        version: header.version,
    })
    .await
    .expect("can remove");
}

#[tokio::test]
async fn bundle_limits_apply_to_the_whole_before_any_write() {
    let (f, secrets) = fixture().await;
    let s = &f.svc;
    let mut value = selected();
    value.recipe = None;
    let mut piece = value.sources[0].clone();
    value.sources = vec![piece.clone(); 21];
    assert!(s.save_bundle(value.clone(), &secrets, plain).await.is_err());
    piece.excerpt = "x".repeat(65537);
    value.sources = vec![piece.clone()];
    assert!(s.save_bundle(value.clone(), &secrets, plain).await.is_err());
    piece.excerpt.pop();
    value.sources = vec![piece; 5];
    assert!(s.save_bundle(value.clone(), &secrets, plain).await.is_err());
    value.sources.pop();
    assert_eq!(
        s.save_bundle(value, &secrets, plain)
            .await
            .expect("at limit")
            .count,
        4
    );
}

fn link(id: &str, origin: &str) -> TaskLink {
    TaskLink {
        id: id.into(),
        origin: origin.into(),
        kind: TaskLinkKind::Side,
    }
}

#[tokio::test]
async fn links_are_idempotent_and_notify_both_ends_without_reparenting_or_cycles() {
    let f = Fixture::new();
    for id in ["a", "b", "c"] {
        f.chat(id, AgentState::Idle).await;
    }
    let s = &f.svc;
    let mut events = s.hub.subscribe("agents.changed");
    let done = s.link_task(link("b", "a")).await.expect("link");
    let mut ids = Vec::new();
    for _ in 0..2 {
        let Some(HubMessage::Event { rev, payload }) = events.recv().await else {
            panic!("event")
        };
        assert_eq!(done.rev, rev.to_string());
        ids.push(
            serde_json::from_str::<serde_json::Value>(&payload).expect("event")["id"]
                .as_str()
                .expect("id")
                .to_owned(),
        );
    }
    ids.sort();
    assert_eq!(ids, ["a", "b"]);
    s.link_task(link("b", "a")).await.expect("same");
    s.link_task(link("c", "b")).await.expect("second");
    let mut changed = link("b", "a");
    changed.kind = TaskLinkKind::Handover;
    for denied in [
        link("a", "a"),
        link("a", "c"),
        link("b", "c"),
        link("a", "missing"),
        changed,
    ] {
        assert!(s.link_task(denied).await.is_err());
    }
    let links = s.task_links(get("b")).await.expect("both");
    assert_eq!(links.origin, Some(link("b", "a")));
    assert_eq!(links.children, [link("c", "b")]);
    s.db.write(|tx| {
        let task = crate::store::get(tx, "b")?.expect("middle task");
        crate::store::delete(tx, "b", &task, 100)
    })
    .await
    .expect("cascade");
    assert!(s.task_links(get("a")).await.expect("a").children.is_empty());
    assert!(s.task_links(get("c")).await.expect("c").origin.is_none());
}
