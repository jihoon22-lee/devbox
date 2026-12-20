//! Response-specific preflight must run before a dirty holder receives any rewrite.
use crate::fixture::*;
use crate::*;
use std::time::Duration;
async fn intent(n: &Nx, path: &str) -> AppendResponseNote {
    let target = n
        .svc
        .select_response_target(SelectResponseNote {
            target: ResponseNoteTarget::Existing { path: path.into() },
        })
        .await
        .expect("selected");
    AppendResponseNote {
        history_id: "b".repeat(32),
        selection: target.selection,
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    }
}
#[tokio::test]
async fn oversized_crlf_bom_rewrite_leaves_dirty_buffer_and_disk_untouched_without_a_request() {
    let n = fixture(&[]).await;
    n.write("chosen.md", b"\xef\xbb\xbfkeep\r\n");
    let draft = "x\n".repeat(690_000);
    let _holder = n.open_note("chosen.md", "owner", Some((1, &draft))).await;
    let p = intent(&n, "chosen.md").await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let result = n.svc.append_response(p, "y\n".repeat(20_000)).await;
    assert_eq!(
        domain(result),
        NotesError::TooLarge {
            limit: devbox_documents::NOTE_LIMIT
        }
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read(n.vault().join("chosen.md")).expect("disk"),
        b"\xef\xbb\xbfkeep\r\n"
    );
    assert_eq!(
        n.svc
            .s
            .docs
            .edit_state(&n.svc.key("chosen.md"))
            .await
            .expect("state")
            .journal
            .map(|(_, text)| text),
        Some(draft)
    );
}
#[tokio::test]
async fn a_recovery_draft_without_a_holder_is_never_written_behind() {
    let mut n = fixture(&[("chosen.md", "keep\n")]).await;
    let _holder = n
        .open_note("chosen.md", "owner", Some((1, "keep\nunsaved\n")))
        .await;
    n.restart();
    let p = intent(&n, "chosen.md").await;
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::OpenUnsaved
    );
    assert_eq!(n.read("chosen.md"), "keep\n");
}
#[tokio::test]
async fn a_replaced_vault_rejects_the_old_selection_even_at_the_same_path() {
    let n = fixture(&[("chosen.md", "keep\n")]).await;
    let p = intent(&n, "chosen.md").await;
    std::fs::rename(n.vault(), n.home.join("old-notes")).expect("owned rename");
    n.write("chosen.md", "replacement\n");
    assert_eq!(
        domain(n.svc.append_response(p, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("chosen.md"), "replacement\n");
}

#[tokio::test]
async fn unrelated_response_append_does_not_wait_on_a_dirty_window_timeout() {
    let n = fixture(&[("dirty.md", "keep\n"), ("clean.md", "clean\n")]).await;
    let _holder = n
        .open_note("dirty.md", "owner", Some((1, "keep\nunsaved\n")))
        .await;
    let dirty_p = intent(&n, "dirty.md").await;
    let clean_p = intent(&n, "clean.md").await;
    let mut rx = n.hub.subscribe("notes.rewrite_request");
    let svc = n.svc.clone();
    let blocked = tokio::spawn(async move { svc.append_response(dirty_p, "resp-1".into()).await });
    // Wait until the first append has dispatched its rewrite request and is parked waiting.
    let _req = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("rewrite request sent")
        .expect("hub message");
    // A second operation on another note and its status check must not wait behind the 30s lock.
    let before = tokio::time::timeout(
        Duration::from_secs(2),
        n.svc.response_append_result(&clean_p),
    )
    .await
    .expect("result check did not block")
    .expect("ok");
    assert!(before.is_none());
    let done = tokio::time::timeout(
        Duration::from_secs(2),
        n.svc.append_response(clean_p, "resp-2".into()),
    )
    .await
    .expect("clean append did not block")
    .expect("appended");
    assert_eq!(done.path, "clean.md");
    assert!(n.read("clean.md").contains("resp-2"));
    n.now.fetch_add(
        crate::rename::REPLY_WAIT_MS,
        std::sync::atomic::Ordering::SeqCst,
    );
    assert_eq!(
        domain(blocked.await.expect("join")),
        NotesError::OpenUnsaved
    );
}

#[tokio::test]
async fn concurrent_appends_to_the_same_daily_note_serialize_without_conflict() {
    let n = fixture(&[]).await;
    let mut joins = Vec::new();
    for i in 0..4 {
        let target = n
            .svc
            .select_response_target(SelectResponseNote {
                target: ResponseNoteTarget::Daily,
            })
            .await
            .expect("selected");
        let p = AppendResponseNote {
            history_id: "c".repeat(32),
            selection: target.selection,
            operation_id: uuid::Uuid::new_v4().simple().to_string(),
        };
        let svc = n.svc.clone();
        joins.push(tokio::spawn(async move {
            svc.append_response(p, format!("daily-resp-{i}")).await
        }));
    }
    let mut path = None;
    for j in joins {
        let res = j.await.expect("join").expect("serialized append succeeds");
        path = Some(res.path);
    }
    let body = n.read(path.as_deref().expect("daily path"));
    for i in 0..4 {
        assert!(body.contains(&format!("daily-resp-{i}")), "{body}");
    }
}

const DAILY: &str = "daily/2026-10-22.md";

async fn daily_request(n: &Nx) -> AppendResponseNote {
    let selected = n
        .svc
        .select_response_target(SelectResponseNote {
            target: ResponseNoteTarget::Daily,
        })
        .await
        .expect("daily selection");
    AppendResponseNote {
        history_id: "c".repeat(32),
        selection: selected.selection,
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    }
}

async fn lose_daily_create(n: &mut Nx) -> (AppendResponseNote, AppendResponseNote) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let first = daily_request(n).await;
    let waiting = daily_request(n).await;
    // Template rendering asks for the PC name between the read and exclusive create.
    let path = n.vault().join(DAILY);
    std::fs::create_dir_all(n.vault().join("daily")).expect("daily folder");
    let fired = AtomicBool::new(false);
    Arc::get_mut(&mut n.svc.s).expect("owned service").pc = Arc::new(move || {
        if !fired.swap(true, Ordering::SeqCst) {
            std::fs::write(&path, "other writer\n").expect("racing fixture create");
        }
        Box::pin(async { "desk".into() })
    });
    assert_eq!(
        domain(
            n.svc
                .append_response(first.clone(), "response".into())
                .await
        ),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read(DAILY), "other writer\n");
    (first, waiting)
}

#[tokio::test]
async fn daily_create_race_retry_requires_a_new_selection() {
    let mut n = fixture(&[]).await;
    let (first, _) = lose_daily_create(&mut n).await;
    std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move");
    n.write(DAILY, "later note\n");
    assert_eq!(
        domain(
            n.svc
                .append_response(first.clone(), "response".into())
                .await
        ),
        NotesError::ResponseTargetChanged
    );
    let fresh = daily_request(&n).await;
    assert_eq!(
        domain(n.svc.append_response(first, "response".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read("moved.md"), "other writer\n");
    assert_eq!(n.read(DAILY), "later note\n");
    n.svc
        .append_response(fresh, "fresh".into())
        .await
        .expect("new selection");
    assert!(n.read(DAILY).starts_with("later note\n"));
    assert_eq!(n.read(DAILY).matches("fresh").count(), 1);
}

#[tokio::test]
async fn daily_create_race_does_not_attach_a_waiting_selection_to_the_winner() {
    let mut n = fixture(&[]).await;
    let (_, waiting) = lose_daily_create(&mut n).await;
    assert_eq!(
        domain(n.svc.append_response(waiting, "waiting".into()).await),
        NotesError::ResponseTargetChanged
    );
    assert_eq!(n.read(DAILY), "other writer\n");
}

#[tokio::test]
async fn daily_create_race_keeps_a_previously_identified_daily_selection() {
    let mut n = fixture(&[(DAILY, "original\n")]).await;
    let pinned = daily_request(&n).await;
    let daily = n.vault().join(DAILY);
    let original = n.vault().join("original.md");
    std::fs::rename(&daily, &original).expect("move original");
    let _ = lose_daily_create(&mut n).await;
    std::fs::rename(&daily, n.vault().join("other.md")).expect("move other");
    std::fs::rename(original, &daily).expect("restore original");
    n.svc
        .append_response(pinned, "kept".into())
        .await
        .expect("same file");
    assert!(n.read(DAILY).starts_with("original\n"));
    assert_eq!(n.read(DAILY).matches("kept").count(), 1);
    assert_eq!(n.read("other.md"), "other writer\n");
}

#[tokio::test]
async fn same_content_replacement_after_validation_stops_both_daily_responses() {
    moved_daily_responses(false).await;
}

#[tokio::test]
async fn redirected_path_after_validation_stops_both_daily_responses() {
    moved_daily_responses(true).await;
}

async fn moved_daily_responses(link_to_moved: bool) {
    use crate::response_journal::{self, Phase};
    use devbox_protocol::Fail;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::Barrier;

    let mut n = fixture(&[(DAILY, "same\n")]).await;
    let original = n.identity(DAILY);
    let first = daily_request(&n).await;
    let second = daily_request(&n).await;
    let gate = Arc::new(Barrier::new(2));
    let pause = gate.clone();
    let once = AtomicBool::new(true);
    let service = Arc::get_mut(&mut n.svc.s).expect("owned service");
    service.responses.before_write = Some(Arc::new(move || {
        let pause = pause.clone();
        let wait = once.swap(false, Ordering::SeqCst);
        Box::pin(async move {
            if wait {
                pause.wait().await;
                pause.wait().await;
            }
        })
    }));
    let start = |request, text: &'static str| {
        let svc = n.svc.clone();
        tokio::spawn(async move { svc.append_response(request, text.into()).await })
    };
    let a = start(first.clone(), "first");
    let limit = Duration::from_secs(5);
    tokio::time::timeout(limit, gate.wait())
        .await
        .expect("first validated");
    let b = start(second.clone(), "second");
    let dir = n.svc.response_dir();
    tokio::time::timeout(limit, async {
        while response_journal::read(&dir, &second.operation_id)
            .expect("receipt")
            .is_none()
        {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("second queued");
    std::fs::rename(n.vault().join(DAILY), n.vault().join("moved.md")).expect("move original");
    if link_to_moved {
        std::os::unix::fs::symlink(n.vault().join("moved.md"), n.vault().join(DAILY))
            .expect("link to the moved fixture note");
    } else {
        n.write(DAILY, "same\n");
    }
    let replacement = n.identity(DAILY);
    assert_eq!(original.0 == replacement.0, link_to_moved);
    let (a, b) = tokio::time::timeout(limit, async {
        gate.wait().await;
        tokio::join!(a, b)
    })
    .await
    .expect("both response workers finished");
    let (a, b) = (a.expect("first joined"), b.expect("second joined"));
    assert!(
        matches!(a, Err(Fail::Domain(NotesError::ResponseTargetChanged)))
            && matches!(b, Err(Fail::Domain(NotesError::ResponseTargetChanged))),
        "unexpected success for first={}, second={}",
        a.is_ok(),
        b.is_ok()
    );
    n.restart();
    for (request, text) in [(first, "first"), (second, "second")] {
        let receipt = response_journal::read(&dir, &request.operation_id)
            .expect("read")
            .expect("pending");
        assert!(matches!(receipt.phase, Phase::Pending));
        assert_eq!(
            domain(n.svc.append_response(request, text.into()).await),
            NotesError::ResponseTargetChanged
        );
    }
    assert_eq!(n.vault().join(DAILY).is_symlink(), link_to_moved);
    assert_eq!(n.identity("moved.md"), original);
    assert_eq!(n.identity(DAILY), replacement);
    assert_eq!(n.read("moved.md"), "same\n");
    assert_eq!(n.read(DAILY), "same\n");
}
