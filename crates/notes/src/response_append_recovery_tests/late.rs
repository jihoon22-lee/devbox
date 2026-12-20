//! New requests between a timed-out edit and its reconciliation.
use super::*;

async fn timed_out(n: &Nx) -> (AppendResponseNote, Claimed, RewriteRequest) {
    let holder = n.open_note(DAILY, "owned-window", Some((7, DRAFT))).await;
    let writer = selected_target(n, ResponseNoteTarget::Daily).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let request = writer.clone();
    let task = tokio::spawn(async move { svc.append_response(request, MARKDOWN.into()).await });
    let edit = next_rewrite(&mut rx).await;
    n.advance(31_000);
    let result = tokio::time::timeout(WAIT, task)
        .await
        .expect("bounded")
        .expect("worker");
    assert_eq!(domain(result), NotesError::OpenUnsaved);
    assert_eq!(
        domain(n.svc.response_append_result(&writer).await),
        NotesError::AppendUncertain
    );
    (writer, holder, edit)
}

async fn decline(n: &Nx, edit: RewriteRequest) {
    n.svc
        .rewrite_reply(RewriteReply {
            op_id: edit.op_id,
            key: edit.key,
            applied: false,
            declined_lease_id: Some(edit.lease_id),
        })
        .await
        .expect("refuse just this edit");
}

async fn interim(n: &Nx, declined: bool) -> AppendResponseNote {
    let p = selected_target(n, ResponseNoteTarget::Existing { path: DAILY.into() }).await;
    if declined {
        let mut rx = n.hub.subscribe("notes.rewrite_request");
        let svc = n.svc.clone();
        let request = p.clone();
        let task =
            tokio::spawn(async move { svc.append_response(request, "pending".into()).await });
        decline(n, next_rewrite(&mut rx).await).await;
        let result = tokio::time::timeout(WAIT, task)
            .await
            .expect("bounded")
            .expect("worker");
        assert_eq!(domain(result), NotesError::OpenUnsaved);
        assert_eq!(
            n.svc.response_append_result(&p).await.expect("retryable"),
            None
        );
    }
    p
}

async fn on_current_file(n: &Nx, fail: bool) -> AppendResponseNote {
    let p = selected_target(n, ResponseNoteTarget::Daily).await;
    if fail {
        let saved = n.read(DAILY);
        let inode = n.identity(DAILY).0;
        n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
        assert!(matches!(
            domain(n.svc.append_response(p.clone(), "fresh".into()).await),
            NotesError::TooLarge { .. }
        ));
        n.write(DAILY, saved);
        assert_eq!(n.identity(DAILY).0, inode);
    }
    p
}

async fn confirm(n: &Nx, writer: &AppendResponseNote) -> ResponseNoteAppended {
    let saved = n.read(DAILY);
    let rev = n.identity(DAILY);
    let confirmed = n
        .svc
        .response_append_result(writer)
        .await
        .expect("status")
        .expect("marker");
    assert_eq!(confirmed.rev.ino, rev.0.to_string());
    assert_eq!(saved.matches(MARKDOWN).count(), 1);
    assert_eq!(n.read(DAILY), saved);
    assert_eq!(n.identity(DAILY), rev);
    confirmed
}

async fn returned_after_confirmation(declined: bool, fresh_failure: bool) {
    let mut n = fixture(&[(DAILY, ORIGINAL), (NOTE, ORIGINAL)]).await;
    let path = n.vault().join(DAILY);
    let retained = n.vault().join("prior.md");
    let original = n.identity(DAILY).0;
    std::fs::hard_link(&path, &retained).expect("retain A");
    let (writer, holder, edit) = timed_out(&n).await;
    let stale = interim(&n, declined).await;
    let unrelated = selected(&n).await;
    late_save(&n, &holder, &edit).await;
    let fresh = if fresh_failure {
        Some(on_current_file(&n, true).await)
    } else {
        None
    };
    let done = confirm(&n, &writer).await;
    n.svc
        .append_response(unrelated, "unrelated".into())
        .await
        .expect("other note");
    assert_eq!(n.read(NOTE).matches("unrelated").count(), 1);
    let b = n.identity(DAILY);
    let saved = n.read(DAILY);
    assert_ne!(b.0, original);
    let moved = n.vault().join("moved.md");
    std::fs::rename(&path, &moved).expect("move B");
    std::fs::rename(&retained, &path).expect("return A");
    n.write(DAILY, "other content\n");
    let returned = n.identity(DAILY);
    assert_eq!(returned.0, original);
    if declined {
        n.restart();
    }
    reject_sibling(&n, &stale).await;
    assert_eq!(
        n.svc
            .response_append_result(&writer)
            .await
            .expect("already committed"),
        Some(done)
    );
    assert_eq!(n.read(DAILY), "other content\n");
    assert_eq!(n.identity(DAILY), returned);
    assert_eq!(n.read("moved.md"), saved);
    assert_eq!(n.identity("moved.md"), b);
    if let Some(fresh) = fresh {
        std::fs::rename(&path, &retained).expect("keep A");
        std::fs::rename(&moved, &path).expect("restore B");
        n.svc
            .append_response(fresh, "fresh".into())
            .await
            .expect("B retry");
        assert!(n.read(DAILY).starts_with(&saved));
        assert_eq!(n.read(DAILY).matches("fresh").count(), 1);
        assert_eq!(n.read("prior.md"), "other content\n");
    }
}

#[tokio::test]
async fn confirmation_retires_an_unused_selection_made_after_timeout() {
    returned_after_confirmation(false, false).await;
}

#[tokio::test]
async fn confirmation_retires_an_intervening_refusal_after_restart() {
    returned_after_confirmation(true, false).await;
}

#[tokio::test]
async fn confirmation_distinguishes_two_failed_requests_on_different_files() {
    returned_after_confirmation(true, true).await;
}

#[tokio::test]
async fn confirmation_keeps_a_new_selection_or_retry_for_the_published_file() {
    for fail in [false, true] {
        let mut n = fixture(&[(DAILY, ORIGINAL)]).await;
        let (writer, holder, edit) = timed_out(&n).await;
        let stale = interim(&n, false).await;
        late_save(&n, &holder, &edit).await;
        let fresh = on_current_file(&n, fail).await;
        let saved = n.read(DAILY);
        confirm(&n, &writer).await;
        reject_sibling(&n, &stale).await;
        if fail {
            n.restart();
        }
        n.svc
            .append_response(fresh, "fresh".into())
            .await
            .expect("B selection");
        assert!(n.read(DAILY).starts_with(&saved));
        assert_eq!(n.read(DAILY).matches("fresh").count(), 1);
    }
}

#[tokio::test]
async fn confirmation_waits_for_an_in_progress_refusal_on_the_same_path() {
    let mut n = fixture(&[(DAILY, ORIGINAL), (NOTE, ORIGINAL)]).await;
    let (writer, holder, edit) = timed_out(&n).await;
    let pending = interim(&n, false).await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let request = pending.clone();
    let svc = n.svc.clone();
    let task = tokio::spawn(async move { svc.append_response(request, "pending".into()).await });
    let later = next_rewrite(&mut rx).await;
    let path = n.vault().join(DAILY);
    let retained = n.vault().join("prior.md");
    std::fs::hard_link(&path, &retained).expect("hold A");
    late_save(&n, &holder, &edit).await;
    {
        let status = n.svc.response_append_result(&writer);
        tokio::pin!(status);
        let early = tokio::time::timeout(Duration::from_millis(100), &mut status).await;
        tokio::time::timeout(WAIT, selected(&n))
            .await
            .expect("unrelated selection");
        decline(&n, later).await;
        let result = tokio::time::timeout(WAIT, task)
            .await
            .expect("bounded")
            .expect("worker");
        assert_eq!(domain(result), NotesError::OpenUnsaved);
        assert!(early.is_err(), "confirmation raced an outstanding edit");
        tokio::time::timeout(WAIT, status)
            .await
            .expect("released")
            .expect("status")
            .expect("saved");
    }
    let saved = n.read(DAILY);
    std::fs::rename(&path, n.vault().join("moved.md")).expect("move B");
    std::fs::rename(retained, &path).expect("return A");
    n.restart();
    reject_sibling(&n, &pending).await;
    assert_eq!(n.read(DAILY), ORIGINAL);
    assert_eq!(n.read("moved.md"), saved);
}

#[tokio::test]
async fn no_confirmed_replacement_keeps_the_intervening_retry() {
    for marker in [false, true] {
        let mut n = fixture(&[(DAILY, ORIGINAL)]).await;
        let (writer, holder, edit) = timed_out(&n).await;
        let pending = interim(&n, true).await;
        let original = n.identity(DAILY).0;
        n.docs
            .journal_drop(devbox_documents::DropJournal {
                key: holder.key,
                upto_seq: 7,
                lease_id: holder.lease_id,
                origin: holder.journal_origin,
                pending_origin: None,
            })
            .await
            .expect("release fixture draft");
        if marker {
            n.write(DAILY, format!("{DRAFT}{}", edit.edits[0].text));
            confirm(&n, &writer).await;
        } else {
            assert_eq!(
                domain(n.svc.response_append_result(&writer).await),
                NotesError::AppendUncertain
            );
        }
        let saved = n.read(DAILY);
        assert_eq!(n.identity(DAILY).0, original);
        n.restart();
        n.svc
            .append_response(pending, "pending".into())
            .await
            .expect("same file");
        let body = n.read(DAILY);
        assert!(body.starts_with(&saved));
        assert_eq!(body.matches("pending").count(), 1);
    }
}
