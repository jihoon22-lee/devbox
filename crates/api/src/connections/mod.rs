//! Outbound application-only clients. A configured address is never a discovery starting point
//! for other services. Each delivery has a durable, unique local key before any remote write.
mod a2a;
mod agui;
mod delivery;
mod json;
mod mask;
mod model;
mod registry;
mod store;
#[cfg(test)]
mod tests;
mod transport;

use devbox_core::{Db, Hub};
use devbox_protocol::{Done, Exporter, Fail, Internal, method, topic};
use devbox_secrets::SecretsService;
pub(crate) use json::{parse_json, parse_mcp_json};
pub use model::*;
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;
use transport::{Transport, validated};
use ts_rs::TS;

const MAX_SNAPSHOT: usize = 512 * 1024;
const MAX_ACTIVE: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ListConnections {
    pub after: Option<String>,
}

method!(pub ConnectionsList = "connections.list", query, ListConnections => ConnectionList, ConnectionError);
method!(pub ConnectionsSave = "connections.save", mutation(always), SaveConnection => AgentConnection, ConnectionError);
method!(pub ConnectionsRemove = "connections.remove", mutation(always), ConnectionKey => Done, ConnectionError);
method!(pub ConnectionsProbe = "connections.probe", mutation(always), ConnectionKey => AgentConnection, ConnectionError);
method!(pub ConnectionsHistory = "connections.history", query, ConnectionHistory => ExternalHistory, ConnectionError);
method!(pub ConnectionsTask = "connections.task", query, ExternalKey => ExternalTask, ConnectionError);
method!(pub ConnectionsRemote = "connections.remote", query, ConnectionRead => RemotePage, ConnectionError);
method!(pub ConnectionsFetch = "connections.fetch", mutation(always), ExternalFetch => ExternalTask, ConnectionError);
method!(pub ConnectionsPreview = "connections.preview", query, ConnectionIntent => ConnectionPreview, ConnectionError);
method!(pub ConnectionsSend = "connections.send", mutation(always), ConnectionCommit => ExternalTask, ConnectionError);
method!(pub ConnectionsCancel = "connections.cancel", mutation(always), ConnectionCommit => ExternalTask, ConnectionError);
method!(pub ConnectionsReplay = "connections.replay", query, ReplayTurn => AgUiReplay, ConnectionError);
topic!(pub ConnectionsChangedTopic = "connections.changed", ConnectionChange);

pub(crate) fn export<X: Exporter>(x: &mut X) {
    x.method::<ConnectionsList>();
    x.method::<ConnectionsSave>();
    x.method::<ConnectionsRemove>();
    x.method::<ConnectionsProbe>();
    x.method::<ConnectionsHistory>();
    x.method::<ConnectionsTask>();
    x.method::<ConnectionsRemote>();
    x.method::<ConnectionsFetch>();
    x.method::<ConnectionsPreview>();
    x.method::<ConnectionsSend>();
    x.method::<ConnectionsCancel>();
    x.method::<ConnectionsReplay>();
    x.topic::<ConnectionsChangedTopic>();
}
type R<T> = Result<T, Fail<ConnectionError>>;
type Write<T> = rusqlite::Result<Result<T, ExternalFault>>;
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn local_id(id: &str) -> Result<(), ExternalFault> {
    if uuid::Uuid::parse_str(id).is_ok_and(|uuid| !uuid.is_nil() && uuid.to_string() == id) {
        Ok(())
    } else {
        Err(ExternalFault::Invalid)
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id.trim() == id
        && !matches!(id, "." | "..")
        && !id.contains(['/', '\\', '?', '#', '%'])
        && !id.chars().any(char::is_control)
}

struct Held {
    link: String,
    exclusive: bool,
    cancel: CancellationToken,
}
type Slots = Arc<Mutex<HashMap<String, Held>>>;
struct Flight {
    key: String,
    cancel: CancellationToken,
    slots: Slots,
}
impl Drop for Flight {
    fn drop(&mut self) {
        if let Ok(mut slots) = self.slots.lock() {
            slots.remove(&self.key);
        }
    }
}

pub struct Connections {
    db: Db,
    hub: Arc<Hub>,
    secrets: Arc<SecretsService>,
    mask: mask::Scrub,
    slots: Slots,
}

impl Connections {
    pub async fn replay(&self, events: Vec<ExternalEvent>) -> R<AgUiReplay> {
        let filter = self.filter().await?;
        filter
            .work(move |f| {
                let data = f.snapshot(ExternalSnapshot {
                    events,
                    ..Default::default()
                })?;
                let thread_id = uuid::Uuid::new_v4().to_string();
                let run_id = uuid::Uuid::new_v4().to_string();
                let events = agui::replay(&thread_id, &run_id, &data.events)?;
                Ok(AgUiReplay {
                    thread_id,
                    run_id,
                    events,
                })
            })
            .await
            .map_err(Into::into)
    }

    pub fn new(db: Db, hub: Arc<Hub>, secrets: Arc<SecretsService>, mask: mask::Scrub) -> Self {
        Self {
            db,
            hub,
            secrets,
            mask,
            slots: Default::default(),
        }
    }

    // Registry edits exclude in-flight work only on this connection. No network I/O
    // under a mutex and no queue that can spring into action after a later approval.
    fn hold(&self, link: &str, nonce: Option<&str>, exclusive: bool) -> R<Flight> {
        local_id(link)?;
        let mut slots = self.slots.lock().map_err(|_| ExternalFault::Unavailable)?;
        let key = nonce
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if slots.contains_key(&key)
            || slots.len() >= MAX_ACTIVE
            || slots
                .values()
                .any(|h| h.link == link && (exclusive || h.exclusive))
        {
            return Err(ExternalFault::Busy.into());
        }
        let cancel = CancellationToken::new();
        slots.insert(
            key.clone(),
            Held {
                link: link.into(),
                exclusive,
                cancel: cancel.clone(),
            },
        );
        Ok(Flight {
            key,
            cancel,
            slots: self.slots.clone(),
        })
    }

    async fn change<T: Send + 'static>(
        &self,
        connection: String,
        task: Option<String>,
        durable: bool,
        f: impl FnOnce(&Transaction<'_>) -> Write<T> + Send + 'static,
    ) -> R<(T, u64)> {
        let hub = self.hub.clone();
        let result = self
            .db
            .write_checked_with_durability(durable, f, move |_, rev| {
                hub.publish::<ConnectionsChangedTopic>(
                    rev,
                    &ConnectionChange {
                        connection,
                        task,
                        rev: rev.to_string(),
                    },
                );
            })
            .await
            .internal("persist external task")?;
        result.map_err(Into::into)
    }

    pub async fn recover(&self) -> R<()> {
        // Also reconcile a writer whose caller disappeared after COMMIT in this daemon.
        // The partial index tracks only live or interrupted dispatches, never historic payloads.
        let interrupted = self
            .db
            .read(store::interrupted)
            .await
            .internal("read external receipts")?;
        for (id, key) in interrupted {
            if self.live(&id, &key)? {
                continue;
            }
            self.change(id.clone(), Some(key.clone()), true, move |tx| {
                if let Some(mut task) = store::read_task(tx, &id, &key)?
                    && task.header.delivery == ExternalDelivery::Pending
                {
                    store::recover(&mut task);
                    store::update(tx, &task)?;
                }
                Ok(Ok(()))
            })
            .await?;
        }
        Ok(())
    }
}
