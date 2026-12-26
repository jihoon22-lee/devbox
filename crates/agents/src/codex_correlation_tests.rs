//! The launch's own notify selects a thread, but a primary rollout must verify its current turn.
use super::*;

impl Fixture {
    pub(super) async fn notify_from(&self, launch: &str, thread: &str, turn: &str) -> Result<Done> {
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
    let answer = f
        .svc
        .delete_history(crate::DeleteHistory {
            ids,
            confirmed_cleanup: vec![],
        })
        .await;
    assert_eq!(answer.expect("deleted").deleted, [id]);
    let found = f.svc.refresh_binding(&task, false).await;
    assert!(found.is_err(), "{found:?}");
    assert_eq!(
        f.svc.launch_binding("a").await.expect("owned fixture"),
        binding
    );
    assert_eq!(f.svc.get("a").await.expect("owned fixture"), task);
}

/// What the app server of Codex 0.180.0 writes of a thread, also after its terminal program went on
/// with it: `source` is `vscode` and nobody says who began it.
pub(super) fn chat_rollout(f: &Fixture, id: &str, cwd: &str) -> PathBuf {
    let path = f.sessions.join(format!("rollout-{id}.jsonl"));
    let lines = [
        serde_json::json!({"type":"session_meta","payload":{
            "id":id,"timestamp":"2026-10-12T00:00:00Z","cwd":cwd,"originator":"devbox","source":"vscode"}}),
        serde_json::json!({"type":"event_msg","timestamp":"2026-10-13T00:00:02Z",
            "payload":{"type":"task_started","turn_id":"one"}}),
        serde_json::json!({"type":"event_msg","timestamp":"2026-10-13T00:00:03Z","payload":{
            "type":"token_count","info":{"total_token_usage":{"input_tokens":9,"output_tokens":3}}}}),
    ];
    let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&path, lines).expect("owned fixture");
    path
}

#[tokio::test]
async fn a_codex_thread_of_the_chat_is_followed() {
    let f = Fixture::new().await;
    let known = |from_chat| Binding {
        launch_id: Some("live".into()),
        resumed_session: true,
        thread_id: Some("talk".into()),
        from_chat,
        ..Binding::new(at("2026-10-13T00:00:00Z"))
    };
    let usage = async || {
        let read = f.svc.usage("a").await;
        read.expect("owned fixture").tokens
    };
    // The same record is nobody's for a task that began in the terminal, and one of another
    // folder is not this task's either.
    for (from_chat, cwd) in [(false, f.workdir.as_str()), (true, "/owned/elsewhere")] {
        f.seed(known(from_chat)).await;
        chat_rollout(&f, "talk", cwd);
        let task = f.svc.get("a").await.expect("owned fixture");
        assert!(f.svc.refresh_binding(&task, false).await.is_err());
        f.notify_from("live", "talk", "one")
            .await
            .expect_err("no record of this task");
        assert!(f.svc.resume_thread(&task).await.is_err());
        assert_eq!(usage().await, None);
        assert_eq!(
            f.svc.launch_binding("a").await.expect("owned fixture"),
            known(from_chat)
        );
    }
    f.seed(known(true)).await;
    f.svc
        .db
        .write(|tx| {
            let mut task = crate::store::get(tx, "a")?.expect("task");
            task.was_chat = true;
            crate::store::put(tx, &task)?;
            let record = crate::past_tests::had("codex", "talk").expect("record");
            crate::past_tests::insert_chat(tx, "a", record)
        })
        .await
        .expect("moved");
    let path = chat_rollout(&f, "talk", &f.workdir);
    let task = f.svc.get("a").await.expect("owned fixture");
    assert_eq!(f.svc.resume_thread(&task).await.expect("found"), "talk");
    f.svc
        .refresh_binding(&task, false)
        .await
        .expect("owned fixture");
    let binding = f.svc.launch_binding("a").await.expect("owned fixture");
    assert!(binding.matches("talk", "one") && binding.from_chat);
    assert_eq!(binding.rollout.as_ref(), Some(&path));
    assert!(!binding.resumed_session);
    f.notify_from("live", "talk", "one")
        .await
        .expect("owned fixture");
    assert_eq!(f.state().await, AgentState::Idle);
    let tokens = usage().await.expect("usage");
    assert_eq!((tokens.input, tokens.output), (9, 3));

    // A new conversation in the terminal needs a primary CLI record.
    f.rollout(
        "second",
        "user",
        "2026-10-13T00:00:04Z",
        "two",
        "2026-10-13T00:00:05Z",
    );
    f.notify_from("live", "second", "two")
        .await
        .expect("owned fixture");
    let second = f.svc.launch_binding("a").await.expect("owned fixture");
    assert!(second.matches("second", "two") && !second.from_chat);
    let task = f.svc.get("a").await.expect("owned fixture");
    assert_eq!(task.session_id.as_deref(), Some("second"));

    // Only this task's own chat can come back with an app-server record.
    chat_rollout(&f, "another", &f.workdir);
    f.notify_from("live", "another", "one")
        .await
        .expect_err("another chat");
    f.next_turn(&path, "three", "2026-10-13T00:00:06Z");
    f.notify_from("live", "talk", "three")
        .await
        .expect("back in the original chat");
    let back = f.svc.launch_binding("a").await.expect("binding");
    assert!(back.matches("talk", "three") && back.from_chat);
    let task = f.svc.get("a").await.expect("task");
    assert_eq!(task.session_id.as_deref(), Some("talk"));
    assert_eq!(f.svc.resume_thread(&task).await.expect("found"), "talk");
    assert_eq!(usage().await, Some(tokens));
}

#[tokio::test]
async fn a_clock_rollback_past_launch_requires_a_start_appended_after_the_send() {
    let f = Fixture::new().await;
    let launch = at("2026-10-13T00:00:00Z");
    let path = f.rollout(
        "primary",
        "user",
        "2026-10-12T22:00:00Z",
        "old",
        "2026-10-12T23:00:00Z",
    );
    let mut binding = Binding::new(launch);
    binding.launch_id = Some("live".into());
    binding.thread_id = Some("primary".into());
    binding.rollout = Some(path.clone());
    f.seed(binding.clone()).await;
    let mut task = f.svc.get("a").await.expect("task");
    let before = f
        .svc
        .codex_before_send(&task, &binding, Default::default())
        .await;
    binding.codex_send = Some(before.reserve("sent".into()));
    task.follow_ups.push(FollowUp {
        at_ms: now_ms(),
        text: "owned".into(),
        instruction_id: Some("sent".into()),
        delivery: Some(InstructionDelivery::Delivered),
    });
    binding.settle_codex_send(
        &mut task,
        "sent",
        Some(InstructionDelivery::Delivered),
        true,
        now_ms(),
    );
    f.svc
        .db
        .write(move |tx| {
            store::put_binding(tx, "a", &binding)?;
            store::put(tx, &task)
        })
        .await
        .expect("sent");
    f.notify_from("live", "primary", "old")
        .await
        .expect_err("pre-launch");
    assert_eq!(f.state().await, AgentState::Running);
    f.next_turn(&path, "new", "2026-10-12T23:00:01Z");
    f.notify_from("live", "primary", "new")
        .await
        .expect("verified append");
    assert_eq!(f.state().await, AgentState::Idle);
    assert!(
        f.svc
            .launch_binding("a")
            .await
            .expect("bound")
            .matches("primary", "new")
    );
}
