//! Response retries after another direct save or an editor refusal.
use super::*;

#[tokio::test]
async fn existing_write_retires_the_live_daily_selection() {
    returned_daily_inode(SelectionLoss::Live, true).await;
}

#[tokio::test]
async fn existing_write_retires_the_daily_selection_after_restart() {
    returned_daily_inode(SelectionLoss::Restart, true).await;
}

#[tokio::test]
async fn existing_write_retires_the_daily_selection_after_expiry() {
    returned_daily_inode(SelectionLoss::Expiry, true).await;
}

#[tokio::test]
async fn existing_write_retires_the_daily_selection_after_pruning() {
    returned_daily_inode(SelectionLoss::RestartAfterPrune, true).await;
}

#[tokio::test]
async fn failed_existing_write_preserves_the_prior_daily_retry() {
    let mut n = fixture(&[]).await;
    let (pending, _) = daily_retry_pair(&n).await;
    let explicit = intent(&n, DAILY).await;
    n.write(DAILY, "y".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    assert!(matches!(
        domain(
            n.svc
                .append_response(explicit, "sibling-response".into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    n.write(DAILY, "keep\n");
    n.restart();
    n.svc
        .append_response(pending, "pending-response".into())
        .await
        .expect("original file");
    assert_eq!(n.read(DAILY).matches("pending-response").count(), 1);
}

async fn discard_fixture_draft(n: &Nx, holder: devbox_documents::Claimed) {
    n.docs
        .journal_drop(devbox_documents::DropJournal {
            key: holder.key,
            upto_seq: 1,
            lease_id: holder.lease_id,
            origin: holder.journal_origin,
            pending_origin: None,
        })
        .await
        .expect("discard owned draft");
}

async fn retry_once(n: &Nx, request: AppendResponseNote, text: &str) {
    let result = n
        .svc
        .append_response(request.clone(), text.into())
        .await
        .expect("same file");
    assert_eq!(
        n.svc
            .append_response(request, text.into())
            .await
            .expect("duplicate"),
        result
    );
    assert_eq!(n.read(DAILY).matches("devbox:api-response:").count(), 1);
}

async fn preflight_too_large(wire: bool, explicit: bool) {
    let mut n = fixture(&[]).await;
    if wire {
        std::sync::Arc::get_mut(&mut n.svc.s)
            .expect("owned service")
            .responses
            .rewrite_limit = Some(1);
    }
    n.write(DAILY, b"\xef\xbb\xbfkeep\r\n");
    let original = n.identity(DAILY);
    let draft = "x\n".repeat(if wire { 1 } else { 690_000 });
    let holder = n.open_note(DAILY, "holder", Some((1, &draft))).await;
    let request = if explicit {
        intent(&n, DAILY).await
    } else {
        daily_request(&n).await
    };
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let response = "y\n".repeat(20_000);
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        n.svc.append_response(request.clone(), response.clone()),
    )
    .await
    .expect("preflight");
    assert_eq!(
        domain(result),
        NotesError::TooLarge {
            limit: if wire {
                1
            } else {
                devbox_documents::NOTE_LIMIT
            }
        }
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(40), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(
        n.docs
            .edit_state(&n.svc.key(DAILY))
            .await
            .expect("state")
            .journal,
        Some((1, draft))
    );
    discard_fixture_draft(&n, holder).await;
    assert_eq!(n.identity(DAILY), original);
    n.advance(600_001);
    retry_once(&n, request, &response).await;
    assert!(
        std::fs::read(n.vault().join(DAILY))
            .expect("saved")
            .starts_with(b"\xef\xbb\xbfkeep\r\n")
    );
}

#[tokio::test]
async fn daily_encoded_limit_before_dispatch_preserves_retry_after_expiry() {
    preflight_too_large(false, false).await;
}

#[tokio::test]
async fn daily_wire_limit_before_dispatch_preserves_retry_after_expiry() {
    preflight_too_large(true, false).await;
}

enum Answer {
    Declined,
    WrongLease,
    Ambiguous,
    Timeout,
}

async fn holder_answer(answer: Answer, explicit: bool) {
    let mut n = fixture(&[(DAILY, "keep\n")]).await;
    let holder = n.open_note(DAILY, "holder", Some((1, "draft\n"))).await;
    let request = if explicit {
        intent(&n, DAILY).await
    } else {
        daily_request(&n).await
    };
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let service = n.svc.clone();
    let pending = request.clone();
    let task =
        tokio::spawn(async move { service.append_response(pending, "response".into()).await });
    let limit = Duration::from_secs(5);
    let event = tokio::time::timeout(limit, rx.recv())
        .await
        .expect("rewrite");
    let Some(devbox_core::HubMessage::Event { payload, .. }) = event else {
        panic!("rewrite event")
    };
    let rewrite: RewriteRequest = serde_json::from_str(&payload).expect("request");
    if matches!(answer, Answer::Timeout) {
        n.advance(31_000);
    } else {
        n.svc
            .rewrite_reply(RewriteReply {
                op_id: rewrite.op_id,
                key: rewrite.key,
                applied: false,
                declined_lease_id: match answer {
                    Answer::Declined => Some(rewrite.lease_id),
                    Answer::WrongLease => Some("other".into()),
                    _ => None,
                },
            })
            .await
            .expect("reply");
    }
    let first = tokio::time::timeout(limit, task)
        .await
        .expect("bounded")
        .expect("joined");
    assert_eq!(domain(first), NotesError::OpenUnsaved);
    assert_eq!(n.read(DAILY), "keep\n");
    if matches!(answer, Answer::Declined) {
        discard_fixture_draft(&n, holder).await;
        n.restart();
        retry_once(&n, request, "response").await;
    } else {
        n.restart();
        assert_eq!(
            domain(n.svc.append_response(request, "response".into()).await),
            NotesError::AppendUncertain
        );
        assert_eq!(n.read(DAILY), "keep\n");
        assert_eq!(
            n.docs
                .edit_state(&n.svc.key(DAILY))
                .await
                .expect("state")
                .journal,
            Some((1, "draft\n".into()))
        );
    }
}

#[tokio::test]
async fn daily_holder_definitive_refusal_preserves_retry_after_restart() {
    holder_answer(Answer::Declined, false).await;
}

#[tokio::test]
async fn existing_holder_definitive_refusal_preserves_retry_after_restart() {
    holder_answer(Answer::Declined, true).await;
}

#[tokio::test]
async fn daily_holder_uncertain_answers_preserve_the_attempt_and_draft() {
    for answer in [Answer::WrongLease, Answer::Ambiguous, Answer::Timeout] {
        holder_answer(answer, false).await;
    }
}

#[tokio::test]
async fn existing_write_does_not_promote_either_prior_target_to_the_new_file() {
    let n = fixture(&[(DAILY, "keep\n")]).await;
    let daily = daily_request(&n).await;
    let explicit = intent(&n, DAILY).await;
    let writer = intent(&n, DAILY).await;
    n.svc
        .append_response(writer, "existing-response".into())
        .await
        .expect("existing commit");
    let saved = n.read(DAILY);
    for old in [daily, explicit] {
        assert_eq!(
            domain(n.svc.append_response(old, "unexpected".into()).await),
            NotesError::ResponseTargetChanged
        );
    }
    assert_eq!(n.read(DAILY), saved);
    let fresh = daily_request(&n).await;
    n.svc
        .append_response(fresh, "fresh-response".into())
        .await
        .expect("fresh selection");
    let body = n.read(DAILY);
    assert!(body.starts_with(&saved));
    assert_eq!(body.matches("fresh-response").count(), 1);
}

pub(super) async fn fail_pending(n: &Nx, name: &str, pending: &AppendResponseNote) {
    n.write(name, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    let original = n.identity(name).0;
    assert!(matches!(
        domain(
            n.svc
                .append_response(pending.clone(), "pending-response".into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    let receipt = crate::response_journal::read(&n.svc.response_dir(), &pending.operation_id)
        .expect("read pending receipt")
        .expect("pending receipt");
    assert!(matches!(
        receipt.phase,
        crate::response_journal::Phase::Pending
    ));
    n.write(name, "keep\n");
    assert_eq!(n.identity(name).0, original);
}

pub(super) async fn returned_inode(
    n: &mut Nx,
    name: &str,
    pending: AppendResponseNote,
    sibling: AppendResponseNote,
    loss: SelectionLoss,
) {
    let path = n.vault().join(name);
    let prior = n.vault().join("prior.md");
    let old_inode = n.identity(name).0;
    // Hold A under another name while the sibling publishes B. This makes
    // the retired inode reappear deterministically, without allocator timing.
    std::fs::hard_link(&path, &prior).expect("retain prior fixture inode");
    let done = n
        .svc
        .append_response(sibling.clone(), "sibling-response".into())
        .await
        .expect("sibling commit");
    let saved = n.read(name);
    let committed = n.identity(name);
    assert_ne!(committed.0, old_inode);
    assert_eq!(saved.matches("sibling-response").count(), 1);
    std::fs::rename(&path, n.vault().join("moved.md")).expect("move B");
    std::fs::rename(&prior, &path).expect("return A");
    n.write(name, "later note\n");
    let returned = n.identity(name);
    assert_eq!(returned.0, old_inode);

    match loss {
        SelectionLoss::Live => (),
        SelectionLoss::Restart => n.restart(),
        SelectionLoss::Expiry => {
            n.advance(600_001);
            let _fresh = if name == DAILY {
                daily_request(n).await
            } else {
                intent(n, name).await
            };
        }
        SelectionLoss::RestartAfterPrune => {
            let dir = n.svc.response_dir();
            crate::response_journal::prune(&dir, 0, Duration::ZERO);
            assert!(
                crate::response_journal::read(&dir, &sibling.operation_id)
                    .expect("read after prune")
                    .is_none()
            );
            assert!(
                crate::response_journal::read(&dir, &pending.operation_id)
                    .expect("pending survives prune")
                    .is_some()
            );
            n.restart();
        }
    }
    assert_eq!(
        domain(
            n.svc
                .append_response(pending, "pending-response".into())
                .await
        ),
        NotesError::ResponseTargetChanged
    );
    if !matches!(loss, SelectionLoss::RestartAfterPrune) {
        assert_eq!(
            n.svc
                .response_append_result(&sibling)
                .await
                .expect("committed"),
            Some(done)
        );
    }
    assert_eq!(n.identity(name), returned);
    assert_eq!(n.read(name), "later note\n");
    assert_eq!(n.identity("moved.md"), committed);
    assert_eq!(n.read("moved.md"), saved);
}

const ORDINARY: &str = "project/weekly.md";

async fn existing_pending_after_save(name: &str, daily_writer: bool, loss: SelectionLoss) {
    let mut n = fixture(&[(name, "keep\n")]).await;
    let pending = intent(&n, name).await;
    let sibling = if daily_writer {
        daily_request(&n).await
    } else {
        intent(&n, name).await
    };
    fail_pending(&n, name, &pending).await;
    returned_inode(&mut n, name, pending, sibling, loss).await;
}

#[tokio::test]
async fn existing_pending_after_daily_write_live() {
    existing_pending_after_save(DAILY, true, SelectionLoss::Live).await;
}

#[tokio::test]
async fn existing_pending_after_daily_write_expired() {
    existing_pending_after_save(DAILY, true, SelectionLoss::Expiry).await;
}

#[tokio::test]
async fn existing_pending_after_daily_write_restarted() {
    existing_pending_after_save(DAILY, true, SelectionLoss::Restart).await;
}

#[tokio::test]
async fn existing_pending_after_daily_write_pruned() {
    existing_pending_after_save(DAILY, true, SelectionLoss::RestartAfterPrune).await;
}

#[tokio::test]
async fn existing_pending_after_existing_write_live() {
    existing_pending_after_save(DAILY, false, SelectionLoss::Live).await;
}

#[tokio::test]
async fn existing_pending_after_existing_write_expired() {
    existing_pending_after_save(DAILY, false, SelectionLoss::Expiry).await;
}

#[tokio::test]
async fn existing_pending_after_existing_write_restarted() {
    existing_pending_after_save(DAILY, false, SelectionLoss::Restart).await;
}

#[tokio::test]
async fn existing_pending_after_existing_write_pruned() {
    existing_pending_after_save(DAILY, false, SelectionLoss::RestartAfterPrune).await;
}

#[tokio::test]
async fn existing_pending_after_ordinary_note_write_live() {
    existing_pending_after_save(ORDINARY, false, SelectionLoss::Live).await;
}

#[tokio::test]
async fn existing_pending_after_ordinary_note_write_expired() {
    existing_pending_after_save(ORDINARY, false, SelectionLoss::Expiry).await;
}

#[tokio::test]
async fn existing_pending_after_ordinary_note_write_restarted() {
    existing_pending_after_save(ORDINARY, false, SelectionLoss::Restart).await;
}

#[tokio::test]
async fn existing_pending_after_ordinary_note_write_pruned() {
    existing_pending_after_save(ORDINARY, false, SelectionLoss::RestartAfterPrune).await;
}

#[tokio::test]
async fn failed_existing_write_restores_only_its_own_retry_after_a_new_publication() {
    let mut n = fixture(&[(DAILY, "keep\n")]).await;
    let stale = intent(&n, DAILY).await;
    fail_pending(&n, DAILY, &stale).await;
    let path = n.vault().join(DAILY);
    let held = n.vault().join("prior.md");
    std::fs::hard_link(&path, &held).expect("hold A");
    let published = daily_request(&n).await;
    n.svc
        .append_response(published, "published".into())
        .await
        .expect("publish B");
    let saved = n.read(DAILY);
    std::fs::rename(&path, n.vault().join("moved.md")).expect("move B");
    std::fs::rename(held, &path).expect("return A");
    let explicit = intent(&n, DAILY).await;
    fail_pending(&n, DAILY, &explicit).await;
    n.write(DAILY, "shortened\n");
    n.restart();
    assert_eq!(
        domain(
            n.svc
                .append_response(stale, "pending-response".into())
                .await
        ),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read(DAILY), "shortened\n");
    retry_once(&n, explicit, "pending-response").await;
    assert!(n.read(DAILY).starts_with("shortened\n"));
    assert_eq!(n.read("moved.md"), saved);
}

#[tokio::test]
async fn existing_pending_on_an_ordinary_note_survives_in_place_edits_and_restart() {
    let mut n = fixture(&[(ORDINARY, "keep\n")]).await;
    let pending = intent(&n, ORDINARY).await;
    fail_pending(&n, ORDINARY, &pending).await;
    n.write(ORDINARY, "external edit\n");
    n.restart();
    let retry = || {
        n.svc
            .append_response(pending.clone(), "pending-response".into())
    };
    let (one, two) = tokio::join!(retry(), retry());
    assert_eq!(one.expect("first retry"), two.expect("second retry"));
    let body = n.read(ORDINARY);
    assert!(body.starts_with("external edit\n"));
    assert_eq!(body.matches("pending-response").count(), 1);
}

#[tokio::test]
async fn existing_preflight_limits_preserve_retry_after_expiry() {
    for wire in [false, true] {
        preflight_too_large(wire, true).await;
    }
}

#[tokio::test]
async fn existing_legacy_pending_without_proof_requires_reselection_after_restart() {
    let mut n = fixture(&[(DAILY, "keep\n")]).await;
    let pending = intent(&n, DAILY).await;
    fail_pending(&n, DAILY, &pending).await;
    reject_unproven_pending(&mut n, pending).await;
}

#[tokio::test]
async fn existing_selection_waits_for_an_in_flight_direct_save_on_the_same_note() {
    use tokio::time::timeout;
    let mut n = fixture(&[(ORDINARY, "keep\n"), (DAILY, "day\n")]).await;
    let writer = intent(&n, ORDINARY).await;
    let gate = pause_first_write(&mut n);
    let svc = n.svc.clone();
    let task = tokio::spawn(async move { svc.append_response(writer, "first".into()).await });
    let limit = Duration::from_secs(5);
    timeout(limit, gate.wait())
        .await
        .expect("before publication");
    let selected = intent(&n, ORDINARY);
    tokio::pin!(selected);
    let early = timeout(Duration::from_millis(100), &mut selected).await;
    timeout(limit, intent(&n, DAILY)).await.expect("other path");
    timeout(limit, async {
        gate.wait().await;
        task.await.expect("worker").expect("first write");
    })
    .await
    .expect("released");
    assert!(
        early.is_err(),
        "selection bound to the soon-to-be replaced file"
    );
    let fresh = timeout(limit, selected)
        .await
        .expect("selection after publication");
    n.svc
        .append_response(fresh, "second".into())
        .await
        .expect("fresh selection");
    let body = n.read(ORDINARY);
    assert_eq!(body.matches("first").count(), 1);
    assert_eq!(body.matches("second").count(), 1);
    assert_eq!(n.read(DAILY), "day\n");
}
