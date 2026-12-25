use super::delete_tests::{delete, git, project, stored};
use super::test_fixture::*;
use super::*;
use crate::{
    AgentsError, GetAgent,
    create::new_id,
    service::now_ms,
    store,
    tracker::{Binding, Resources},
};
use devbox_protocol::Fail;
use serde_json::{from_value, json};

#[test]
fn manual_retention_must_be_explicit() {
    assert!(from_value::<SetKeep>(json!({"days":30})).is_err());
    assert!(from_value::<SetKeep>(json!({"days":30,"count":1})).is_err());
}

#[tokio::test]
async fn an_extension_in_one_window_cannot_shorten_another_windows_choice() {
    let f = service().await;
    let set = async |request| {
        f.svc
            .set_history_keep(from_value(request).expect("policy"))
            .await
    };
    set(json!({"days":30,"expect":null,"count":0}))
        .await
        .expect("first choice");
    let a = f
        .svc
        .history_keep(GetKeep::default())
        .await
        .expect("A reads");
    set(json!({"days":null,"expect":30}))
        .await
        .expect("B changes");
    for days in [Some(90), Some(30), Some(180), None] {
        let result = set(json!({"days":days,"expect":a.days})).await;
        assert!(
            matches!(result, Err(Fail::Domain(AgentsError::StateChanged { .. }))),
            "{result:?}"
        );
    }
    assert_eq!(
        f.svc
            .history_keep(GetKeep::default())
            .await
            .expect("A reads again")
            .days,
        None
    );
}

#[tokio::test]
async fn a_skipped_task_that_can_now_go_needs_a_new_count() {
    let f = service().await;
    let work = f.svc.paths.home.join("work");
    std::fs::create_dir(&work).expect("work");
    let mut task = terminal(&new_id(), "owned", now_ms() - 31 * DAY_MS);
    task.worktree_path = Some(work.to_string_lossy().into_owned());
    task.branch = None;
    stored(&f, task).await;
    let preview = f
        .svc
        .history_keep(GetKeep { days: Some(30) })
        .await
        .expect("count");
    assert_eq!((preview.count, preview.skipped), (0, 1));
    std::fs::remove_dir(work).expect("cleaned up");
    let set = async |count: u32| {
        let request = json!({"days":30,"expect":null,"count":count});
        f.svc
            .set_history_keep(from_value(request).expect("policy"))
            .await
            .expect("answer")
    };
    let again = set(preview.count).await;
    assert_eq!(
        again,
        HistoryKeep {
            days: None,
            count: 1,
            skipped: 0
        }
    );
    assert_eq!(
        f.svc
            .history_keep(GetKeep::default())
            .await
            .expect("unchanged")
            .days,
        None
    );
    assert_eq!(set(again.count).await.days, Some(30));
}

#[tokio::test]
async fn the_daily_rule_confirms_a_count_even_when_the_records_change() {
    let f = service().await;
    let old = || {
        let mut task = terminal(&new_id(), "old", now_ms() - 31 * DAY_MS);
        task.branch = None;
        task.worktree_path = None;
        task
    };
    let first = stored(&f, old()).await;
    let preview = f
        .svc
        .history_keep(GetKeep { days: Some(30) })
        .await
        .expect("count");
    assert_eq!(preview.count, 1);
    let missing = from_value(json!({"days":30,"expect":null})).expect("policy");
    assert!(matches!(
        f.svc.set_history_keep(missing).await,
        Err(Fail::Domain(AgentsError::InvalidInput))
    ));
    delete(&f, &[&first]).await;
    stored(&f, old()).await;
    let request = json!({"days":30,"expect":null,"count":preview.count});
    let answer = f
        .svc
        .set_history_keep(from_value(request).expect("choice"))
        .await
        .expect("answer");
    assert_eq!(
        answer,
        HistoryKeep {
            days: Some(30),
            count: 1,
            skipped: 0
        }
    );
}

#[tokio::test]
async fn an_unannounced_cleanup_keeps_the_task_until_confirmed() {
    let f = service().await;
    let (project, repo) = project(&f, "repo").await;
    let work = crate::plan::worktree_dir(&repo, "owned").expect("folder");
    let mut task = terminal(&new_id(), "owned", now_ms());
    task.project_id = Some(project);
    task.workdir = work.to_string_lossy().into_owned();
    task.worktree_path = Some(task.workdir.clone());
    task.branch = Some("agent/owned".into());
    let id = stored(&f, task).await;
    let get = GetAgent { id: id.clone() };
    assert!(
        !f.svc
            .past(get.clone())
            .await
            .expect("before")
            .leaves
            .cleanup
    );
    let guard = f.svc.actions.lock().await;
    let pending = async { delete(&f, &[&id]).await };
    tokio::pin!(pending);
    assert!(futures::poll!(&mut pending).is_pending());
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "agent/owned",
            work.to_str().expect("path"),
        ],
    );
    let key = id.clone();
    f.svc
        .db
        .write(move |tx| {
            let mut binding = Binding::new(0);
            binding.resources = Resources::Owned;
            store::put_binding(tx, &key, &binding)
        })
        .await
        .expect("owned");
    drop(guard);
    let answer = pending.await;
    assert!(answer.deleted.is_empty(), "{answer:?}");
    assert_eq!(
        serde_json::to_value(answer.kept).expect("kept"),
        json!([{"id":id,"reason":"cleanupUnconfirmed"}])
    );
    assert!(f.svc.past(get).await.expect("after").leaves.cleanup);
    let request = json!({"ids":[id],"confirmedCleanup":[id]});
    let answer = f
        .svc
        .delete_history(from_value(request).expect("confirmed"))
        .await
        .expect("delete");
    assert_eq!(answer.deleted, std::slice::from_ref(&id));
    assert!(work.is_dir());
}
