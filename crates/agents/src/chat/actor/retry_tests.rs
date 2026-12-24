//! What an actor does when the store does not answer.

use super::{super::test_fixture::Fixture, Actor};
use crate::state::AgentState;

#[tokio::test]
async fn a_conversation_that_is_not_read_is_looked_at_again() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let held = f
        .svc
        .db
        .write(|tx| tx.execute_batch("ALTER TABLE agents_chats RENAME TO held"));
    held.await.expect("owned write");
    let mut actor = Actor::new(f.svc.clone(), "a".into());
    actor.arrive(None).await;
    assert!(actor.watch.is_some());
}
