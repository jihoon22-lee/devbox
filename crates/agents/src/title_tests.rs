use super::*;
use crate::{SetAgentTitle, TitleExpect};

fn rename(id: &str, title: &str, expect: &str) -> SetAgentTitle {
    SetAgentTitle {
        id: id.into(),
        title: title.into(),
        expect: TitleExpect {
            title: expect.into(),
        },
    }
}

async fn seed(f: &Fixture, state: &'static str) {
    let project = f.project.clone();
    f.svc
        .db
        .write(move |tx| {
            let task: AgentTask = serde_json::from_value(serde_json::json!({
                "id":"seeded","projectId":project,"title":"Before","profile":"fixture",
                "baseBranch":"main","branch":null,"worktreePath":null,"location":"project",
                "workdir":"/owned/fixture","sessionId":null,"terminalId":null,"state":state,
                "reason":null,"attention":null,"port":20000,"prompt":"","followUps":[],
                "tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,"updatedMs":7,
                "closedMs":null
            }))
            .expect("task");
            crate::store::put(tx, &task)
        })
        .await
        .expect("seed owned row");
}

#[tokio::test]
async fn a_rename_survives_preparation() {
    let f = Fixture::new().await;
    // Preparation takes this lock to publish its terminal, so it cannot finish before the rename.
    let hold = f.svc.actions.lock().await;
    let created = f.svc.create(f.request()).await.expect("reserve");
    let renamed = f
        .svc
        .set_title(rename(&created.id, "Renamed", &created.title))
        .await
        .expect("rename while preparing");
    assert_eq!(renamed.state, AgentState::Preparing);
    assert!(renamed.terminal_id.is_none());
    drop(hold);
    f.drain().await;
    let task = f.svc.get(&created.id).await.expect("task");
    assert_eq!(task.title, "Renamed");
    assert!(
        task.terminal_id.is_some(),
        "preparation wrote after the rename"
    );
    assert_eq!(task.branch, created.branch);
    assert_eq!(task.workdir, created.workdir);
}

#[tokio::test]
async fn a_stale_rename_answers_the_current_title() {
    let f = Fixture::new().await;
    seed(&f, "idle").await;
    f.svc
        .set_title(rename("seeded", "First", "Before"))
        .await
        .expect("first rename");
    let refused = f.svc.set_title(rename("seeded", "Second", "Before")).await;
    assert!(
        matches!(&refused, Err(Fail::Domain(AgentsError::TitleChanged { title })) if title == "First"),
        "{refused:?}"
    );
    assert_eq!(f.svc.get("seeded").await.expect("task").title, "First");
}

#[tokio::test]
async fn a_closed_task_can_be_renamed() {
    let f = Fixture::new().await;
    seed(&f, "closed").await;
    let task = f
        .svc
        .set_title(rename("seeded", "  After  ", "Before"))
        .await
        .expect("closed rename");
    assert_eq!(task.title, "After");
    assert_eq!(task.state, AgentState::Closed);
    // A rename is not activity: lists keep their order and conversation recovery its check.
    assert_eq!(task.updated_ms, 7);
    assert_eq!(f.svc.get("seeded").await.expect("task").title, "After");
}

#[tokio::test]
async fn a_title_with_control_characters_is_refused() {
    let f = Fixture::new().await;
    seed(&f, "idle").await;
    let refused = f.svc.set_title(rename("seeded", "a\u{7}b", "Before")).await;
    assert!(
        matches!(&refused, Err(Fail::Domain(AgentsError::TitleInvalid))),
        "{refused:?}"
    );
    assert_eq!(f.svc.get("seeded").await.expect("task").title, "Before");
}
