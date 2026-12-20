//! Owned vault/index faults and delayed holder saves exercise operation replay.
use crate::fixture::*;
use crate::*;
use devbox_core::{HubMessage, HubReceiver};
use devbox_documents::{Claimed, Expect, SaveDocument};
use devbox_protocol::Fail;
use std::time::Duration;

const NOTE: &str = "response.md";
const DAILY: &str = "daily/2026-10-22.md";
const ORIGINAL: &str = "existing note\n";
const DRAFT: &str = "existing note\nunsaved user text\n";
const MARKDOWN: &str = "### Owned response\n\n```text\nfixture-response-payload\n```\n";
const WAIT: Duration = Duration::from_secs(5);

async fn selected(n: &Nx) -> AppendResponseNote {
    selected_target(n, ResponseNoteTarget::Existing { path: NOTE.into() }).await
}

async fn selected_target(n: &Nx, target: ResponseNoteTarget) -> AppendResponseNote {
    let target = n
        .svc
        .select_response_target(SelectResponseNote { target })
        .await
        .expect("select owned existing note");
    AppendResponseNote {
        history_id: "a".repeat(32),
        selection: target.selection,
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    }
}

async fn next_rewrite(rx: &mut HubReceiver) -> RewriteRequest {
    match tokio::time::timeout(WAIT, rx.recv()).await {
        Ok(Some(HubMessage::Event { payload, .. })) => {
            serde_json::from_str(&payload).expect("owned rewrite payload")
        }
        other => panic!("expected owned rewrite: {other:?}"),
    }
}

async fn no_rewrite(rx: &mut HubReceiver) {
    assert!(
        tokio::time::timeout(Duration::from_millis(40), rx.recv())
            .await
            .is_err(),
        "a retry must not issue another rewrite"
    );
}

async fn late_save(n: &Nx, open: &Claimed, request: &RewriteRequest) {
    assert_eq!(request.edits.len(), 1);
    let edit = &request.edits[0];
    let end = DRAFT.encode_utf16().count() as u32;
    assert_eq!((edit.from_utf16, edit.to_utf16), (end, end));
    assert!(edit.text.contains(MARKDOWN));
    n.docs
        .save(SaveDocument {
            lease_id: request.lease_id.clone(),
            seq: request.journal_seq + 1,
            base_rev: open.rev.clone(),
            expect: Expect::Present,
            text: format!("{DRAFT}{}later user typing\n", edit.text),
        })
        .await
        .expect("the original holder finishes its delayed save");
}

#[tokio::test]
async fn response_commit_survives_index_refresh_failure_and_restart_without_reappend() {
    let mut n = fixture(&[(NOTE, ORIGINAL)]).await;
    let request = selected(&n).await;
    // Only this fixture's rebuildable index is changed. The note write still succeeds.
    let index = rusqlite::Connection::open(n.data.join("index.db")).expect("owned index");
    index
        .execute_batch(
            "CREATE TRIGGER owned_response_refresh_failure BEFORE INSERT ON notes_files
             BEGIN SELECT RAISE(ABORT, 'owned refresh failure'); END;",
        )
        .expect("inject owned refresh failure");
    let first = n
        .svc
        .append_response(request.clone(), MARKDOWN.into())
        .await;
    assert!(matches!(first, Err(Fail::Internal(_))), "{first:?}");
    let saved = n.read(NOTE);
    let identity = n.identity(NOTE);
    assert!(saved.starts_with(ORIGINAL));
    assert_eq!(saved.matches(MARKDOWN).count(), 1);
    let retried = n
        .svc
        .append_response(request.clone(), MARKDOWN.into())
        .await
        .expect("committed retry succeeds despite the failed refresh");
    assert_eq!(retried.path, NOTE);
    assert_eq!(n.read(NOTE), saved);
    assert_eq!(n.identity(NOTE), identity);
    index
        .execute_batch("DROP TRIGGER owned_response_refresh_failure")
        .expect("restore owned index");
    drop(index);
    n.restart();
    let recovered = n
        .svc
        .response_append_result(&request)
        .await
        .expect("read durable completed operation")
        .expect("completed receipt survives service restart");
    assert_eq!(recovered, retried);
    assert_eq!(n.read(NOTE), saved);
    assert_eq!(n.identity(NOTE), identity);
    let mut changed = request;
    changed.history_id = "b".repeat(32);
    assert_eq!(
        domain(n.svc.response_append_result(&changed).await),
        NotesError::AppendOperationMismatch
    );
}

#[tokio::test]
async fn response_timeout_late_save_and_restart_reconcile_once_without_another_rewrite() {
    let mut n = fixture(&[(NOTE, ORIGINAL)]).await;
    let open = n.open_note(NOTE, "owned-window", Some((7, DRAFT))).await;
    let request = selected(&n).await;
    let mut rewrites = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let pending = request.clone();
    let task = tokio::spawn(async move { svc.append_response(pending, MARKDOWN.into()).await });
    let rewrite = next_rewrite(&mut rewrites).await;
    assert_eq!(n.read(NOTE), ORIGINAL, "never write behind dirty holder");
    n.advance(31_000);
    let first = tokio::time::timeout(WAIT, task)
        .await
        .expect("bounded holder wait")
        .expect("append task");
    assert_eq!(domain(first), NotesError::OpenUnsaved);
    assert_eq!(
        domain(n.svc.response_append_result(&request).await),
        NotesError::AppendUncertain
    );
    no_rewrite(&mut rewrites).await;
    late_save(&n, &open, &rewrite).await;
    assert_eq!(
        domain(
            n.svc
                .rewrite_reply(RewriteReply {
                    op_id: rewrite.op_id,
                    key: rewrite.key,
                    applied: true,
                    declined_lease_id: None,
                })
                .await
        ),
        NotesError::NotFound,
        "late ACK cannot revive the expired reply slot"
    );
    let saved = n.read(NOTE);
    let identity = n.identity(NOTE);
    assert!(saved.contains("unsaved user text"));
    assert!(saved.contains("later user typing"));
    assert_eq!(saved.matches(MARKDOWN).count(), 1);
    // The receipt is still Attempted; the new service must inspect the original save.
    n.restart();
    let result = n
        .svc
        .append_response(request.clone(), MARKDOWN.into())
        .await
        .expect("recover late success from durable note and operation");
    assert_eq!(result.operation_id, request.operation_id);
    assert_eq!(n.read(NOTE), saved);
    assert_eq!(n.identity(NOTE), identity);
    no_rewrite(&mut rewrites).await;
    // A new explicit click is a new intent, even for the same response.
    let fresh = selected(&n).await;
    n.svc
        .append_response(fresh, MARKDOWN.into())
        .await
        .expect("new explicit append remains possible");
    assert_eq!(n.read(NOTE).matches(MARKDOWN).count(), 2);
}

#[tokio::test]
async fn response_timeout_without_save_remains_uncertain_after_restart_and_preserves_draft() {
    let mut n = fixture(&[(NOTE, ORIGINAL)]).await;
    n.open_note(NOTE, "owned-window", Some((3, DRAFT))).await;
    let request = selected(&n).await;
    let mut rewrites = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let pending = request.clone();
    let task = tokio::spawn(async move { svc.append_response(pending, MARKDOWN.into()).await });
    next_rewrite(&mut rewrites).await;
    n.advance(31_000);
    let first = tokio::time::timeout(WAIT, task)
        .await
        .expect("bounded holder wait")
        .expect("append task");
    assert_eq!(domain(first), NotesError::OpenUnsaved);
    n.restart();
    let retried = n.svc.append_response(request, MARKDOWN.into()).await;
    assert_eq!(domain(retried), NotesError::AppendUncertain);
    no_rewrite(&mut rewrites).await;
    assert_eq!(n.read(NOTE), ORIGINAL);
    let reopened = n.open_note(NOTE, "new-owned-window", None).await;
    assert_eq!(
        reopened
            .journal
            .expect("recovery draft preserved")
            .text
            .as_deref(),
        Some(DRAFT)
    );
}

#[tokio::test]
async fn only_a_definitive_refusal_from_the_expected_lease_reopens_an_append_for_retry() {
    for kind in ["declined", "wrong lease", "ambiguous"] {
        let mut n = fixture(&[(NOTE, ORIGINAL)]).await;
        let open = n.open_note(NOTE, "owned-window", Some((7, DRAFT))).await;
        let request = selected(&n).await;
        let mut rewrites = n.hub.subscribe("notes.rewrite_request");
        let svc = n.svc.clone();
        let pending = request.clone();
        let task = tokio::spawn(async move { svc.append_response(pending, MARKDOWN.into()).await });
        let rewrite = next_rewrite(&mut rewrites).await;
        let mut wire = serde_json::json!({"opId":rewrite.op_id,"key":rewrite.key,"applied":false});
        if kind != "ambiguous" {
            wire["declinedLeaseId"] = serde_json::json!(if kind == "declined" {
                &rewrite.lease_id
            } else {
                "other"
            });
        }
        n.svc
            .rewrite_reply(serde_json::from_value(wire).expect("holder reply"))
            .await
            .expect("reply");
        assert_eq!(domain(task.await.expect("append")), NotesError::OpenUnsaved);
        assert_eq!(n.read(NOTE), ORIGINAL);
        if kind == "declined" {
            assert_eq!(
                n.svc
                    .response_append_result(&request)
                    .await
                    .expect("retryable"),
                None
            );
            let svc = n.svc.clone();
            let retry = request.clone();
            let task =
                tokio::spawn(async move { svc.append_response(retry, MARKDOWN.into()).await });
            let second = next_rewrite(&mut rewrites).await;
            assert_ne!(rewrite.op_id, second.op_id);
            late_save(&n, &open, &second).await;
            let ack = serde_json::json!({"opId":second.op_id, "key":second.key, "applied":true});
            n.svc
                .rewrite_reply(serde_json::from_value(ack).expect("ack"))
                .await
                .expect("reply");
            task.await.expect("retry task").expect("retry");
            n.restart();
            assert!(
                n.svc
                    .response_append_result(&request)
                    .await
                    .expect("result")
                    .is_some()
            );
            assert_eq!(n.read(NOTE).matches(MARKDOWN).count(), 1);
        } else {
            n.restart();
            assert_eq!(
                domain(n.svc.response_append_result(&request).await),
                NotesError::AppendUncertain
            );
        }
        no_rewrite(&mut rewrites).await;
    }
}

#[tokio::test]
async fn daily_retry_after_the_initial_read_limit_keeps_the_same_file() {
    let mut n = fixture(&[]).await;
    let selection = n
        .svc
        .select_response_target(SelectResponseNote {
            target: ResponseNoteTarget::Daily,
        })
        .await
        .expect("daily selection");
    let pending = AppendResponseNote {
        history_id: "a".repeat(32),
        selection: selection.selection,
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    };
    n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize + 1));
    let inode = n.identity(DAILY).0;
    assert!(matches!(
        domain(
            n.svc
                .append_response(pending.clone(), MARKDOWN.into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    n.write(DAILY, "edited in place\n");
    assert_eq!(n.identity(DAILY).0, inode);
    n.restart();
    n.svc
        .append_response(pending, MARKDOWN.into())
        .await
        .expect("retry after shortening");
    let body = n.read(DAILY);
    assert!(body.starts_with("edited in place\n"));
    assert_eq!(body.matches(MARKDOWN).count(), 1);
}

async fn pending_sibling(n: &Nx, explicit: bool) -> AppendResponseNote {
    let target = if explicit {
        ResponseNoteTarget::Existing { path: DAILY.into() }
    } else {
        ResponseNoteTarget::Daily
    };
    let pending = selected_target(n, target).await;
    let original = n.identity(DAILY).0;
    n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    assert!(matches!(
        domain(
            n.svc
                .append_response(pending.clone(), "pending".into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    n.write(DAILY, ORIGINAL);
    assert_eq!(n.identity(DAILY).0, original);
    pending
}

enum Holder {
    Saved,
    LateSave,
    Declined,
    WrongLease,
    AckWithoutSave,
}

async fn edit_via_holder(n: &Nx, kind: Holder) -> AppendResponseNote {
    let open = n.open_note(DAILY, "owned-window", Some((7, DRAFT))).await;
    let target = if matches!(kind, Holder::LateSave) {
        ResponseNoteTarget::Existing { path: DAILY.into() }
    } else {
        ResponseNoteTarget::Daily
    };
    let writer = selected_target(n, target).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let request = writer.clone();
    let task = tokio::spawn(async move { svc.append_response(request, MARKDOWN.into()).await });
    let rewrite = next_rewrite(&mut rx).await;
    if matches!(kind, Holder::LateSave) {
        n.advance(31_000);
    } else {
        if matches!(kind, Holder::Saved) {
            late_save(n, &open, &rewrite).await;
        }
        n.svc
            .rewrite_reply(RewriteReply {
                op_id: rewrite.op_id.clone(),
                key: rewrite.key.clone(),
                applied: matches!(kind, Holder::Saved | Holder::AckWithoutSave),
                declined_lease_id: match kind {
                    Holder::Declined => Some(rewrite.lease_id.clone()),
                    Holder::WrongLease => Some("other".into()),
                    _ => None,
                },
            })
            .await
            .expect("holder reply");
    }
    let result = tokio::time::timeout(WAIT, task)
        .await
        .expect("holder wait")
        .expect("worker");
    if matches!(kind, Holder::Saved) {
        result.expect("confirmed save");
    } else {
        assert_eq!(domain(result), NotesError::OpenUnsaved);
        if !matches!(kind, Holder::Declined) {
            assert_eq!(
                domain(n.svc.response_append_result(&writer).await),
                NotesError::AppendUncertain
            );
        }
        if matches!(kind, Holder::LateSave) {
            late_save(n, &open, &rewrite).await;
        } else {
            n.docs
                .journal_drop(devbox_documents::DropJournal {
                    key: open.key,
                    upto_seq: 7,
                    lease_id: open.lease_id,
                    origin: open.journal_origin,
                    pending_origin: None,
                })
                .await
                .expect("discard owned fixture draft");
        }
    }
    no_rewrite(&mut rx).await;
    writer
}

async fn reject_sibling(n: &Nx, pending: &AppendResponseNote) {
    let result = tokio::time::timeout(
        WAIT,
        n.svc.append_response(pending.clone(), "pending".into()),
    )
    .await
    .expect("sibling retry");
    assert_eq!(domain(result), NotesError::ResponseTargetChanged);
}

async fn retry_after_holder_save(explicit: bool, restart: bool, kind: Holder) {
    let mut n = fixture(&[(DAILY, ORIGINAL), (NOTE, ORIGINAL)]).await;
    let pending = pending_sibling(&n, explicit).await;
    let live = selected_target(&n, ResponseNoteTarget::Daily).await;
    let unrelated = selected(&n).await;
    let path = n.vault().join(DAILY);
    let retained = n.vault().join("prior.md");
    let original = n.identity(DAILY).0;
    std::fs::hard_link(&path, &retained).expect("retain A");
    let writer = edit_via_holder(&n, kind).await;
    let committed = n
        .svc
        .response_append_result(&writer)
        .await
        .expect("status")
        .expect("saved");
    let saved = n.read(DAILY);
    let published = n.identity(DAILY);
    assert_ne!(published.0, original);
    assert!(saved.starts_with(DRAFT));
    assert_eq!(saved.matches(MARKDOWN).count(), 1);
    // Check B with an independent live selection. The pending request must
    // first retry only after A returns, without seeing B in between.
    reject_sibling(&n, &live).await;
    n.svc
        .append_response(unrelated, "unrelated".into())
        .await
        .expect("other path");
    assert_eq!(n.read(NOTE).matches("unrelated").count(), 1);

    std::fs::rename(&path, n.vault().join("moved.md")).expect("move B");
    std::fs::rename(retained, &path).expect("return A");
    n.write(DAILY, "later note\n");
    let returned = n.identity(DAILY);
    assert_eq!(returned.0, original);
    if restart {
        n.restart();
    }
    reject_sibling(&n, &pending).await;
    assert_eq!(
        n.svc
            .append_response(writer, MARKDOWN.into())
            .await
            .expect("committed retry"),
        committed
    );
    assert_eq!(n.identity(DAILY), returned);
    assert_eq!(n.read(DAILY), "later note\n");
    assert_eq!(n.identity("moved.md"), published);
    assert_eq!(n.read("moved.md"), saved);
}

#[tokio::test]
async fn holder_save_retires_live_daily_sibling() {
    retry_after_holder_save(false, false, Holder::Saved).await;
}

#[tokio::test]
async fn holder_save_retires_daily_sibling_after_restart() {
    retry_after_holder_save(false, true, Holder::Saved).await;
}

#[tokio::test]
async fn holder_save_retires_live_existing_sibling() {
    retry_after_holder_save(true, false, Holder::Saved).await;
}

#[tokio::test]
async fn holder_save_retires_existing_sibling_after_restart() {
    retry_after_holder_save(true, true, Holder::Saved).await;
}

#[tokio::test]
async fn holder_timeout_and_late_save_retire_prior_siblings() {
    retry_after_holder_save(false, false, Holder::LateSave).await;
    retry_after_holder_save(true, true, Holder::LateSave).await;
}

#[tokio::test]
async fn holder_uncertain_outcome_retires_siblings_even_without_a_visible_save() {
    for kind in [Holder::WrongLease, Holder::AckWithoutSave] {
        let mut n = fixture(&[(DAILY, ORIGINAL)]).await;
        let pending = pending_sibling(&n, false).await;
        let writer = edit_via_holder(&n, kind).await;
        reject_sibling(&n, &pending).await;
        n.restart();
        reject_sibling(&n, &pending).await;
        assert_eq!(
            domain(n.svc.append_response(writer, MARKDOWN.into()).await),
            NotesError::AppendUncertain
        );
        assert_eq!(n.read(DAILY), ORIGINAL);
    }
}

#[tokio::test]
async fn holder_definitive_decline_restores_the_siblings_original_retry() {
    let mut n = fixture(&[(DAILY, ORIGINAL)]).await;
    let pending = pending_sibling(&n, true).await;
    let writer = edit_via_holder(&n, Holder::Declined).await;
    n.restart();
    assert_eq!(
        n.svc
            .response_append_result(&writer)
            .await
            .expect("declined"),
        None
    );
    n.svc
        .append_response(pending, "pending".into())
        .await
        .expect("same original");
    let body = n.read(DAILY);
    assert!(body.starts_with(ORIGINAL));
    assert_eq!(body.matches("pending").count(), 1);
    assert!(!body.contains(MARKDOWN));
}

#[tokio::test]
async fn holder_dispatch_already_suspends_siblings_if_restarted_before_reply() {
    let mut n = fixture(&[(DAILY, ORIGINAL)]).await;
    let pending = pending_sibling(&n, false).await;
    let _open = n.open_note(DAILY, "owned-window", Some((7, DRAFT))).await;
    let writer = selected_target(&n, ResponseNoteTarget::Daily).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let task = tokio::spawn(async move { svc.append_response(writer, MARKDOWN.into()).await });
    next_rewrite(&mut rx).await;
    // Inspect the state visible on restart while the original worker is still
    // parked. No ACK, timeout or subsequent save could have cleaned it up.
    n.restart();
    let recovered =
        tokio::time::timeout(WAIT, n.svc.append_response(pending, "pending".into())).await;
    n.advance(31_000);
    let result = tokio::time::timeout(WAIT, task)
        .await
        .expect("bounded")
        .expect("worker");
    assert_eq!(domain(result), NotesError::OpenUnsaved);
    assert_eq!(
        domain(recovered.expect("recovered sibling")),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read(DAILY), ORIGINAL);
    no_rewrite(&mut rx).await;
}

mod late;
