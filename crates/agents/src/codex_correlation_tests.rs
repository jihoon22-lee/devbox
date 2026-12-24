//! The launch's own notify selects a thread, but a primary rollout must verify its current turn.
use super::*;

impl Fixture {
    async fn notify_from(&self, launch: &str, thread: &str, turn: &str) -> Result<Done> {
        self.svc
            .event(AgentEventParams {
                agent_id: "a".into(),
                launch_id: Some(launch.into()),
                source: HookSource::Codex,
                payload: serde_json::json!({
                    "type":"agent-turn-complete","thread-id":thread,"turn-id":turn,
                    "cwd":self.workdir,"last-assistant-message":"done",
                })
                .to_string(),
                code: None,
            })
            .await
    }
}

#[tokio::test]
async fn an_inline_task_waits_for_its_launch_before_binding_to_a_shared_checkout() {
    let f = Fixture::new().await;
    let mut binding = Binding::new(at("2026-10-13T00:00:00Z"));
    binding.launch_id = Some("live".into());
    f.seed(binding.clone()).await;
    f.rollout(
        "other",
        "user",
        "2026-10-13T00:00:01Z",
        "foreign",
        "2026-10-13T00:00:02Z",
    );
    let task = f.svc.get("a").await.expect("owned fixture");
    assert!(f.svc.refresh_binding(&task, false).await.is_err());
    f.notify_from("old", "other", "foreign")
        .await
        .expect("owned fixture");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        binding
    );
    assert_eq!(f.svc.get("a").await.expect("owned fixture"), task);
    f.rollout(
        "mine",
        "user",
        "2026-10-13T00:00:02Z",
        "own",
        "2026-10-13T00:00:03Z",
    );
    f.notify_from("live", "mine", "stale")
        .await
        .expect("owned fixture");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        binding
    );
    f.notify_from("live", "mine", "own")
        .await
        .expect("owned fixture");
    assert!(
        f.svc
            .launch_binding("a")
            .await
            .expect("owned fixture")
            .matches("mine", "own")
    );
    assert_eq!(f.state().await, AgentState::Idle);
}

#[tokio::test]
async fn an_in_pane_thread_change_requires_a_newer_verified_primary_turn() {
    let f = Fixture::new().await;
    let mut binding = Binding::new(at("2026-10-13T00:00:00Z"));
    binding.launch_id = Some("live".into());
    binding.resumed_session = true;
    binding.thread_id = Some("first".into());
    f.seed(binding).await;
    f.rollout(
        "first",
        "user",
        "2026-10-13T00:00:01Z",
        "one",
        "2026-10-13T00:00:02Z",
    );
    f.notify_from("live", "first", "one")
        .await
        .expect("owned fixture");
    let first = f.svc.launch_binding("a").await.expect("owned fixture");
    assert!(!first.resumed_session);
    f.rollout(
        "title",
        "title",
        "2026-10-13T00:00:01Z",
        "aux",
        "2026-10-13T00:00:03Z",
    );
    assert!(f.notify_from("live", "title", "aux").await.is_err());
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        first
    );
    // A conversation resumed from inside the pane was created earlier than this launch.
    f.rollout(
        "second",
        "user",
        "2026-10-12T00:00:00Z",
        "two",
        "2026-10-13T00:00:04Z",
    );
    f.notify_from("live", "second", "two")
        .await
        .expect("owned fixture");
    let second = f.svc.launch_binding("a").await.expect("owned fixture");
    assert!(second.matches("second", "two"));
    assert_eq!(
        f.svc
            .get("a")
            .await
            .expect("owned fixture")
            .session_id
            .as_deref(),
        Some("second")
    );
    f.notify_from("live", "first", "one")
        .await
        .expect("owned fixture");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        second
    );
    let mut late_poll = first;
    late_poll.turn_started_ms = Some(at("2026-10-13T00:00:05Z"));
    f.svc
        .save_binding("a", late_poll, false)
        .await
        .expect("owned fixture");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        second
    );
    assert_eq!(
        f.svc
            .resume_thread(&f.svc.get("a").await.expect("owned fixture"))
            .await
            .expect("owned fixture"),
        "second"
    );
}

#[tokio::test]
async fn recovery_can_still_discover_the_only_thread_in_a_dedicated_worktree() {
    let f = Fixture::new().await;
    let mut binding = Binding::new(at("2026-10-13T00:00:00Z"));
    binding.launch_id = Some("live".into());
    f.seed(binding).await;
    f.svc
        .update("a", |task| {
            task.worktree_path = Some(task.workdir.clone());
            task.location = crate::model::TaskLocation::Worktree;
            true
        })
        .await
        .expect("dedicated task");
    f.rollout(
        "mine",
        "user",
        "2026-10-13T00:00:02Z",
        "one",
        "2026-10-13T00:00:03Z",
    );
    let task = f.svc.get("a").await.expect("task");
    assert_eq!(
        f.svc.resume_thread(&task).await.expect("verified thread"),
        "mine"
    );
}

/// Someone started a tool in the work folder of another task, and deleted its record later. The
/// conversation of that tool is still on the disk.
#[tokio::test]
async fn a_deleted_neighbour_does_not_give_away_its_conversation() {
    let f = Fixture::new().await;
    let mut binding = Binding::new(at("2026-10-13T00:00:00Z"));
    binding.launch_id = Some("live".into());
    f.seed(binding.clone()).await;
    f.svc
        .update("a", |task| {
            task.worktree_path = Some(task.workdir.clone());
            task.location = TaskLocation::Worktree;
            true
        })
        .await
        .expect("owned fixture");
    let task = f.svc.get("a").await.expect("owned fixture");
    let mut neighbour = task.clone();
    neighbour.id = crate::create::new_id();
    neighbour.location = TaskLocation::Directory;
    neighbour.worktree_path = None;
    neighbour.state = AgentState::Closed;
    neighbour.closed_ms = Some(at("2026-10-13T00:00:03Z"));
    let id = neighbour.id.clone();
    f.svc
        .db
        .write(move |tx| store::put(tx, &neighbour))
        .await
        .expect("owned fixture");
    f.rollout(
        "neighbour",
        "user",
        "2026-10-13T00:00:01Z",
        "foreign",
        "2026-10-13T00:00:02Z",
    );
    assert!(f.svc.refresh_binding(&task, false).await.is_err());

    let ids = vec![id.clone()];
    let answer = f.svc.delete_history(crate::DeleteHistory { ids }).await;
    assert_eq!(answer.expect("deleted").deleted, [id]);
    let found = f.svc.refresh_binding(&task, false).await;
    assert!(found.is_err(), "{found:?}");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        binding
    );
    assert_eq!(f.svc.get("a").await.expect("owned fixture"), task);
}
