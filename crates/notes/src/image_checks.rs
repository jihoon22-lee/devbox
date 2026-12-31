//! An unchanged reading view can ask about its pictures without sending the
//! Markdown again. Never keep a body, a rendered page or any image data here.
use crate::render::ImageResult;
use crate::{CheckNoteImages, ImageCheck, NotesService, R};
use devbox_protocol::stream::ChannelGeneration;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[cfg(test)]
mod tests;

const MAX_CHECKS: usize = 32;
const MAX_SOURCES: usize = 32;
const MAX_PATH_BYTES: usize = 4096;
const LIFETIME_MS: u64 = 600_000;
type Fingerprint = [u8; 32];

pub(crate) struct Inputs {
    owner: Option<ChannelGeneration>,
    epoch: u64,
    vault: Fingerprint,
    path: String,
    sources: Vec<String>,
}

struct Entry {
    token: String,
    expires: u64,
    inputs: Inputs,
    fingerprint: Fingerprint,
}

#[derive(Default)]
pub(crate) struct Checks {
    epoch: u64,
    entries: VecDeque<Arc<Entry>>,
}

impl Checks {
    pub(crate) fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.entries.clear();
    }

    fn prune(&mut self, now: u64) {
        self.entries.retain(|entry| {
            now < entry.expires
                && entry
                    .inputs
                    .owner
                    .as_ref()
                    .is_none_or(ChannelGeneration::active)
        });
    }

    fn find(
        &mut self,
        p: &CheckNoteImages,
        owner: &Option<ChannelGeneration>,
        now: u64,
    ) -> Option<Arc<Entry>> {
        self.prune(now);
        self.entries
            .iter()
            .find(|entry| {
                entry.token == p.token
                    && entry.inputs.path == p.path
                    && &entry.inputs.owner == owner
            })
            .cloned()
    }
}

impl Inputs {
    // Compare the actual inlined bytes and media type, even for a same-size
    // replacement with the original inode and mtime. A refusal needs a full read.
    pub(crate) fn fingerprint(&self, images: &HashMap<String, ImageResult>) -> Option<Fingerprint> {
        let mut hash = Sha256::new();
        for source in &self.sources {
            let ImageResult::Inlined(uri) = images.get(source)? else {
                return None;
            };
            hash.update(uri.len().to_le_bytes());
            hash.update(uri.as_bytes());
        }
        Some(hash.finalize().into())
    }
}

impl NotesService {
    fn vault_stamp(&self) -> Fingerprint {
        Sha256::digest(devbox_documents::vault_identity(&self.s.settings.vault)).into()
    }

    /// Only the reader's bounded set of distinct destinations, in parser order.
    pub(crate) fn image_inputs(
        &self,
        path: &str,
        sources: &[String],
        owner: Option<ChannelGeneration>,
    ) -> Option<Inputs> {
        if sources.is_empty()
            || sources.len() > MAX_SOURCES
            || path.len() + sources.iter().map(String::len).sum::<usize>() > MAX_PATH_BYTES
            || sources
                .iter()
                .any(|s| s.contains([':', '?', '#', '\\']) || s.starts_with('/'))
        {
            return None;
        }
        let epoch = self.s.image_checks.lock().expect("pictures").epoch;
        Some(Inputs {
            epoch,
            vault: self.vault_stamp(),
            owner,
            path: path.to_owned(),
            sources: sources.to_vec(),
        })
    }

    pub(crate) fn remember_images(
        &self,
        inputs: Inputs,
        fingerprint: Fingerprint,
    ) -> Option<String> {
        if inputs.vault != self.vault_stamp() || inputs.owner.as_ref().is_some_and(|c| !c.active())
        {
            return None;
        }
        let now = (self.s.clock)();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut checks = self.s.image_checks.lock().expect("pictures");
        if inputs.epoch != checks.epoch {
            return None;
        }
        checks.prune(now);
        if checks.entries.len() == MAX_CHECKS {
            checks.entries.pop_front();
        }
        checks.entries.push_back(Arc::new(Entry {
            expires: now.saturating_add(LIFETIME_MS),
            token: token.clone(),
            inputs,
            fingerprint,
        }));
        Some(token)
    }

    pub async fn images_current(
        &self,
        p: CheckNoteImages,
        owner: Option<ChannelGeneration>,
    ) -> R<ImageCheck> {
        let stale = ImageCheck { current: false };
        if p.token.len() != 32 || !crate::vault::valid_note_path(&p.path) {
            return Ok(stale);
        }
        let find = || {
            self.s
                .image_checks
                .lock()
                .expect("pictures")
                .find(&p, &owner, (self.s.clock)())
        };
        let Some(entry) = find() else {
            return Ok(stale);
        };
        if entry.inputs.vault != self.vault_stamp() {
            return Ok(stale);
        }
        // Never hold the cache lock across file reads or CPU work. Use the
        // original loader, including vault scope, path and image limits.
        let images = self
            .load_images(Some(&p.path), entry.inputs.sources.clone())
            .await;
        let snapshot = entry.clone();
        let matches = tokio::task::spawn_blocking(move || {
            snapshot.inputs.fingerprint(&images) == Some(snapshot.fingerprint)
        })
        .await
        .unwrap_or(false);
        Ok(ImageCheck {
            current: matches
                && entry.inputs.vault == self.vault_stamp()
                && find().is_some_and(|present| Arc::ptr_eq(&present, &entry)),
        })
    }
}
