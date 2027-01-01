use super::*;
use crate::{
    model::{Attention, FollowUp, Tokens},
    state::{AgentState, CloseHow},
};
fn task(id: &str) -> AgentTask {
    AgentTask {
        id: id.into(),
        project_id: Some("p".into()),
        title: "Title".into(),
        profile: "claude".into(),
        base_branch: Some("main".into()),
        branch: Some("agent/fix".into()),
        worktree_path: Some("/tmp/owned".into()),
        workdir: "/tmp/owned".into(),
        session_id: Some("session".into()),
        terminal_id: Some("terminal".into()),
        tool_exited: false,
        state: AgentState::Waiting,
        reason: Some("reason".into()),
        attention: Some(Attention {
            request: None,
            previous_idle: None,
            seq: None,
            kind: "input".into(),
            message: "질문".into(),
            at_ms: 1,
        }),
        port: 3000,
        prompt: "prompt".into(),
        follow_ups: vec![FollowUp {
            at_ms: 2,
            text: "next".into(),
            instruction_id: None,
            delivery: None,
        }],
        tokens: Some(Tokens {
            input: 1,
            output: 2,
            cache_read: 3,
            reported_cost_nano_usd: None,
            cache_write: 4,
        }),
        pr_url: Some("https://example.test/pr".into()),
        closed_how: None,
        created_ms: 1,
        updated_ms: 2,
        closed_ms: None,
        closed_commits: None,
        closed_head_oid: None,
        closed_merge_oid: None,
        cleanup_error: None,
        tokens_truncated: false,
        activity_seq: 0,
        starting_since_ms: None,
        first_instruction: None,
        mode: crate::model::AgentMode::Cli,
        chat: None,
        continues: None,
        delegated_by: None,
        was_chat: false,
        imported: false,
        location: crate::model::TaskLocation::Worktree,
    }
}
#[test]
fn idle_cursor_wraps_after_removed_rows_and_defers_insertions_until_the_next_round() {
    let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
    let tx = db.transaction().expect("transaction");
    tx.execute_batch(MIGRATION_1).expect("task table");
    tx.execute_batch(MIGRATION_5).expect("chat tables");
    tx.execute_batch(include_str!("../agents_9.sql"))
        .expect("task facts");
    let add = |id| {
        let mut row = task(id);
        row.state = AgentState::Idle;
        put(&tx, &row).expect("owned idle");
    };
    for id in ["a", "b", "c"] {
        add(id);
    }
    let sample = |cursor: IdleCursor| {
        let (next, task) = cursor.next(&tx).expect("query").expect("one idle");
        (next, task.id)
    };
    let (one, first) = sample(IdleCursor::default());
    assert_eq!(first, "a");
    add("d");
    tx.execute("DELETE FROM agents_tasks WHERE id IN ('a','c')", [])
        .expect("remove old rows");
    let (two, next) = sample(one);
    assert_eq!(next, "b");
    add("e");
    let (three, wrapped) = sample(two);
    assert_eq!(
        wrapped, "b",
        "new arrivals must not extend an existing round"
    );
    assert_eq!(sample(three).1, "d");
}

#[test]
fn an_unreadable_task_is_named_without_its_text() {
    let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
    let tx = db.transaction().expect("transaction");
    tx.execute_batch(MIGRATION_1).expect("task table");
    tx.execute_batch(MIGRATION_5).expect("chat tables");
    tx.execute_batch(include_str!("../agents_9.sql"))
        .expect("task facts");
    put(&tx, &task("broken-one")).expect("put");
    tx.execute(
        "UPDATE agents_tasks SET body=json_set(body,'$.port','PRIVATE-text')",
        [],
    )
    .expect("another shape");
    // Watchers must still see other tasks. Direct reads identify the unreadable one.
    put(&tx, &task("readable")).expect("put");
    for watched in [open_tasks(&tx), active_watch_tasks(&tx)] {
        let tasks = watched.expect("watchers skip unreadable tasks");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "readable");
    }
    let errors = [
        get(&tx, "broken-one").expect_err("get"),
        list(&tx, 0).expect_err("list"),
    ];
    for error in errors {
        let said = format!("{error} {error:?}");
        assert!(!said.contains("PRIVATE-text"), "{said}");
        assert!(
            said.contains("body") && said.contains("broken-one"),
            "{said}"
        );
    }
}

#[test]
fn migration_roundtrip_upsert_columns_and_closed_boundary() {
    let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
    let tx = db.transaction().expect("transaction");
    tx.execute_batch(MIGRATION_1).expect("migration");
    tx.execute_batch(MIGRATION_5).expect("chat tables");
    tx.execute_batch(include_str!("../agents_9.sql"))
        .expect("task facts");
    let indexes: i64 = tx.query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('agents_tasks_project','agents_tasks_state')",[],|r|r.get(0)).expect("indexes");
    assert_eq!(indexes, 2);
    let mut original = task("live");
    put(&tx, &original).expect("put");
    assert_eq!(
        serde_json::to_string(&get(&tx, "live").expect("get").expect("exists")).expect("json"),
        serde_json::to_string(&original).expect("json")
    );
    original.project_id = Some("other".into());
    original.state = AgentState::Idle;
    original.updated_ms = 20;
    put(&tx, &original).expect("upsert");
    let columns: (String, String, i64) = tx
        .query_row(
            "SELECT project_id,state,updated_ms FROM agents_tasks WHERE id='live'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("columns");
    assert_eq!(columns, ("other".into(), "idle".into(), 20));
    for (id, time) in [("before", 9), ("boundary", 10), ("after", 11)] {
        let mut closed = task(id);
        closed.state = AgentState::Closed;
        closed.closed_ms = Some(time);
        closed.closed_how = Some(CloseHow::Merged);
        closed.updated_ms = 30;
        put(&tx, &closed).expect("closed");
    }
    let ids: Vec<_> = list(&tx, 10)
        .expect("list")
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, ["after", "boundary", "live"]);
    let open_ids: Vec<_> = open_tasks(&tx)
        .expect("open_tasks")
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(open_ids, ["live"]);
    assert!(get(&tx, "absent").expect("missing").is_none());
    tx.execute("UPDATE agents_tasks SET body='broken' WHERE id='live'", [])
        .expect("corrupt owned row");
    assert!(matches!(
        get(&tx, "live"),
        Err(rusqlite::Error::FromSqlConversionFailure(..))
    ));
}
