//! Text that is not stored yet. The actor writes it here and `agents.timeline` reads it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use uuid::Uuid;

/// The pieces of one conversation by position, each with its number.
pub type LiveCopy = BTreeMap<u64, Vec<(u32, String)>>;

#[cfg(test)]
type Gate = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

struct Cache {
    texts: HashMap<String, LiveCopy>,
    daemon: Uuid,
    replayed: HashMap<String, Uuid>,
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            texts: HashMap::new(),
            daemon: Uuid::new_v4(),
            replayed: HashMap::new(),
        }
    }
}
#[derive(Default)]
pub struct LiveTexts {
    chats: Mutex<Cache>,
    #[cfg(test)]
    after_copy: Mutex<Option<Gate>>,
}

impl LiveTexts {
    fn chats(&self) -> std::sync::MutexGuard<'_, Cache> {
        // Each change is one call on the map, so a panic elsewhere leaves it whole.
        self.chats
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn push(&self, id: &str, position: u64, part: u32, text: &str) -> Uuid {
        let mut cache = self.chats();
        cache
            .texts
            .entry(id.to_owned())
            .or_default()
            .entry(position)
            .or_default()
            .push((part, text.to_owned()));
        cache.replayed.get(id).copied().unwrap_or(cache.daemon)
    }

    /// Drops every piece of a conversation, before a connection replays it: the replayed records
    /// are numbered again, and a held piece with the same number would win over them.
    pub fn clear(&self, id: &str) {
        let mut cache = self.chats();
        cache.texts.remove(id);
        // A replay may reuse numbers even within one daemon lifetime. Bound
        // old identities by occasionally invalidating every older cursor.
        if cache.replayed.len() >= 1024 {
            cache.replayed.clear();
            cache.daemon = Uuid::new_v4();
        }
        cache.replayed.insert(id.into(), Uuid::new_v4());
    }

    /// Drops the pieces of a row up to `part`, once a commit holds them.
    pub fn saved(&self, id: &str, position: u64, part: u32) {
        let mut chats = self.chats();
        let Some(chat) = chats.texts.get_mut(id) else {
            return;
        };
        if let Some(pieces) = chat.get_mut(&position) {
            pieces.retain(|(number, _)| *number > part);
            if pieces.is_empty() {
                chat.remove(&position);
            }
        }
        if chat.is_empty() {
            chats.texts.remove(id);
        }
    }

    /// Taken before the rows are read: what is saved in between is then in one of the two.
    pub fn copy(&self, id: &str) -> (Uuid, LiveCopy) {
        let cache = self.chats();
        let epoch = cache.replayed.get(id).copied().unwrap_or(cache.daemon);
        (epoch, cache.texts.get(id).cloned().unwrap_or_default())
    }

    /// A copy and a later database snapshot only belong together if the
    /// actor hasn't started replaying that conversation between them.
    pub(super) fn current(&self, id: &str, epoch: Uuid) -> bool {
        let cache = self.chats();
        cache.replayed.get(id).copied().unwrap_or(cache.daemon) == epoch
    }

    /// Holds the next reading between the copy and the rows.
    #[cfg(test)]
    pub(crate) fn pause_after_copy(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, copied) = tokio::sync::oneshot::channel();
        let (resume, resumed) = tokio::sync::oneshot::channel();
        *self.after_copy.lock().expect("gate") = Some((reached, resumed));
        (copied, resume)
    }

    #[cfg(test)]
    pub(super) async fn copied(&self) {
        let gate = self.after_copy.lock().expect("gate").take();
        if let Some((reached, resumed)) = gate {
            let _ = reached.send(());
            let _ = resumed.await;
        }
    }
}
