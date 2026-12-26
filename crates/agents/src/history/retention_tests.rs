use super::*;

#[tokio::test]
async fn daily_rechecks_resources_while_holding_the_action_lock() {
    let f = Fixture::new();
    let now = now_ms();
    let (here, repo) = project(&f, "repo").await;
    let path = f.svc.paths.home.join("back");
    stored(&f, worktree(now - 60 * DAY, &here, "agent/one", &path)).await;
    stored(
        &f,
        worktree(
            now - 60 * DAY,
            &here,
            "agent/two",
            &path.with_extension("gone"),
        ),
    )
    .await;
    assert_eq!(choose(&f, Some(30)).await.count, 2);
    let held = f.svc.actions.lock().await;
    let svc = f.svc.clone();
    let run = tokio::spawn(async move { svc.hourly(now).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    fs::create_dir(path).expect("restored");
    git(&repo, &["branch", "agent/two"]);
    drop(held);
    soon(run).await.expect("run").expect("hourly");
    assert_eq!(left(&f).await.len(), 2);
}

#[tokio::test]
async fn mismatched_ids_never_name_a_different_history() {
    let f = service().await;
    let now = now_ms();
    let damaged = stored(&f, old(now - 60 * DAY)).await;
    let other = stored(&f, old(now - DAY)).await;
    let (key, wrong) = (damaged.clone(), other.clone());
    f.svc
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE agents_tasks SET body=json_set(body,'$.id',?1) WHERE id=?2",
                [wrong, key],
            )
        })
        .await
        .expect("damage");
    let page = f.svc.history(words("")).await.expect("page");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, other);
    assert_eq!(choose(&f, Some(30)).await.count, 0);
    hourly(&f, now).await;
    assert!(f.svc.delete_one(&damaged, true).await.is_err());
    assert_eq!(left(&f).await, sorted(&[&damaged, &other]));
}

#[tokio::test]
async fn a_jump_before_the_first_check_loses_nothing() {
    let f = Fixture::new();
    let now = now_ms();
    let young = stored(&f, old(now - DAY)).await;
    assert_eq!(choose(&f, Some(30)).await.count, 0);
    hourly(&f, now + 365 * DAY).await;
    hourly(&f, now + HOUR).await;
    assert_eq!(left(&f).await, [young]);
}

#[tokio::test]
async fn preview_does_not_count_a_live_terminal() {
    let f = Fixture::new();
    let task = AgentTask {
        id: "a".into(),
        was_chat: true,
        ..old(now_ms() - 60 * DAY)
    };
    stored(&f, task).await;
    let program = crate::past_tests::live_program(&f).await;
    assert_eq!(keep(&f, Some(30)).await, kept(None, 0, 1));
    drop(program);
    assert_eq!(keep(&f, Some(30)).await, kept(None, 1, 0));
}
