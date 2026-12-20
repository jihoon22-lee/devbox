//! Response-to-note admission and target identity, using an owned vault.
use crate::fixture::*;
use crate::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
async fn intent(n: &Nx, target: ResponseNoteTarget) -> AppendResponseNote {
    let selected = n
        .svc
        .select_response_target(SelectResponseNote { target })
        .await
        .expect("select");
    AppendResponseNote {
        history_id: id(),
        selection: selected.selection,
        operation_id: id(),
    }
}
fn existing(path: &str) -> ResponseNoteTarget {
    ResponseNoteTarget::Existing { path: path.into() }
}

#[tokio::test]
async fn response_note_admission_accepts_more_than_the_command_limit() {
    let n = fixture(&[]).await;
    let text = "a".repeat(64 * 1024 + 1);
    assert!(devbox_core::input::validate_command_text(&text).is_err());
    let p = intent(&n, ResponseNoteTarget::Daily).await;
    let result = n
        .svc
        .append_response(p, text.clone())
        .await
        .expect("note admission");
    assert!(n.read(&result.path).contains(&text));
    assert_eq!(
        domain(
            n.svc
                .append(AppendNote {
                    target: AppendTarget::Inbox,
                    text,
                    format: AppendFormat::Plain
                })
                .await
        ),
        NotesError::InvalidInput
    );
}

#[tokio::test]
async fn response_note_target_can_identify_an_existing_note() {
    let n = fixture(&[("chosen.md", "keep\n"), ("other.md", "other\n")]).await;
    let target: ResponseNoteTarget =
        serde_json::from_str(r#"{"kind":"existing","path":"chosen.md"}"#).expect("typed target");
    let p = intent(&n, target).await;
    let result = n
        .svc
        .append_response(p, "response body".into())
        .await
        .expect("append");
    assert_eq!(result.path, "chosen.md");
    assert!(n.read("chosen.md").starts_with("keep\n"));
    assert_eq!(n.read("other.md"), "other\n");
}

#[tokio::test]
async fn selected_missing_or_replaced_note_is_not_created_or_adopted() {
    let n = fixture(&[("chosen.md", "original\n")]).await;
    let p = intent(&n, existing("chosen.md")).await;
    std::fs::rename(n.vault().join("chosen.md"), n.vault().join("moved.md")).expect("rename");
    assert_eq!(
        domain(n.svc.append_response(p.clone(), "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert!(!n.vault().join("chosen.md").exists());
    n.write("chosen.md", "replacement\n");
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("chosen.md"), "replacement\n");
}

#[tokio::test]
async fn target_deleted_between_cas_read_and_write_is_not_recreated() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    let p = intent(&n, existing("chosen.md")).await;
    let path = n.vault().join("chosen.md");
    *n.svc.s.after_read.lock().expect("hook") = Some(Arc::new(move || {
        let _ = std::fs::remove_file(&path);
    }));
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert!(!n.vault().join("chosen.md").exists());
}

#[tokio::test]
async fn external_content_change_is_preserved_by_the_existing_cas_retry() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    let p = intent(&n, existing("chosen.md")).await;
    let path = n.vault().join("chosen.md");
    let fired = AtomicBool::new(false);
    *n.svc.s.after_read.lock().expect("hook") = Some(Arc::new(move || {
        if !fired.swap(true, Ordering::SeqCst) {
            std::fs::write(&path, "keep\nexternal\n").expect("edit");
        }
    }));
    n.svc
        .append_response(p, "response".into())
        .await
        .expect("CAS retry");
    let text = n.read("chosen.md");
    assert!(text.starts_with("keep\nexternal\n"));
    assert_eq!(text.matches("devbox:api-response:").count(), 1);
}

#[tokio::test]
async fn forged_outside_alias_and_expired_selections_refuse_before_writing() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    for path in [
        "../outside.md",
        "/tmp/outside.md",
        "source.rs",
        ".trash/note.md",
    ] {
        assert!(
            n.svc
                .select_response_target(SelectResponseNote {
                    target: existing(path)
                })
                .await
                .is_err()
        );
    }
    std::os::unix::fs::symlink(n.vault().join("chosen.md"), n.vault().join("alias.md"))
        .expect("owned alias");
    assert!(
        n.svc
            .select_response_target(SelectResponseNote {
                target: existing("alias.md")
            })
            .await
            .is_err()
    );
    let mut p = intent(&n, existing("chosen.md")).await;
    p.selection = id();
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    let p = intent(&n, existing("chosen.md")).await;
    n.advance(600_001);
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("chosen.md"), "keep\n");
}

#[tokio::test]
async fn response_admission_and_serialized_note_limits_preserve_bom_crlf() {
    let n = fixture(&[]).await;
    n.write("chosen.md", b"\xef\xbb\xbfkeep\r\n");
    let p = intent(&n, existing("chosen.md")).await;
    n.svc
        .append_response(p, "한글\n본문".into())
        .await
        .expect("append");
    let bytes = std::fs::read(n.vault().join("chosen.md")).expect("bytes");
    assert!(bytes.starts_with(b"\xef\xbb\xbfkeep\r\n"));
    assert!(
        !String::from_utf8(bytes)
            .expect("utf8")
            .replace("\r\n", "")
            .contains('\n')
    );
    let p = intent(&n, existing("chosen.md")).await;
    assert_eq!(
        domain(
            n.svc
                .append_response(p, "x".repeat(crate::response_append::RESPONSE_LIMIT + 1))
                .await
        ),
        NotesError::InvalidInput
    );
    let p = intent(&n, existing("chosen.md")).await;
    assert_eq!(
        domain(n.svc.append_response(p, "bad\0body".into()).await),
        NotesError::InvalidInput
    );
    n.write("maximum.md", "");
    let p = intent(&n, existing("maximum.md")).await;
    let maximum = "x".repeat(crate::response_append::RESPONSE_LIMIT);
    n.svc
        .append_response(p, maximum.clone())
        .await
        .expect("full bounded admission");
    assert!(n.read("maximum.md").contains(&maximum));
    n.write(
        "full.md",
        "x".repeat(devbox_documents::NOTE_LIMIT as usize - 10),
    );
    let p = intent(&n, existing("full.md")).await;
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::TooLarge {
            limit: devbox_documents::NOTE_LIMIT
        }
    );
    assert_eq!(
        n.read("full.md").len(),
        devbox_documents::NOTE_LIMIT as usize - 10
    );
}

#[tokio::test]
async fn repeated_intent_is_once_and_fresh_intent_can_append_the_same_response_again() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    let p = intent(&n, existing("chosen.md")).await;
    let one = n
        .svc
        .append_response(p.clone(), "response".into())
        .await
        .expect("first");
    assert_eq!(
        n.svc
            .append_response(p.clone(), "response".into())
            .await
            .expect("retry"),
        one
    );
    let mut forged = p.clone();
    forged.history_id = id();
    assert_eq!(
        domain(n.svc.response_append_result(&forged).await),
        NotesError::AppendOperationMismatch
    );
    let mut fresh = intent(&n, existing("chosen.md")).await;
    fresh.history_id = p.history_id;
    n.svc
        .append_response(fresh, "response".into())
        .await
        .expect("new intent");
    assert_eq!(
        n.read("chosen.md").matches("devbox:api-response:").count(),
        2
    );
}

#[tokio::test]
async fn a_replaced_receipt_fifo_is_refused_without_waiting_or_reappending() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    let p = intent(&n, existing("chosen.md")).await;
    n.svc
        .append_response(p.clone(), "response".into())
        .await
        .expect("first");
    let path = n
        .svc
        .s
        .rename_dir
        .join("response-appends")
        .join(format!("{}.json", p.operation_id));
    std::fs::remove_file(&path).expect("owned receipt");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("owned FIFO")
            .success()
    );
    let result = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        n.svc.response_append_result(&p),
    )
    .await
    .expect("nonblocking receipt read");
    assert!(result.is_err());
    assert_eq!(
        n.read("chosen.md").matches("devbox:api-response:").count(),
        1
    );
}

const DAILY: &str = "daily/2026-10-22.md";

#[tokio::test]
async fn daily_selection_during_creation_follows_the_first_response_write() {
    let n = fixture(&[]).await;
    let first = intent(&n, ResponseNoteTarget::Daily).await;
    // Fix the interleaving where ensure_daily has published the template, but
    // the first response has not replaced it yet.
    let daily = n.svc.ensure_daily("2026-10-22").await.expect("template");
    assert!(daily.created);
    let second = intent(&n, ResponseNoteTarget::Daily).await;
    let template = n.identity(DAILY).0;
    n.svc
        .append_response(first, "first-response".into())
        .await
        .expect("first response");
    assert_ne!(n.identity(DAILY).0, template);
    n.svc
        .append_response(second, "second-response".into())
        .await
        .expect("selection made on the template");
    let body = n.read(DAILY);
    assert_eq!(body.matches("first-response").count(), 1);
    assert_eq!(body.matches("second-response").count(), 1);
}

#[tokio::test]
async fn daily_selections_on_an_existing_note_survive_concurrent_response_writes() {
    let n = fixture(&[(DAILY, "keep\n")]).await;
    let mut requests = Vec::new();
    for _ in 0..4 {
        requests.push(intent(&n, ResponseNoteTarget::Daily).await);
    }
    let mut tasks = Vec::new();
    for (i, request) in requests.into_iter().enumerate() {
        let svc = n.svc.clone();
        tasks.push(tokio::spawn(async move {
            svc.append_response(request, format!("daily-response-{i}"))
                .await
        }));
    }
    for task in tasks {
        assert_eq!(task.await.expect("join").expect("serialized").path, DAILY);
    }
    let body = n.read(DAILY);
    assert!(body.starts_with("keep\n"));
    for i in 0..4 {
        assert_eq!(body.matches(&format!("daily-response-{i}")).count(), 1);
    }
}

#[tokio::test]
async fn daily_selections_reject_a_move_or_replacement_after_the_first_response() {
    for replace in [false, true] {
        let n = fixture(&[]).await;
        let first = intent(&n, ResponseNoteTarget::Daily).await;
        let second = intent(&n, ResponseNoteTarget::Daily).await;
        n.svc
            .append_response(first, "first-response".into())
            .await
            .expect("create daily");
        let saved = n.read(DAILY);
        std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move");
        if replace {
            n.write(DAILY, &saved);
        }
        assert_eq!(
            domain(
                n.svc
                    .append_response(second, "second-response".into())
                    .await
            ),
            NotesError::ResponseTargetChanged
        );
        assert_eq!(n.read("moved.md"), saved);
        assert_eq!(n.vault().join(DAILY).exists(), replace);
        if replace {
            assert_eq!(n.read(DAILY), saved);
        }
    }
}

#[tokio::test]
async fn daily_response_write_does_not_retarget_other_selections() {
    let n = fixture(&[(DAILY, "original\n")]).await;
    let stale = intent(&n, ResponseNoteTarget::Daily).await;
    std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move");
    assert_eq!(
        domain(
            n.svc
                .append_response(stale.clone(), "unexpected".into())
                .await
        ),
        NotesError::ResponseTargetChanged
    );
    n.write(DAILY, "replacement\n");
    let explicit = intent(&n, existing(DAILY)).await;
    let fresh = intent(&n, ResponseNoteTarget::Daily).await;
    n.svc
        .append_response(fresh, "first-response".into())
        .await
        .expect("fresh daily response");
    let saved = n.read(DAILY);
    for request in [stale, explicit] {
        assert_eq!(
            domain(n.svc.append_response(request, "unexpected".into()).await),
            NotesError::ResponseTargetChanged
        );
    }
    assert_eq!(n.read(DAILY), saved);
    assert_eq!(n.read("moved.md"), "original\n");
}

#[tokio::test]
async fn daily_pending_retry_follows_only_the_committed_internal_write() {
    let mut n = fixture(&[(DAILY, "keep\n")]).await;
    let pending = intent(&n, ResponseNoteTarget::Daily).await;
    let first = intent(&n, ResponseNoteTarget::Daily).await;
    n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    assert!(matches!(
        domain(
            n.svc
                .append_response(pending.clone(), "pending".into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    n.write(DAILY, "keep\n");
    n.svc
        .append_response(first, "other-response".into())
        .await
        .expect("internal write");
    let saved = n
        .svc
        .append_response(pending.clone(), "pending".into())
        .await
        .expect("retry pending");
    n.restart();
    assert_eq!(
        n.svc
            .response_append_result(&pending)
            .await
            .expect("receipt"),
        Some(saved)
    );
    assert_eq!(n.read(DAILY).matches("pending").count(), 1);
}

async fn daily_pending_after_selection_loss(restart: bool, replace: bool) {
    let mut n = fixture(&[]).await;
    let pending = intent(&n, ResponseNoteTarget::Daily).await;
    let first = intent(&n, ResponseNoteTarget::Daily).await;
    n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    assert!(matches!(
        domain(
            n.svc
                .append_response(pending.clone(), "pending".into())
                .await
        ),
        NotesError::TooLarge { .. }
    ));
    n.write(DAILY, "keep\n");
    n.svc
        .append_response(first, "other-response".into())
        .await
        .expect("other write");
    let saved = n.read(DAILY);
    std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move");
    if replace {
        n.write(DAILY, "unrelated\n");
    }
    if restart {
        n.restart();
    } else {
        n.advance(600_001);
        let _fresh = intent(&n, ResponseNoteTarget::Daily).await;
    }
    assert_eq!(
        domain(n.svc.append_response(pending, "pending".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("moved.md"), saved);
    assert_eq!(n.vault().join(DAILY).exists(), replace);
    if replace {
        assert_eq!(n.read(DAILY), "unrelated\n");
    }
}

#[tokio::test]
async fn daily_unbound_pending_rejects_a_replacement_after_restart() {
    daily_pending_after_selection_loss(true, true).await;
}

#[tokio::test]
async fn daily_unbound_pending_rejects_a_deleted_path_after_expiry() {
    daily_pending_after_selection_loss(false, false).await;
}

async fn daily_template_moved_before_write(replace: bool) {
    let n = fixture(&[]).await;
    let first = intent(&n, ResponseNoteTarget::Daily).await;
    let second = intent(&n, ResponseNoteTarget::Daily).await;
    let daily = n.vault().join(DAILY);
    let moved = n.vault().join("moved.md");
    let fired = AtomicBool::new(false);
    *n.svc.s.after_read.lock().expect("hook") = Some(Arc::new(move || {
        if !fired.swap(true, Ordering::SeqCst) {
            std::fs::rename(&daily, &moved).expect("move template");
            if replace {
                std::fs::write(&daily, "unrelated\n").expect("replace template");
            }
        }
    }));
    for p in [first, second] {
        assert_eq!(
            domain(n.svc.append_response(p, "unexpected".into()).await),
            NotesError::ResponseTargetChanged
        );
    }
    assert!(!n.read("moved.md").contains("unexpected"));
    assert_eq!(n.vault().join(DAILY).exists(), replace);
    if replace {
        assert_eq!(n.read(DAILY), "unrelated\n");
    }
}

#[tokio::test]
async fn daily_unbound_selection_does_not_adopt_a_replaced_template() {
    daily_template_moved_before_write(true).await;
}

#[tokio::test]
async fn daily_unbound_selection_does_not_recreate_a_moved_template() {
    daily_template_moved_before_write(false).await;
}

#[tokio::test]
async fn daily_retry_without_a_recorded_file_or_live_selection_requires_reselection() {
    let mut n = fixture(&[("templates/daily.md", "bad\0template")]).await;
    let p = intent(&n, ResponseNoteTarget::Daily).await;
    assert!(matches!(
        domain(n.svc.append_response(p.clone(), "pending".into()).await),
        NotesError::InvalidTemplate { .. }
    ));
    assert!(!n.vault().join(DAILY).exists());
    n.restart();
    n.write(DAILY, "unrelated\n");
    assert_eq!(
        domain(n.svc.append_response(p, "pending".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read(DAILY), "unrelated\n");
}

#[tokio::test]
async fn daily_retry_after_restart_accepts_the_same_file_seen_on_the_first_attempt() {
    let mut n = fixture(&[]).await;
    let p = intent(&n, ResponseNoteTarget::Daily).await;
    n.write(DAILY, "x".repeat(devbox_documents::NOTE_LIMIT as usize - 1));
    assert!(matches!(
        domain(n.svc.append_response(p.clone(), "pending".into()).await),
        NotesError::TooLarge { .. }
    ));
    let retry = crate::response_journal::read(&n.svc.response_dir(), &p.operation_id)
        .expect("read")
        .expect("pending receipt");
    assert!(matches!(
        retry.phase,
        crate::response_journal::Phase::Pending
    ));
    assert_eq!(
        serde_json::to_value(retry).expect("receipt")["target"]["file_ino"],
        n.identity(DAILY).0.to_string()
    );
    n.write(DAILY, "keep\n");
    n.restart();
    n.svc
        .append_response(p, "pending".into())
        .await
        .expect("retry on unchanged identity");
    assert!(n.read(DAILY).starts_with("keep\n"));
    assert_eq!(n.read(DAILY).matches("pending").count(), 1);
}

#[tokio::test]
async fn daily_unbound_selection_keeps_the_file_seen_by_a_sibling_selection() {
    let n = fixture(&[]).await;
    let p = intent(&n, ResponseNoteTarget::Daily).await;
    n.write(DAILY, "original\n");
    let _sibling = intent(&n, ResponseNoteTarget::Daily).await;
    std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move");
    n.write(DAILY, "unrelated\n");
    assert_eq!(
        domain(n.svc.append_response(p, "unexpected".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("moved.md"), "original\n");
    assert_eq!(n.read(DAILY), "unrelated\n");
}
