use super::*;
use crate::{MIGRATIONS, ProjectsService};
use devbox_core::{Db, Hub, HubMessage};
use devbox_protocol::Fail;
use serde_json::json;
use std::{path::Path, sync::Arc};

const ID: &str = "ca71c8b8-5622-40ba-8eec-7374c9079370";
const ONE: &str = "e4383f44-ac09-430a-a550-b2d1cfb00459";
const TWO: &str = "03915ab4-6029-40bd-8db1-7e895df96402";
const THREE: &str = "26a57a0b-99a3-4177-9a77-dd8911534071";

fn service(root: &Path) -> ProjectsService {
    let db = Db::open(
        &root.join("fixture.db"),
        &root.join("b"),
        "test",
        MIGRATIONS,
    )
    .expect("open");
    ProjectsService::new(db, Arc::new(Hub::new()), root.into(), vec![])
}

async fn setup(root: &Path) -> ProjectsService {
    let s = service(root);
    s.db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO projects_projects(id,name,path,added_ms) VALUES
            ('p','P','/owned/p',1),('q','Q','/owned/q',1),('r','R','/owned/r',1);",
        )
    })
    .await
    .expect("projects");
    s
}

fn draft() -> WorkspaceDraft {
    serde_json::from_value(json!({
        "id":ID,"expect":0,"name":"API 변경",
        "plan":[{"text":"호출부 검사","done":false}],
        "members":[
            {"projectId":"p","role":"서버","baseBranch":"main","profile":"codex","mode":"chat","task":null},
            {"projectId":"q","role":"앱","baseBranch":"main","profile":"other","mode":"cli","task":null},
            {"projectId":"r","role":"문서","baseBranch":"main","profile":"codex","mode":"chat","task":null}
        ]
    })).expect("workspace draft")
}

#[tokio::test]
async fn a_partial_prepare_survives_restart_and_only_the_failed_member_can_retry() {
    let owned = tempfile::tempdir().expect("owned");
    let s = setup(owned.path()).await;
    let ws = s.workspace_save(draft()).await.expect("save");
    let claimed = s
        .workspace_claim(
            ID,
            ws.version,
            vec![
                ("p".into(), ONE.into()),
                ("q".into(), TWO.into()),
                ("r".into(), THREE.into()),
            ],
        )
        .await
        .expect("claim");
    assert!(
        claimed
            .members
            .iter()
            .all(|m| m.issue == Some(WorkspaceIssue::Unconfirmed))
    );
    let first = s
        .workspace_record(ID, "p", ONE, Some("new-task".into()), None)
        .await
        .expect("created");
    assert_eq!(first.version, claimed.version + 1);
    let second = s
        .workspace_record(ID, "q", TWO, None, Some(WorkspaceIssue::Rejected))
        .await
        .expect("failed");
    drop(s);
    let s = service(owned.path());
    let (ws, _) = s.workspace(ID).await.expect("restore");
    assert_eq!(ws.version, second.version);
    assert_eq!(ws.members[0].task.as_deref(), Some("new-task"));
    assert_eq!(ws.members[1].issue, Some(WorkspaceIssue::Rejected));
    assert_eq!(ws.members[2].request.as_deref(), Some(THREE));
    let next = uuid::Uuid::new_v4().to_string();
    for project in ["p", "r"] {
        assert!(
            s.workspace_claim(ID, ws.version, vec![(project.into(), next.clone())])
                .await
                .is_err()
        );
    }
    let retry = s
        .workspace_claim(ID, ws.version, vec![("q".into(), next.clone())])
        .await
        .expect("retry");
    assert_eq!(retry.members[1].request.as_ref(), Some(&next));
    assert!(
        s.workspace_record(ID, "q", TWO, Some("late".into()), None)
            .await
            .is_err()
    );
    assert_eq!(
        s.workspace(ID).await.expect("unchanged").0.version,
        retry.version
    );
}

fn edit(ws: &Workspace) -> WorkspaceDraft {
    let mut dto = draft();
    dto.expect = ws.version;
    for (target, source) in dto.members.iter_mut().zip(&ws.members) {
        target.task.clone_from(&source.task);
    }
    dto
}

#[tokio::test]
async fn versions_and_change_notifications_follow_only_committed_transactions() {
    let owned = tempfile::tempdir().expect("owned");
    let s = setup(owned.path()).await;
    let mut events = s.hub.subscribe("workspaces.changed");
    let before = s.workspaces().await.expect("empty");
    assert!(before.items.is_empty());
    let ws = s.workspace_save(draft()).await.expect("new");
    let head = s.workspaces().await.expect("headers");
    assert_eq!(ws.version, 1);
    assert_eq!(head.items[0].count, 3);
    assert_ne!(head.rev, before.rev);
    let mut update = edit(&ws);
    update.name = "이름 변경".into();
    update.plan[0].done = true;
    update.members.swap(0, 1);
    let saved = s.workspace_save(update.clone()).await.expect("edit");
    let (stored, edit_rev) = s.workspace(ID).await.expect("round trip");
    assert_eq!(stored, saved);
    assert_eq!(saved.members[0].project_id, "q");
    assert!(stored.plan[0].done);
    assert!(matches!(
        s.workspace_save(update).await,
        Err(Fail::Domain(WorkspaceError::Changed))
    ));
    assert!(matches!(
        s.workspace_remove(WorkspaceDelete {
            id: ID.into(),
            expect: ws.version
        })
        .await,
        Err(Fail::Domain(WorkspaceError::Changed))
    ));
    assert_eq!(s.workspaces().await.expect("unchanged").rev, edit_rev);
    let removed = s
        .workspace_remove(WorkspaceDelete {
            id: ID.into(),
            expect: saved.version,
        })
        .await
        .expect("remove");
    for (version, expected_rev) in [(1, head.rev), (2, edit_rev), (3, removed.rev)] {
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
            .await
            .expect("event deadline");
        let Some(HubMessage::Event { rev, payload }) = event else {
            panic!("expected change")
        };
        let published: WorkspaceChanged = serde_json::from_str(&payload).expect("payload");
        assert_eq!(
            published,
            WorkspaceChanged {
                id: ID.into(),
                version,
                rev: expected_rev
            }
        );
        assert_eq!(published.rev, rev.to_string());
    }
    assert!(s.workspaces().await.expect("removed").items.is_empty());
    assert!(matches!(
        s.workspace(ID).await,
        Err(Fail::Domain(WorkspaceError::NotFound))
    ));
    assert!(s.get("p").await.expect("project").is_some());
}

#[tokio::test]
async fn claim_is_atomic_and_only_matching_pending_receipts_can_be_completed() {
    let owned = tempfile::tempdir().expect("owned");
    let s = setup(owned.path()).await;
    let saved = s.workspace_save(draft()).await.expect("save");
    let before = s.workspace(ID).await.expect("before");
    for claims in [
        vec![],
        vec![("p".into(), ONE.into()), ("missing".into(), TWO.into())],
        vec![("p".into(), ONE.into()), ("p".into(), TWO.into())],
        vec![("p".into(), ONE.into()), ("q".into(), ONE.into())],
        vec![("p".into(), "invalid".into())],
        vec![("p".into(), ONE.into()); 5],
    ] {
        assert!(s.workspace_claim(ID, saved.version, claims).await.is_err());
    }
    assert_eq!(s.workspace(ID).await.expect("unchanged"), before);
    let pending = s
        .workspace_claim(ID, saved.version, vec![("p".into(), ONE.into())])
        .await
        .expect("claim");
    assert!(
        s.workspace_claim(ID, saved.version, vec![("q".into(), TWO.into())])
            .await
            .is_err()
    );
    assert!(
        s.workspace_record(ID, "p", TWO, Some("wrong".into()), None)
            .await
            .is_err()
    );
    assert!(s.workspace_record(ID, "p", ONE, None, None).await.is_err());
    assert_eq!(s.workspace(ID).await.expect("pending").0, pending);
    let result = s
        .workspace_record(
            ID,
            "p",
            ONE,
            Some("task".into()),
            Some(WorkspaceIssue::Failed),
        )
        .await
        .expect("failed task");
    assert_eq!(result.members[0].request.as_deref(), Some(ONE));
    assert!(
        s.workspace_record(ID, "p", ONE, None, Some(WorkspaceIssue::Rejected))
            .await
            .is_err()
    );
    assert!(
        s.workspace_claim(ID, result.version, vec![("p".into(), TWO.into())])
            .await
            .is_err()
    );
    let mut changed = edit(&result);
    changed.members[0].role = "서버 수정".into();
    let renamed = s.workspace_save(changed).await.expect("edit role");
    assert_eq!(renamed.members[0].issue, Some(WorkspaceIssue::Failed));
    assert_eq!(renamed.members[0].request.as_deref(), Some(ONE));
    let mut detached = edit(&renamed);
    detached.members[0].task = None;
    let cleared = s.workspace_save(detached).await.expect("explicit detach");
    assert!(cleared.members[0].issue.is_none() && cleared.members[0].request.is_none());
}

#[tokio::test]
async fn an_unconfirmed_member_cannot_be_reconfigured_to_replay_an_unknown_start() {
    let owned = tempfile::tempdir().expect("owned");
    let s = setup(owned.path()).await;
    let saved = s.workspace_save(draft()).await.expect("save");
    let pending = s
        .workspace_claim(ID, saved.version, vec![("p".into(), ONE.into())])
        .await
        .expect("claim");
    let mut updated = edit(&pending);
    updated.members[0].role = "문서".into();
    let updated = s.workspace_save(updated).await.expect("role");
    assert_eq!(updated.members[0].request.as_deref(), Some(ONE));
    let mut invalid = edit(&updated);
    invalid.members[0].profile = "other".into();
    assert!(s.workspace_save(invalid).await.is_err());
    let mut manual = edit(&updated);
    manual.members[0].task = Some("confirmed-manually".into());
    let attached = s
        .workspace_save(manual)
        .await
        .expect("approved manual association");
    let member = &attached.members[0];
    assert_eq!(member.task.as_deref(), Some("confirmed-manually"));
    assert!(member.request.is_none() && member.issue.is_none());
    assert!(
        s.workspace_record(ID, "p", ONE, Some("late".into()), None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn errors_do_not_attach_hidden_receipts_or_unregistered_projects() {
    let owned = tempfile::tempdir().expect("owned");
    let s = setup(owned.path()).await;
    let lock = s.workspace_lock().expect("lock");
    assert!(matches!(
        s.workspace_lock(),
        Err(Fail::Domain(WorkspaceError::Busy))
    ));
    drop(lock);
    drop(s.workspace_lock().expect("released"));
    for key in ["request", "issue", "permission", "setup"] {
        let mut changed = serde_json::to_value(draft()).expect("draft");
        changed["members"][0][key] = json!("hidden");
        assert!(serde_json::from_value::<WorkspaceDraft>(changed).is_err());
    }
    let mut missing = serde_json::to_value(draft()).expect("draft");
    missing["members"][0]
        .as_object_mut()
        .expect("member")
        .remove("task");
    assert!(serde_json::from_value::<WorkspaceDraft>(missing).is_err());
    let mut invalid = draft();
    invalid.members[0].project_id = "not-registered".into();
    assert!(matches!(
        s.workspace_save(invalid).await,
        Err(Fail::Domain(WorkspaceError::UnsafeMember))
    ));
    let mut duplicate = draft();
    duplicate.members[0].project_id = "q".into();
    assert!(s.workspace_save(duplicate).await.is_err());
    let mut no_members = draft();
    no_members.members.clear();
    assert!(s.workspace_save(no_members).await.is_err());
    let cases: [fn(&mut WorkspaceDraft); 9] = [
        |d| d.name = "가".repeat(43),
        |d| d.members[0].role = "a".repeat(129),
        |d| d.members[0].project_id = "a".repeat(257),
        |d| d.members[0].profile = "a".repeat(257),
        |d| d.members[0].base_branch = "a".repeat(257),
        |d| d.members[0].task = Some("a".repeat(129)),
        |d| d.plan[0].text = "a".repeat(1025),
        |d| d.plan = vec![d.plan[0].clone(); 33],
        |d| d.members = vec![d.members[0].clone(); 13],
    ];
    for mutate in cases {
        let mut invalid = draft();
        mutate(&mut invalid);
        assert!(matches!(
            s.workspace_save(invalid).await,
            Err(Fail::Domain(WorkspaceError::Limit))
        ));
    }
    assert!(s.workspaces().await.expect("unchanged").items.is_empty());
}

#[tokio::test]
async fn projects_v3_upgrade_and_removing_a_membership_never_delete_project_data() {
    let owned = tempfile::tempdir().expect("owned");
    let root = owned.path();
    let path = root.join("project");
    std::fs::create_dir(&path).expect("project");
    let file = path.join("kept");
    std::fs::write(&file, "still here").expect("file");
    let db = Db::open(
        &root.join("fixture.db"),
        &root.join("b"),
        "1.1.1",
        &MIGRATIONS[..3],
    )
    .expect("v3");
    db.write(move |tx| {
        tx.execute(
            "INSERT INTO projects_projects(id,name,path,favorite,added_ms,activity_aliases)
            VALUES('p','Project',?1,1,2,'Alias')",
            [path.to_str().expect("path")],
        )?;
        tx.execute(
            "INSERT INTO projects_command_trust VALUES('p',?1,'trusted',1,3)",
            [path.to_str().expect("path")],
        )?;
        Ok(())
    })
    .await
    .expect("v3 rows");
    drop(db);
    let s = service(root);
    assert!(
        s.workspaces()
            .await
            .expect("migrated list")
            .items
            .is_empty()
    );
    let mut one = draft();
    one.members.truncate(1);
    one.members[0].task = Some("kept-task".into());
    let saved = s.workspace_save(one.clone()).await.expect("workspace");
    s.workspace_remove(WorkspaceDelete {
        id: ID.into(),
        expect: saved.version,
    })
    .await
    .expect("remove");
    assert!(
        s.get("p")
            .await
            .expect("project")
            .expect("present")
            .favorite
    );
    assert!(s.db.read(|tx|tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects_projects p JOIN projects_command_trust t ON t.project_id=p.id
          WHERE p.id='p' AND p.activity_aliases='Alias' AND t.digest='trusted')",[],|r|r.get::<_,bool>(0)
    )).await.expect("metadata"));
    one.id = ONE.into();
    one.members[0].task = None;
    let created = s.workspace_save(one.clone()).await.expect("workspace");
    s.workspace_claim(ONE, created.version, vec![("p".into(), TWO.into())])
        .await
        .expect("claim before disconnect");
    let current = s
        .workspace_record(
            ONE,
            "p",
            TWO,
            Some("kept-task".into()),
            Some(WorkspaceIssue::Failed),
        )
        .await
        .expect("receipt");
    s.remove(crate::RemoveProject { id: "p".into() })
        .await
        .expect("disconnect");
    assert_eq!(s.workspace(ONE).await.expect("membership").0, current);
    one.expect = current.version;
    one.name = "renamed".into();
    one.plan[0].done = true;
    one.members[0].task = current.members[0].task.clone();
    one.members[0].role = "new role".into();
    let renamed = s
        .workspace_save(one.clone())
        .await
        .expect("retain missing project");
    assert_eq!(renamed.name, one.name);
    assert!(renamed.plan[0].done);
    let preserved = &renamed.members[0];
    assert_eq!(preserved.role, "new role");
    assert_eq!(preserved.task.as_deref(), Some("kept-task"));
    assert_eq!(preserved.request.as_deref(), Some(TWO));
    assert_eq!(preserved.issue, Some(WorkspaceIssue::Failed));
    one.expect = renamed.version;
    let mut replacement = one.clone();
    replacement.members[0].task = Some("replacement".into());
    assert!(matches!(
        s.workspace_save(replacement).await,
        Err(Fail::Domain(WorkspaceError::UnsafeMember))
    ));
    one.members[0].base_branch = "other".into();
    assert!(matches!(
        s.workspace_save(one).await,
        Err(Fail::Domain(WorkspaceError::UnsafeMember))
    ));
    assert!(matches!(
        s.workspace_claim(ONE, renamed.version, vec![("p".into(), THREE.into())])
            .await,
        Err(Fail::Domain(WorkspaceError::UnsafeMember))
    ));
    assert_eq!(s.workspace(ONE).await.expect("intact").0, renamed);
    assert_eq!(
        std::fs::read_to_string(&file).expect("retained"),
        "still here"
    );
}
