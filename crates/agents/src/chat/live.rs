//! Text that is not stored yet. The actor writes it here and `agents.timeline` reads it.

use devbox_harness::model::ChatItemBody;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// The pieces of one conversation by position, each with its number.
pub type LiveCopy = BTreeMap<u64, Vec<(u32, String)>>;

#[cfg(test)]
type Gate = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[derive(Default)]
pub struct LiveTexts {
    chats: Mutex<HashMap<String, LiveCopy>>,
    #[cfg(test)]
    after_copy: Mutex<Option<Gate>>,
}

impl LiveTexts {
    fn chats(&self) -> std::sync::MutexGuard<'_, HashMap<String, LiveCopy>> {
        // Each change is one call on the map, so a panic elsewhere leaves it whole.
        self.chats
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn push(&self, id: &str, position: u64, part: u32, text: &str) {
        self.chats()
            .entry(id.to_owned())
            .or_default()
            .entry(position)
            .or_default()
            .push((part, text.to_owned()));
    }

    /// Drops the pieces of a row up to `part`, once a commit holds them.
    pub fn saved(&self, id: &str, position: u64, part: u32) {
        let mut chats = self.chats();
        let Some(chat) = chats.get_mut(id) else {
            return;
        };
        if let Some(pieces) = chat.get_mut(&position) {
            pieces.retain(|(number, _)| *number > part);
            if pieces.is_empty() {
                chat.remove(&position);
            }
        }
        if chat.is_empty() {
            chats.remove(id);
        }
    }

    /// Taken before the rows are read: what is saved in between is then in one of the two.
    pub fn copy(&self, id: &str) -> LiveCopy {
        self.chats().get(id).cloned().unwrap_or_default()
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

/// Adds streamed text to a body within its limits. `false` for a kind without text.
pub fn append(body: &mut ChatItemBody, more: &str) -> bool {
    // The adapters never stream into a preparation, so the common model leaves it out.
    if let ChatItemBody::Preparation { output, .. } = body {
        output.text.push_str(more);
        body.bound();
        return true;
    }
    body.append(more)
}
