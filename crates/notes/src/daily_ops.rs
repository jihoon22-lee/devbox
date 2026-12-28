//! `notes.daily`, `notes.append` and the summary write behind `notes.insert_summary`.
//! Writes are CAS (`write_disk` with the rev just read, 3 tries). A note open with
//! unsaved edits is never written behind its window: the lease holder gets one
//! `notes.rewrite_request` (Task 5 path) and has 30 s to apply, save and reply.
use crate::append_once::{AppendGuard, Intent};
use crate::daily::{self, DEFAULT_DAILY, SummaryError};
use crate::model::*;
use crate::ops::template_problem;
use crate::rename::REPLY_WAIT_MS;
use crate::service::{NotesService, docs_fail, invalid};
use crate::templates::{self, MAX_TEMPLATE_CONTENT_BYTES, TemplateInput};
use crate::{AppendResponseNote, NotesRewriteRequestTopic, R};
use devbox_documents::{DiskRev, DocKey, DocKind, DocumentsError, Expect, NOTE_LIMIT, ReadOnly};
use devbox_protocol::Fail;

const TRIES: usize = 3;
/// A summary block is a few hundred lines at most.
const MAX_SUMMARY_BYTES: usize = 256 * 1024;

fn summary_fail(e: SummaryError) -> Fail<NotesError> {
    match e {
        SummaryError::Broken => NotesError::SummaryBroken.into(),
        SummaryError::InvalidPc | SummaryError::InvalidContent => NotesError::InvalidInput.into(),
    }
}
fn read_only(r: Option<ReadOnly>) -> Fail<NotesError> {
    match r.map(|r| r.reason) {
        Some(devbox_documents::ReadOnlyReason::TooLarge) => {
            NotesError::TooLarge { limit: NOTE_LIMIT }.into()
        }
        _ => NotesError::InvalidInput.into(),
    }
}

/// An encoding or wire limit is definitive only before sending the edit.
async fn preflight_failed<I: Intent>(
    guard: Option<&AppendGuard<I>>,
    error: Fail<NotesError>,
) -> R<DiskRev> {
    if matches!(error, Fail::Domain(NotesError::TooLarge { .. }))
        && let Some(guard) = guard
    {
        guard.failed_write(None).await?;
    }
    Err(error)
}

/// The note an append or summary edits.
struct Edit<'a> {
    database: Option<DatabaseEdit<'a>>,
    path: &'a str,
    key: DocKey,
}

#[derive(Clone, Copy)]
pub(crate) enum DatabaseEdit<'a> {
    Definition,
    Row(Option<&'a str>),
    Attach(&'a crate::AttachRow),
}

impl<'a> DatabaseEdit<'a> {
    fn rev(self) -> Option<&'a str> {
        match self {
            Self::Definition => None,
            Self::Row(rev) => rev,
            Self::Attach(p) => Some(&p.rev),
        }
    }

    fn check_front(self, bytes: &[u8]) -> R<()> {
        if matches!(self, Self::Definition) {
            return Ok(());
        }
        check_front_size(bytes)
    }
}

impl NotesService {
    /// This PC's name (`[pc] name`, else the host name).
    pub async fn pc_name(&self) -> String {
        (self.s.pc)().await
    }
    fn date_or_today(&self, date: Option<&str>) -> R<String> {
        let date = date.map_or_else(|| (self.s.today)().0, str::to_owned);
        if !templates::valid_date(&date) {
            return invalid();
        }
        Ok(date)
    }

    pub async fn daily(&self, p: DailyParams) -> R<DailyNote> {
        let date = self.date_or_today(p.date.as_deref())?;
        self.ensure_daily(&date).await
    }
    /// Creates `<daily_folder>/<date>.md` from `<templates>/daily.md` (or the
    /// default) when it does not exist; an existing note is never rewritten.
    pub(crate) async fn ensure_daily(&self, date: &str) -> R<DailyNote> {
        let path = daily::daily_path(&self.s.settings.daily_folder, date);
        let key = self.key(&path);
        let disk = self.s.docs.read_disk(&key, DocKind::Note).await;
        if disk.map_err(docs_fail)?.rev.is_some() {
            return Ok(DailyNote {
                path,
                created: false,
            });
        }
        let created = self.create_daily_template(date, &path).await?.is_some();
        if created {
            self.refresh(vec![path.clone()]).await?;
        }
        Ok(DailyNote { path, created })
    }
    /// Return only the revision published by our exclusive create. A racing
    /// creator leaves the path occupied but supplies no identity we can trust.
    pub(crate) async fn create_daily_template(&self, date: &str, path: &str) -> R<Option<DiskRev>> {
        let input = TemplateInput {
            target: path.into(),
            title: date.into(),
            date: date.into(),
            time: (self.s.today)().1,
            pc: self.pc_name().await,
        };
        let text =
            templates::render(&self.daily_template().await?, &input).map_err(template_problem)?;
        match self
            .s
            .docs
            .write_disk(&self.key(path), None, Expect::Absent, &text)
            .await
        {
            Ok(rev) => Ok(Some(rev)),
            Err(Fail::Domain(DocumentsError::Exists)) => Ok(None),
            Err(e) => Err(docs_fail(e)),
        }
    }
    async fn daily_template(&self) -> R<String> {
        let path = format!("{}/daily.md", self.s.settings.templates_folder);
        match self.s.docs.read_disk(&self.key(&path), DocKind::Note).await {
            Ok(doc) if doc.rev.is_none() => Ok(DEFAULT_DAILY.into()),
            Ok(doc) => match doc.text {
                Some(text) if text.len() <= MAX_TEMPLATE_CONTENT_BYTES => Ok(text),
                _ => Err(template_problem(TemplateProblem::InvalidContent)),
            },
            Err(Fail::Domain(DocumentsError::NotFound)) => Ok(DEFAULT_DAILY.into()),
            Err(e) => Err(docs_fail(e)),
        }
    }

    /// Read the configured inbox without creating it or sending its contents to the capture window.
    /// A repeated entry from yesterday cannot identify today's request. Never acknowledge a save here.
    pub async fn capture_status(&self, p: CaptureCheck) -> R<CaptureStatus> {
        if devbox_core::input::validate_command_text(&p.text).is_err() || p.text.trim().is_empty() {
            return invalid();
        }
        let path = self.s.settings.inbox.clone();
        let similar = match self.read_validated_note(path.clone()).await {
            Ok(note) => {
                let entry = daily::capture_entry("", &p.text);
                // Only the content after the time is stable across midnight and clock changes.
                let body = entry
                    .strip_prefix("-  ")
                    .unwrap_or(&entry)
                    .trim_end_matches('\n');
                note.text.replace("\r\n", "\n").contains(body)
            }
            Err(Fail::Domain(NotesError::NotFound)) => false,
            Err(error) => return Err(error),
        };
        Ok(CaptureStatus { path, similar })
    }

    pub async fn append(&self, p: AppendNote) -> R<Appended> {
        if devbox_core::input::validate_command_text(&p.text).is_err() || p.text.trim().is_empty() {
            return invalid();
        }
        let (date, time) = (self.s.today)();
        let entry = match p.format {
            AppendFormat::Plain => daily::plain_entry(&p.text),
            AppendFormat::Capture => daily::capture_entry(&time, &p.text),
        };
        let path = match p.target {
            AppendTarget::Inbox => self.s.settings.inbox.clone(),
            AppendTarget::Daily => {
                let date = self.date_or_today(Some(&date))?;
                self.ensure_daily(&date).await?.path
            }
        };
        let rev = self
            .edit_note(
                &path,
                |text| Ok(daily::appended(text.unwrap_or(""), &entry)),
                // The window's save carries one more copy of the entry than the
                // buffer it applied the edit to (later typing may follow it).
                |draft, disk| disk.matches(&entry).count() > draft.matches(&entry).count(),
            )
            .await?;
        Ok(Appended { path, rev })
    }

    /// Writes `markdown` as this PC's block in the daily note of `date`.
    pub async fn insert_summary(&self, date: &str, pc: &str, markdown: &str) -> R<SummaryInserted> {
        let date = self.date_or_today(Some(date))?;
        if markdown.len() > MAX_SUMMARY_BYTES || markdown.contains('\0') {
            return invalid();
        }
        // Refuse a bad PC name or forged markers before creating anything.
        daily::replace_summary("", pc, markdown).map_err(summary_fail)?;
        let path = self.ensure_daily(&date).await?.path;
        let replace = |text: &str| daily::replace_summary(text, pc, markdown);
        let rev = self
            .edit_note(
                &path,
                |text| replace(text.unwrap_or("")).map_err(summary_fail),
                |_, disk| replace(disk).is_ok_and(|out| out == disk),
            )
            .await?;
        Ok(SummaryInserted { path, rev })
    }

    /// `edit` maps the current text (`None` = absent) to the new text; `done(draft,
    /// saved)` tells whether a window's saved note carries the edit it applied to
    /// its buffer `draft`.
    pub(crate) async fn edit_note(
        &self,
        path: &str,
        edit: impl Fn(Option<&str>) -> R<String>,
        done: impl Fn(&str, &str) -> bool,
    ) -> R<DiskRev> {
        self.edit_note_inner(
            path,
            edit,
            done,
            None::<&AppendGuard<AppendResponseNote>>,
            None,
        )
        .await
    }
    /// [`Self::edit_note`] whose outcome `guard` keeps in the receipt.
    pub(crate) async fn edit_note_once<I: Intent>(
        &self,
        path: &str,
        edit: impl Fn(Option<&str>) -> R<String>,
        done: impl Fn(&str, &str) -> bool,
        guard: &AppendGuard<I>,
    ) -> R<DiskRev> {
        self.edit_note_inner(path, edit, done, Some(guard), None)
            .await
    }
    pub(crate) async fn edit_database_note(
        &self,
        path: &str,
        database: DatabaseEdit<'_>,
        edit: impl Fn(Option<&str>) -> R<String>,
        done: impl Fn(&str, &str) -> bool,
    ) -> R<DiskRev> {
        self.edit_note_inner(
            path,
            edit,
            done,
            None::<&AppendGuard<AppendResponseNote>>,
            Some(database),
        )
        .await
    }
    async fn edit_note_inner<I: Intent>(
        &self,
        path: &str,
        edit: impl Fn(Option<&str>) -> R<String>,
        done: impl Fn(&str, &str) -> bool,
        guard: Option<&AppendGuard<I>>,
        database: Option<DatabaseEdit<'_>>,
    ) -> R<DiskRev> {
        let at = Edit {
            database,
            path,
            key: self.key(path),
        };
        for _ in 0..TRIES {
            if self.rename_holds(path) {
                return Err(NotesError::Busy.into());
            }
            let state = if at.database.is_some() {
                self.s.docs.exact_note_state(&at.key).await
            } else {
                self.s.docs.edit_state(&at.key).await
            }
            .map_err(docs_fail)?;
            let (disk, eol) = self.edit_disk(&at).await?;
            // Recheck the exact read used for this attempt, even for an open draft.
            if let Some(expected) = at.database.and_then(DatabaseEdit::rev)
                && disk.rev.as_ref().map(|rev| rev.hash.as_str()) != Some(expected)
            {
                return Err(crate::row_ops::changed(crate::ChangedPart::Row));
            }
            if let Some(guard) = guard {
                guard.validate(disk.rev.as_ref()).await?;
            }
            if let Some((seq, draft)) = state.journal {
                // A draft nobody holds waits for recovery: never write behind it.
                let Some(lease_id) = state.lease_id else {
                    return Err(NotesError::OpenUnsaved.into());
                };
                // Only the saved snapshot can supply or confirm an attachment preview.
                if let Some(DatabaseEdit::Attach(_)) = at.database
                    && disk.text.as_deref() != Some(draft.as_str())
                {
                    return Err(NotesError::OpenUnsaved.into());
                }
                let next = edit(Some(&draft))?;
                if let Some(database) = at.database {
                    let (encoded, current) = self
                        .s
                        .docs
                        .encoded_note_rewrite(&at.key, &lease_id, &next)
                        .await
                        .map_err(docs_fail)?;
                    if current.as_ref().map(|r| &r.hash) != disk.rev.as_ref().map(|r| &r.hash) {
                        if database.rev().is_some() {
                            return Err(crate::row_ops::changed(crate::ChangedPart::Row));
                        }
                        continue;
                    }
                    database.check_front(&encoded)?;
                }
                return self
                    .ask_holder(&at, (lease_id, seq, &draft, &next), disk.rev, &done, guard)
                    .await;
            }
            let text = match (&disk.rev, disk.text) {
                (None, _) => None,
                (Some(_), Some(text)) => Some(text),
                (Some(_), None) => return preflight_failed(guard, read_only(disk.read_only)).await,
            };
            #[cfg(test)]
            if let Some(hook) = self.s.after_read.lock().expect("read hook").clone() {
                hook();
            }
            let next = edit(text.as_deref())?;
            if let (Some(rev), Some(text)) = (&disk.rev, &text)
                && *text == next
            {
                if let Some(guard) = guard {
                    guard.committed(rev.clone()).await?;
                }
                return Ok(rev.clone());
            }
            let mut previous_retry = None;
            let write = if let Some(guard) = guard {
                let base = disk.rev.ok_or(NotesError::ResponseTargetChanged)?;
                guard.validate(Some(&base)).await?;
                previous_retry = guard.start_write().await?;
                #[cfg(test)]
                if let Some(hook) = &self.s.responses.before_write {
                    hook().await;
                }
                self.s.docs.write_selected_note(&at.key, base, &next).await
            } else if let Some(database) = at.database {
                let base = disk.rev.ok_or(NotesError::NotFound)?;
                database.check_front(&devbox_documents::encode_text(&next, eol, false))?;
                self.s
                    .docs
                    .write_exact_note(&at.key, Some(base), &next)
                    .await
            } else {
                let expect = match disk.rev {
                    Some(_) => Expect::Present,
                    None => Expect::Absent,
                };
                self.s
                    .docs
                    .write_disk_within(&at.key, disk.rev, expect, &next, NOTE_LIMIT)
                    .await
            };
            match write {
                Ok(rev) => {
                    if let Some(guard) = guard {
                        guard.retire_selections(Some(&rev));
                        guard.committed(rev.clone()).await?;
                    }
                    self.refresh(vec![path.into()]).await?;
                    return Ok(rev);
                }
                // Changed since the read: read again, never overwrite.
                Err(Fail::Domain(
                    error @ (DocumentsError::Conflict { .. } | DocumentsError::Exists),
                )) => {
                    if let Some(guard) = guard {
                        guard.failed_write(previous_retry).await?;
                        if let DocumentsError::Conflict { rev } = error {
                            guard.validate(rev.as_ref()).await?;
                        }
                    }
                }
                Err(e) => {
                    if matches!(&e, Fail::Domain(_))
                        && let Some(guard) = guard
                    {
                        guard.failed_write(previous_retry).await?;
                    }
                    return Err(docs_fail(e));
                }
            }
        }
        Err(NotesError::Conflict.into())
    }

    async fn edit_disk(
        &self,
        at: &Edit<'_>,
    ) -> R<(devbox_documents::DiskDocument, devbox_documents::Eol)> {
        let docs = &self.s.docs;
        if at.database.is_some() {
            match docs.read_exact_note(&at.key).await {
                Err(Fail::Domain(DocumentsError::TooLarge { .. }))
                    if at.database.and_then(DatabaseEdit::rev).is_some() =>
                {
                    Err(crate::row_ops::changed(crate::ChangedPart::Row))
                }
                other => other.map_err(docs_fail),
            }
        } else {
            docs.read_disk(&at.key, DocKind::Note)
                .await
                .map(|disk| (disk, devbox_documents::Eol::Lf))
                .map_err(docs_fail)
        }
    }

    /// Sends the holder one edit for its buffer (journal `seq`) and waits for the
    /// saved result. Done only when the disk changed and carries the edit.
    async fn ask_holder<I: Intent>(
        &self,
        at: &Edit<'_>,
        (lease_id, seq, draft, next): (String, u64, &str, &str),
        before: Option<DiskRev>,
        done: &impl Fn(&str, &str) -> bool,
        guard: Option<&AppendGuard<I>>,
    ) -> R<DiskRev> {
        if next == draft {
            return Err(NotesError::OpenUnsaved.into());
        }
        if guard.is_some()
            && let Err(error) = self
                .s
                .docs
                .validate_note_rewrite(&at.key, &lease_id, next)
                .await
        {
            return preflight_failed(guard, docs_fail(error)).await;
        }
        let request = RewriteRequest {
            op_id: uuid::Uuid::new_v4().simple().to_string(),
            key: at.key.clone(),
            lease_id,
            journal_seq: seq,
            edits: vec![daily::single_edit(draft, next)],
        };
        let previous_retry = if let Some(guard) = guard {
            let limit = 8 * 1024 * 1024;
            #[cfg(test)]
            let limit = self.s.responses.rewrite_limit.unwrap_or(limit);
            if serde_json::to_vec(&request).map_or(true, |bytes| bytes.len() > limit) {
                return preflight_failed(
                    Some(guard),
                    NotesError::TooLarge {
                        limit: limit as u64,
                    }
                    .into(),
                )
                .await;
            }
            guard.validate(before.as_ref()).await?;
            guard.start_write().await?
        } else {
            None
        };
        let reply = self.ask_window(&request).await;
        if let Some(guard) = guard {
            // Only the expected holder's pre-edit refusal proves no save can follow.
            // A timeout or incomplete ACK can still be followed by a late save.
            if reply.as_ref().is_some_and(|r| {
                !r.applied && r.declined_lease_id.as_ref() == Some(&request.lease_id)
            }) {
                guard.failed_write(previous_retry).await?;
            } else {
                guard.retire_selections(None);
            }
        }
        if !reply.as_ref().is_some_and(|r| r.applied) {
            return Err(NotesError::OpenUnsaved.into());
        }
        match self.edit_disk(at).await?.0 {
            devbox_documents::DiskDocument {
                rev: Some(rev),
                text: Some(text),
                ..
            } if !before.is_some_and(|b| b.same_content(&rev)) && done(draft, &text) => {
                if let Some(guard) = guard {
                    guard.committed(rev.clone()).await?;
                }
                self.refresh(vec![at.path.into()]).await?;
                Ok(rev)
            }
            _ => Err(NotesError::OpenUnsaved.into()),
        }
    }

    /// Publishes `request` and waits up to [`REPLY_WAIT_MS`] (injected clock) for
    /// `notes.rewrite_reply`.
    pub(crate) async fn ask_window(&self, request: &RewriteRequest) -> Option<RewriteReply> {
        let slot = (request.op_id.clone(), request.key.clone());
        let replies = &self.s.renames.replies;
        replies
            .lock()
            .expect("rename replies")
            .insert(slot.clone(), None);
        self.s
            .hub
            .publish::<NotesRewriteRequestTopic>(self.rev(), request);
        let start = (self.s.clock)();
        loop {
            let notified = self.s.renames.reply_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let answered = replies
                .lock()
                .expect("rename replies")
                .get(&slot)
                .is_some_and(Option::is_some);
            let elapsed = (self.s.clock)().saturating_sub(start);
            if answered || elapsed >= REPLY_WAIT_MS {
                break;
            }
            let wait = std::time::Duration::from_millis((REPLY_WAIT_MS - elapsed).min(50));
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
        replies
            .lock()
            .expect("rename replies")
            .remove(&slot)
            .flatten()
    }
}

/// Use the index reader on the bytes that will be published. The BOM precedes
/// the opening fence, and CRs between the fences count toward the same limit.
fn check_front_size(bytes: &[u8]) -> R<()> {
    use crate::properties::{Front, read_front};
    let text = std::str::from_utf8(bytes).map_err(|_| NotesError::InvalidInput)?;
    if matches!(
        read_front(text.strip_prefix('\u{feff}').unwrap_or(text)),
        Front::TooLarge
    ) {
        return Err(NotesError::FrontProblem {
            problem: crate::FrontProblem::TooLarge,
        }
        .into());
    }
    Ok(())
}
