//! Bind user confirmation to the worktree, refs, Git index and submodule state.
#[cfg(test)]
use super::probe;
use super::{Ignored, LIMITS, field, hash, metadata_stamp};
use crate::{
    model::*,
    service::{AgentsService, Result},
};
use devbox_protocol::{Fail, Internal};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
/// Git's path listings are read as bytes, up to this many.
const MAX_LISTING: usize = 64 * 1024 * 1024;
/// A discard's hash, made before it took the lifecycle lock.
pub(crate) struct DiscardSnapshot {
    dir: PathBuf,
    head: String,
    /// The base branch's commit the user confirmed the discard against.
    base: String,
    index: [u8; 32],
    fingerprint: String,
    pub(crate) stamp: String,
    /// Three-state submodule check result, part of the confirmed fingerprint.
    submodules: SubmoduleState,
}
impl DiscardSnapshot {
    /// Bind a successful teardown to the exact output, launch, approved commands and
    /// refs. This is only a receipt, never an authorization to remove anything.
    pub(crate) fn receipt(&self, task: &AgentTask, commands: &[String], stamp: &str) -> [u8; 32] {
        let mut key = Sha256::new();
        field(&mut key, task.id.as_bytes());
        // The launch: a conversation has no terminal but counts its launches.
        let generation = task.chat.as_ref().map(|chat| chat.generation.to_string());
        let launch = generation.as_ref().or(task.terminal_id.as_ref());
        field(
            &mut key,
            launch.map(String::as_str).unwrap_or_default().as_bytes(),
        );
        field(&mut key, self.dir.as_os_str().as_encoded_bytes());
        field(&mut key, self.head.as_bytes());
        field(&mut key, self.base.as_bytes());
        field(&mut key, &self.index);
        field(&mut key, stamp.as_bytes());
        for command in commands {
            field(&mut key, command.as_bytes());
        }
        key.finalize().into()
    }
}
/// Whether the discard's forced removal would also take initialized submodules, and with them
/// their store under `.git/worktrees/<name>/modules`, unpushed commits included. Without an answer
/// (a Git failure), returns `SubmoduleState::Unknown` so the store is still kept.
async fn submodules(dir: &Path) -> SubmoduleState {
    match devbox_git::mutate::has_submodules(dir).await {
        Ok(false) => SubmoduleState::None,
        Ok(true) => SubmoduleState::Present,
        Err(error) => {
            tracing::warn!(%error, "discard submodule check failed");
            SubmoduleState::Unknown
        }
    }
}
fn submodule_unavailable(state: SubmoduleState) -> Result<()> {
    match state {
        SubmoduleState::None => Ok(()),
        SubmoduleState::Present => Err(unavailable("submodule_safety")),
        SubmoduleState::Unknown => Err(unavailable("submodule_check_failed")),
    }
}
pub(crate) async fn require_discardable_submodules(dir: &Path) -> Result<()> {
    submodule_unavailable(submodules(dir).await)
}
fn unavailable(reason: &str) -> Fail<AgentsError> {
    AgentsError::DiscardSnapshotUnavailable {
        reason: reason.into(),
    }
    .into()
}
/// The user confirms again: the worktree, its index, head or base changed.
pub(crate) async fn changed(dir: &Path, head: &str, base: &str) -> Fail<AgentsError> {
    match devbox_git::mutate::unmerged_count(dir, head, base).await {
        Ok(unmerged) => AgentsError::StateChanged {
            head: head.into(),
            base: base.into(),
            unmerged,
        }
        .into(),
        Err(error) => git_failure(error),
    }
}
/// Store each ignored path once. The walk checks membership by path and sorts its own
/// entries, so Git's output order does not affect the fingerprint.
async fn ignored_paths(dir: &Path) -> Result<Ignored> {
    #[cfg(test)]
    let cap = probe::listing_cap(dir).unwrap_or(MAX_LISTING);
    #[cfg(not(test))]
    let cap = MAX_LISTING;
    let args = [
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "-z",
    ];
    let mut ignored = Ignored::default();
    match devbox_git::run::git_nul_records_capped(dir, &args, cap, |entry| {
        Ok(ignored.insert(entry, LIMITS.entries))
    })
    .await
    {
        Ok(None) => Ok(ignored),
        Ok(Some(())) => Err(unavailable("entries_or_depth")),
        Err(devbox_git::GitError::LimitExceeded) => Err(unavailable("listing_bytes")),
        Err(error) => Err(git_failure(error)),
    }
}
/// Streams `git ls-files --stage -z` directly into SHA-256 without buffering the full index.
async fn index_digest(dir: &Path) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    match devbox_git::run::git_nul_records(dir, &["ls-files", "--stage", "-z"], |entry| {
        field(&mut hash, entry);
        Ok(std::ops::ControlFlow::<()>::Continue(()))
    })
    .await
    {
        Ok(_) => Ok(hash.finalize().into()),
        Err(devbox_git::GitError::LimitExceeded) => Err(unavailable("listing_bytes")),
        Err(error) => Err(git_failure(error)),
    }
}
/// Before the lock, a domain refusal (a missing, closed or unowned task) is state that the
/// locked checks see again: `None`. Git, database and I/O failures are reported as they are.
fn settled<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Fail::Domain(_)) => Ok(None),
        Err(error) => Err(error),
    }
}
impl AgentsService {
    async fn snapshot(&self, dir: &Path, head: &str, base: &str) -> Result<DiscardSnapshot> {
        let index_before = index_digest(dir).await?;
        let ignored = ignored_paths(dir).await?;
        let submodules = submodules(dir).await;
        if !submodules.blocks_discard() {
            devbox_git::mutate::require_visible_changes(dir)
                .await
                .map_err(git_failure)?;
        }
        let mut seed = format!("{head}\0{base}\0{}\0", submodules.as_str()).into_bytes();
        seed.extend_from_slice(&index_before);
        let directory = dir.to_owned();
        let walked = tokio::task::spawn_blocking(move || hash(&directory, &seed, &ignored, LIMITS))
            .await
            .internal("hash discard snapshot")?
            .map_err(unavailable)?;
        if index_digest(dir).await? != index_before {
            return Err(unavailable("index_changed"));
        }
        Ok(DiscardSnapshot {
            dir: dir.to_owned(),
            head: head.into(),
            base: base.into(),
            index: index_before,
            fingerprint: walked.fingerprint,
            stamp: walked.stamp,
            submodules,
        })
    }
    /// The fingerprint the user confirms a discard with, and its three-state submodule check.
    pub(crate) async fn discard_fingerprint(
        &self,
        dir: &Path,
        head: &str,
        base: &str,
    ) -> Result<(String, SubmoduleState)> {
        let snapshot = self.snapshot(dir, head, base).await?;
        Ok((snapshot.fingerprint, snapshot.submodules))
    }
    /// Hashes the worktree a discard would remove, before the lifecycle lock. `None` when there
    /// is nothing to hash: no confirmed fingerprint, or a task the locked checks will refuse or
    /// find changed. A failure waits for its usual place under the lock, after those checks.
    pub(crate) async fn hash_for_discard(
        &self,
        p: &DiscardAgent,
    ) -> Result<Option<DiscardSnapshot>> {
        if p.expect.discard_fingerprint.is_none() {
            return Ok(None);
        }
        let Some(task) = settled(self.get(&p.id).await)? else {
            return Ok(None);
        };
        if crate::actions::can_end(&task).is_err() {
            return Ok(None);
        }
        let Some((project, dir, _)) = settled(self.owned_worktree(&task).await)? else {
            return Ok(None);
        };
        // Without a base the locked path refuses with its code.
        let Ok(base_branch) = task.base() else {
            return Ok(None);
        };
        let base = devbox_git::run::resolve(Path::new(&project.path), base_branch)
            .await
            .map_err(git_failure)?;
        self.snapshot(&dir, &p.expect.head_oid, &base)
            .await
            .map(Some)
    }
    /// Under the lifecycle lock, in place of hashing: the hash made before the lock matches
    /// what the user confirmed, and the worktree has not changed since it was made.
    pub(crate) async fn confirm_discard_snapshot(
        &self,
        hashed: Result<Option<DiscardSnapshot>>,
        dir: &Path,
        head: &str,
        base: &str,
        expect: &ReviewExpect,
    ) -> Result<DiscardSnapshot> {
        let expected = expect
            .discard_fingerprint
            .as_ref()
            .ok_or(AgentsError::InvalidInput)?;
        // A failed hash is reported as it is. No hash: the task changed while the request
        // waited for the lock.
        let Some(snapshot) = hashed? else {
            return Err(changed(dir, head, base).await);
        };
        submodule_unavailable(snapshot.submodules)?;
        if &snapshot.fingerprint != expected {
            return Err(changed(dir, head, base).await);
        }
        self.verify_discard_snapshot(&snapshot, dir, head, base)
            .await?;
        Ok(snapshot)
    }
    /// Under the lifecycle lock: the worktree, index, head, base and submodules are still the hashed
    /// ones. Compares metadata only and never opens a file, so any change since refuses the discard.
    pub(crate) async fn verify_discard_snapshot(
        &self,
        snapshot: &DiscardSnapshot,
        dir: &Path,
        head: &str,
        base: &str,
    ) -> Result<()> {
        let stamp = self
            .verified_discard_stamp(snapshot, dir, head, base)
            .await?;
        if stamp != snapshot.stamp {
            return Err(changed(dir, head, base).await);
        }
        Ok(())
    }
    pub(crate) async fn verified_discard_stamp(
        &self,
        snapshot: &DiscardSnapshot,
        dir: &Path,
        head: &str,
        base: &str,
    ) -> Result<String> {
        if snapshot.dir != dir
            || snapshot.head != head
            || snapshot.base != base
            || index_digest(dir).await? != snapshot.index
            || submodules(dir).await != snapshot.submodules
        {
            return Err(changed(dir, head, base).await);
        }
        devbox_git::mutate::require_visible_changes(dir)
            .await
            .map_err(git_failure)?;
        let directory = dir.to_owned();
        tokio::task::spawn_blocking(move || metadata_stamp(&directory, LIMITS))
            .await
            .internal("verify discard snapshot")?
            .map_err(unavailable)
    }
}
