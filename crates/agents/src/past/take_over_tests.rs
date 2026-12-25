//! The last look at a past conversation: in the write that stores the task which goes on with it.

use super::{Carried, PastReason, last_user};
use crate::{
    chat::{model::ChatRecord, test_fixture::Fixture},
    model::{AgentTask, AgentsError},
    past_tests::{had, moved, put, talk},
};

/// Tasks in one folder that is there.
struct Place {
    f: Fixture,
    folder: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        Self {
            f: Fixture::new(),
            folder: tempfile::tempdir().expect("work folder"),
        }
    }

    async fn put(&self, task: AgentTask, record: Option<ChatRecord>) {
        let real = self.folder.path().canonicalize().expect("real path");
        let task = AgentTask {
            profile: "synth".into(),
            workdir: real.display().to_string(),
            worktree_path: None,
            ..task
        };
        put(&self.f, task, record).await;
    }

    async fn look(&self, id: &str) -> Carried {
        let svc = &self.f.svc;
        let task = svc.get(id).await.expect("a past task");
        let carried = svc.look(&task).await.expect("a look").carried;
        carried.unwrap_or_else(|reason| panic!("{id}: {reason:?}"))
    }

    async fn take_over(&self, carried: Carried) -> Result<bool, AgentsError> {
        let written = self.f.svc.db.write(move |tx| carried.take_over(tx)).await;
        written.expect("owned write").0
    }
}

#[tokio::test]
async fn one_that_left_the_terminal_meanwhile_is_not_taken_over() {
    let place = Place::new();
    place.put(talk("a", Some(1)), had("synthetic", "one")).await;
    let carried = place.look("a").await;
    // Closed since then, and nobody has looked whether its program still runs.
    let late = moved("late", Some(2), "one");
    place.put(late, had("synthetic", "one")).await;
    let refused = place.take_over(carried).await.expect_err("refused");
    let AgentsError::PastUnavailable { reason } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, PastReason::Running);
    // Seen by the look, it is in nobody's way.
    let carried = place.look("a").await;
    assert!(place.take_over(carried).await.expect("taken over"));
}

#[tokio::test]
async fn a_second_try_waits_for_what_the_terminal_left() {
    let place = Place::new();
    place
        .put(moved("a", Some(1), "one"), had("synthetic", "one"))
        .await;
    let waits = |from_terminal| {
        had("synthetic", "one").map(|record| ChatRecord {
            from_terminal,
            ..record
        })
    };
    // Ended before its tool could open the conversation.
    place.put(talk("b", Some(2)), waits(true)).await;
    let last = place.f.svc.db.read(|tx| last_user(tx, "synthetic", "one"));
    assert_eq!(
        last.await.expect("read").map(|task| task.id).as_deref(),
        Some("b")
    );
    for id in ["a", "b"] {
        let carried = place.look(id).await;
        assert!(place.take_over(carried).await.expect("taken over"), "{id}");
    }
    // A tool has had it open here since.
    place.put(talk("c", Some(3)), waits(false)).await;
    let carried = place.look("c").await;
    assert!(!place.take_over(carried).await.expect("taken over"));
}

/// `/clear` in the terminal begins a conversation that has no record until it is told something.
#[tokio::test]
async fn one_that_was_never_used_there_gives_way_to_the_one_before() {
    let place = Place::new();
    let (before, after) = (
        "019b1c2d-0000-7000-8000-000000000001",
        "019b1c2d-0000-7000-8000-000000000002",
    );
    let folder = place.folder.path().canonicalize().expect("real path");
    let task = AgentTask {
        profile: "claude".into(),
        workdir: folder.display().to_string(),
        worktree_path: None,
        ..moved("a", Some(1), after)
    };
    put(&place.f, task.clone(), had("claude", before)).await;
    let records = place.f.svc.paths.home.join(".claude/projects/work");
    std::fs::create_dir_all(&records).expect("owned folder");
    let look = async || place.f.svc.look(&task).await.expect("a look").carried;
    assert_eq!(look().await.err(), Some(PastReason::RecordGone));

    let record = |id: &str| records.join(format!("{id}.jsonl"));
    std::fs::write(record(before), "").expect("owned file");
    let carried = look().await.expect("the one it moved there with");
    assert_eq!(carried.conversation.id, before);
    // The program had it open there too, and what it left may still have it.
    assert!(place.take_over(carried).await.expect("taken over"));

    std::fs::write(record(after), "").expect("owned file");
    let carried = look().await.expect("the last one");
    assert_eq!(carried.conversation.id, after);
}
