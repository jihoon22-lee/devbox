//! A dispatch worker itself is ephemeral. A lost channel, a dropped future
//! or a storage error releases the in-memory entry, never the durable receipt.
use super::*;
use std::{collections::HashSet, sync::Mutex as SyncMutex};

#[derive(Default)]
pub(super) struct Flights(SyncMutex<HashSet<Uuid>>);

pub(super) struct Flight {
    owner: Arc<Services>,
    request: Uuid,
}

impl Flights {
    fn with<T>(&self, op: impl FnOnce(&mut HashSet<Uuid>) -> T) -> T {
        let mut locked = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        op(&mut locked)
    }
    pub(super) fn contains(&self, row: &WorkflowProgress) -> bool {
        row.request_id
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok())
            .is_some_and(|id| self.with(|ids| ids.contains(&id)))
    }
}

impl Flight {
    pub(super) fn start(s: &Arc<Services>, request: Uuid) -> R<Self> {
        if !s.workflows.flights.with(|ids| ids.insert(request)) {
            return Err(WorkflowError::Busy.into());
        }
        Ok(Self {
            owner: s.clone(),
            request,
        })
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.owner
            .workflows
            .flights
            .with(|ids| ids.remove(&self.request));
        self.owner.workflows.wake.notify_one();
    }
}
