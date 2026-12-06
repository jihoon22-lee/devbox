//! Startup half of `notes.rename`: journals left by an earlier run are continued,
//! abandoned with a reason, or (when unreadable) set aside and reported once.
use crate::NotesRenameIncompleteTopic;
use crate::R;
use crate::model::*;
use crate::service::NotesService;
use devbox_documents::{DocKey, DocKind, DocumentsError};
use devbox_protocol::{Fail, Internal};

impl NotesService {
    pub(crate) fn notify_incomplete(&self, op: &str, count: usize, reason: IncompleteReason) {
        self.s.hub.publish::<NotesRenameIncompleteTopic>(
            self.rev(),
            &RenameIncomplete {
                op_id: op.into(),
                count: count as u32,
                reason,
            },
        );
    }

    /// Continues every journal left by an earlier run (called from `start`).
    /// Unreadable journals are set aside as `<op>.json.corrupt` and reported once.
    pub async fn resume(&self) -> R<()> {
        let journals = self.journals();
        let (plans, unreadable) = tokio::task::spawn_blocking(move || journals.list())
            .await
            .internal("list rename journals")?;
        for op in unreadable {
            let journals = self.journals();
            let (aside, name) = (op.clone(), op.clone());
            let moved = tokio::task::spawn_blocking(move || journals.set_aside(&aside)).await;
            if !matches!(moved, Ok(Ok(()))) {
                tracing::warn!("unreadable note rename journal was not set aside");
            }
            let reason = IncompleteReason::Unreadable;
            self.set_status_why(&name, RenameState::Incomplete, &[], Some(reason));
            self.notify_incomplete(&name, 0, reason);
        }
        for mut plan in plans {
            let guard = self.s.renames.lock.clone().lock_owned().await;
            self.set_status(&plan.op, RenameState::Running, &[]);
            self.hold(&plan);
            if !plan.moved {
                let (from, to) = (self.key(&plan.mv.from), self.key(&plan.mv.to));
                let read_rev = |key: DocKey| async move {
                    self.s
                        .docs
                        .read_disk(&key, DocKind::Note)
                        .await
                        .ok()
                        .filter(|d| d.key == key)
                        .and_then(|d| d.rev)
                };
                let expected = plan.source_hash.as_deref();
                let abandoned = match (read_rev(from.clone()).await, read_rev(to.clone()).await) {
                    (Some(from_rev), None) => {
                        if expected.is_some_and(|h| from_rev.hash != h) {
                            Some(IncompleteReason::MoveFailed)
                        } else {
                            match self.s.docs.move_file(&from, &to).await {
                                Ok(_) => None,
                                Err(Fail::Domain(DocumentsError::Exists)) => {
                                    Some(IncompleteReason::TargetExists)
                                }
                                Err(_) => Some(IncompleteReason::MoveFailed),
                            }
                        }
                    }
                    (None, Some(to_rev)) => {
                        if expected.is_some_and(|h| to_rev.hash != h) {
                            Some(IncompleteReason::TargetExists)
                        } else {
                            None
                        }
                    }
                    (Some(_), Some(_)) => Some(IncompleteReason::TargetExists),
                    (None, None) => Some(IncompleteReason::SourceMissing),
                };
                if let Some(reason) = abandoned {
                    // Nothing visible happened (or someone else took the name): give up.
                    tracing::warn!("interrupted note rename was abandoned");
                    self.drop_journal(&plan.op).await;
                    self.set_status_why(&plan.op, RenameState::Incomplete, &[], Some(reason));
                    self.s.renames.paths.lock().expect("rename paths").clear();
                    self.notify_incomplete(&plan.op, 0, reason);
                    continue;
                }
                plan.moved = true;
                if self.save_journal(&plan).await.is_err() {
                    tracing::warn!("note rename progress was not recorded");
                }
            }
            let moved = vec![plan.mv.from.clone(), plan.mv.to.clone()];
            if self.refresh(moved).await.is_err() {
                tracing::warn!("note index update failed");
            }
            self.finish(plan, guard, None, true).await;
        }
        Ok(())
    }
}
