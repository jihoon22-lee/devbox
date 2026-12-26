//! `notes.insert` over an owned vault: once however often it is asked for, into the note that was
//! shown, and "not known" when the note file does not tell.
use crate::fixture::*;
use crate::insert::InsertIntent;
use crate::response_journal::{self, Phase, Receipt};
use crate::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const NOTE: &str = "ops/web.md";
const TEXT: &str = "출처: web · 2026-10-22 09:30\n\n```text\none line\n```";
const WAIT: Duration = Duration::from_secs(5);

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn request(n: &Nx, target: InsertTarget, text: &str) -> InsertNote {
    use std::os::unix::fs::MetadataExt;
    let root = n.vault().canonicalize().expect("vault");
    let meta = root.metadata().expect("vault metadata");
    InsertNote {
        vault: crate::insert::vault_key(&root, meta.dev(), meta.ino()),
        check_only: false,
        target,
        text: text.into(),
        operation_id: id(),
    }
}
/// The note as the user sees it now.
async fn shown(n: &Nx, path: &str) -> InsertTarget {
    let note = n.svc.read(NotePath { path: path.into() }).await;
    InsertTarget::Existing {
        path: path.into(),
        rev: note.expect("shown note").rev,
    }
}
fn new_note(folder: &str, title: &str) -> InsertTarget {
    InsertTarget::New {
        folder: folder.into(),
        title: title.into(),
        template: None,
    }
}
async fn insert(n: &Nx, p: &InsertNote) -> R<InsertedNote> {
    n.svc
        .insert(p.clone(), |_| std::future::ready(Ok(())))
        .await
}
/// Asks again where the earlier attempt alone decides: the text must not be checked again.
async fn ask_again(n: &Nx, p: &InsertNote) -> R<InsertedNote> {
    n.svc
        .insert(p.clone(), |_| async {
            panic!("the text was checked again")
        })
        .await
}
fn start(n: &Nx, p: &InsertNote) -> tokio::task::JoinHandle<R<InsertedNote>> {
    let (svc, p) = (n.svc.clone(), p.clone());
    tokio::spawn(async move { svc.insert(p, |_| std::future::ready(Ok(()))).await })
}
fn receipts(n: &Nx) -> PathBuf {
    n.svc.s.rename_dir.join("inserts")
}
fn receipt(n: &Nx, p: &InsertNote) -> Option<Receipt<InsertIntent>> {
    response_journal::read_as(&receipts(n), &p.operation_id).expect("read receipt")
}
fn is_pending(n: &Nx, p: &InsertNote) -> bool {
    matches!(receipt(n, p).expect("receipt").phase, Phase::Pending)
}
/// As a daemon leaves it that stopped between writing the note and saving the receipt.
fn lose_the_answer(n: &Nx, p: &InsertNote) {
    let mut receipt = receipt(n, p).expect("receipt");
    receipt.phase = Phase::Attempted;
    response_journal::write_as(&receipts(n), &receipt).expect("write receipt");
}
fn marks(text: &str) -> usize {
    text.matches("<!-- devbox:insert:").count()
}
/// Every file of the vault with its bytes, temp files too.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("fixture folder") {
        let entry = entry.expect("fixture entry");
        let kind = entry.file_type().expect("fixture kind");
        if kind.is_dir() {
            out.extend(files(&entry.path()));
        } else if kind.is_file() {
            out.insert(
                entry.path(),
                std::fs::read(entry.path()).expect("fixture file"),
            );
        }
    }
    out
}
/// Runs `act` once, right before the first write, when the receipt says `Attempted`.
fn before_first_write(n: &mut Nx, act: impl Fn() + Send + Sync + 'static) {
    let done = AtomicBool::new(false);
    Arc::get_mut(&mut n.svc.s)
        .expect("owned service")
        .responses
        .before_write = Some(Arc::new(move || {
        if !done.swap(true, Ordering::SeqCst) {
            act();
        }
        Box::pin(async {})
    }));
}
/// The first write waits twice at the barrier: once reached, once released.
fn pause_first_write(n: &mut Nx) -> Arc<tokio::sync::Barrier> {
    let gate = Arc::new(tokio::sync::Barrier::new(2));
    let (pause, done) = (gate.clone(), AtomicBool::new(false));
    Arc::get_mut(&mut n.svc.s)
        .expect("owned service")
        .responses
        .before_write = Some(Arc::new(move || {
        let (pause, first) = (pause.clone(), !done.swap(true, Ordering::SeqCst));
        Box::pin(async move {
            if first {
                pause.wait().await;
                pause.wait().await;
            }
        })
    }));
    gate
}
async fn reached(gate: &tokio::sync::Barrier) {
    tokio::time::timeout(WAIT, gate.wait())
        .await
        .expect("the write was reached");
}

mod log;
mod new_note;
mod place;
mod window;

#[tokio::test]
async fn a_repeated_request_writes_once() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let first = insert(&n, &p).await.expect("inserted");
    assert_eq!(
        (first.path.as_str(), &first.operation_id),
        (NOTE, &p.operation_id)
    );
    let written = n.identity(NOTE);
    for _ in 0..4 {
        assert_eq!(ask_again(&n, &p).await.expect("the same answer"), first);
    }
    assert_eq!(n.identity(NOTE), written);
    let mark = format!("<!-- devbox:insert:{}:", p.operation_id);
    let saved = n.read(NOTE);
    assert!(saved.starts_with(&format!("keep\n\n{mark}")), "{saved}");
    assert!(saved.ends_with(&format!(" -->\n{TEXT}\n")), "{saved}");
    // Four at once, into a note and into a new one.
    for target in [shown(&n, NOTE).await, new_note("ops", "new")] {
        let p = request(&n, target, "four at once");
        let mut answers = Vec::new();
        for task in [(); 4].map(|()| start(&n, &p)) {
            answers.push(task.await.expect("joined").expect("inserted"));
        }
        assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
        assert_eq!(n.read(&answers[0].path).matches("four at once").count(), 1);
    }
    assert_eq!(files(&n.vault()).len(), 2);
}

#[tokio::test]
async fn the_same_text_goes_in_again_only_with_a_new_operation() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let old = shown(&n, NOTE).await;
    insert(&n, &request(&n, old.clone(), TEXT))
        .await
        .expect("first");
    // What the user was shown is not there any more.
    assert_eq!(
        domain(insert(&n, &request(&n, old, TEXT)).await),
        NotesError::InsertTargetChanged
    );
    assert_eq!(marks(&n.read(NOTE)), 1);
    insert(&n, &request(&n, shown(&n, NOTE).await, TEXT))
        .await
        .expect("second");
    assert_eq!(n.read(NOTE).matches(TEXT).count(), 2);
}

#[tokio::test]
async fn an_operation_is_one_text_in_one_place() {
    let n = fixture(&[(NOTE, "keep\n"), ("b.md", "b\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    insert(&n, &p).await.expect("inserted");
    let before = files(&n.vault());
    let other_text = InsertNote {
        text: "\0".into(),
        ..p.clone()
    };
    let other_place = InsertNote {
        target: shown(&n, "b.md").await,
        ..p
    };
    for other in [other_text, other_place] {
        assert_eq!(
            domain(ask_again(&n, &other).await),
            NotesError::AppendOperationMismatch
        );
    }
    assert_eq!(files(&n.vault()), before);
}

#[tokio::test]
async fn a_lost_answer_is_found_by_its_mark() {
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    for target in [shown(&n, NOTE).await, new_note("ops", "new")] {
        let p = request(&n, target, TEXT);
        let first = insert(&n, &p).await.expect("inserted");
        let before = files(&n.vault());
        lose_the_answer(&n, &p);
        n.restart();
        let found = ask_again(&n, &p).await.expect("found");
        assert_eq!(found, first);
        assert!(matches!(
            receipt(&n, &p).expect("receipt").phase,
            Phase::Committed { .. }
        ));
        assert_eq!(files(&n.vault()), before);
    }
}

#[tokio::test]
async fn a_text_that_is_in_the_note_is_a_success_although_the_index_failed() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    // Only this fixture's rebuildable index is changed.
    rusqlite::Connection::open(n.data.join("index.db"))
        .expect("owned index")
        .execute_batch(
            "CREATE TRIGGER owned_refresh_failure BEFORE INSERT ON notes_files
             BEGIN SELECT RAISE(ABORT, 'owned refresh failure'); END;",
        )
        .expect("owned refresh failure");
    for target in [shown(&n, NOTE).await, new_note("ops", "new")] {
        let done = insert(&n, &request(&n, target, TEXT))
            .await
            .expect("inserted");
        assert_eq!(marks(&n.read(&done.path)), 1);
    }
}

#[tokio::test]
async fn an_attempt_without_a_mark_is_never_written_again() {
    for existing in [true, false] {
        let mut n = fixture(&[(NOTE, "keep\n")]).await;
        let target = match existing {
            true => shown(&n, NOTE).await,
            false => new_note("ops", "new"),
        };
        let p = request(&n, target, TEXT);
        let before = files(&n.vault());
        // The daemon stops here: this write never goes on.
        let gate = pause_first_write(&mut n);
        let stopped = start(&n, &p);
        reached(&gate).await;
        n.restart();
        for _ in 0..2 {
            assert_eq!(domain(ask_again(&n, &p).await), NotesError::AppendUncertain);
        }
        assert_eq!(files(&n.vault()), before);
        stopped.abort();
    }
}

#[tokio::test]
async fn a_receipt_that_cannot_be_read_is_not_known_either() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    std::fs::create_dir_all(receipts(&n)).expect("owned receipts");
    std::fs::write(receipts(&n).join(format!("{}.json", p.operation_id)), "{").expect("torn");
    assert_eq!(domain(ask_again(&n, &p).await), NotesError::AppendUncertain);
    assert_eq!(n.read(NOTE), "keep\n");
}

#[tokio::test]
async fn a_text_that_no_preview_shows_is_refused() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let limit = 256 * 1024;
    for (text, expected) in [
        ("\n", NotesError::InvalidInput),
        ("a\n", NotesError::InvalidInput),
        ("a\n \t\n", NotesError::InvalidInput),
        ("a\0b", NotesError::InvalidInput),
        ("a\r\nb", NotesError::InvalidInput),
        ("hid\u{1b}[0mden", NotesError::InvalidInput),
        ("a\n<!-- devbox:insert:x -->", NotesError::InvalidInput),
        ("a\n<!-- /devbox:summary -->", NotesError::InvalidInput),
        (
            "a".repeat(limit + 1).as_str(),
            NotesError::TooLarge {
                limit: limit as u64,
            },
        ),
    ] {
        let p = request(&n, shown(&n, NOTE).await, text);
        assert_eq!(domain(ask_again(&n, &p).await), expected);
    }
    for operation_id in ["", "../../../notes/ops/web", &"A".repeat(32)] {
        let p = InsertNote {
            operation_id: operation_id.into(),
            ..request(&n, shown(&n, NOTE).await, TEXT)
        };
        assert_eq!(domain(ask_again(&n, &p).await), NotesError::InvalidInput);
    }
    let refusing = |_| std::future::ready(Err(NotesError::InsertHasSecret.into()));
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    assert_eq!(
        domain(n.svc.insert(p, refusing).await),
        NotesError::InsertHasSecret
    );
    assert_eq!(n.read(NOTE), "keep\n");
    assert!(!receipts(&n).exists());
}

#[tokio::test]
async fn a_long_text_is_not_kept_in_the_receipt() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let lines: Vec<_> = (0..4096).map(|i| format!("{i:049}")).collect();
    let text = lines.join("\n");
    assert!(text.len() > 200_000);
    let p = request(&n, shown(&n, NOTE).await, &text);
    insert(&n, &p).await.expect("inserted");
    assert!(n.read(NOTE).ends_with(&format!("{text}\n")));
    let file = receipts(&n).join(format!("{}.json", p.operation_id));
    let kept = std::fs::read_to_string(file).expect("receipt");
    assert!(kept.len() <= 16 * 1024);
    assert!(lines.iter().all(|line| !kept.contains(line)));
}

#[tokio::test]
async fn old_receipts_go_when_the_daemon_starts() {
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    let mut old = Vec::new();
    for text in ["done", "unknown"] {
        let p = request(&n, shown(&n, NOTE).await, text);
        insert(&n, &p).await.expect("inserted");
        old.push(p);
    }
    lose_the_answer(&n, &old[1]);
    for p in &old {
        let file = receipts(&n).join(format!("{}.json", p.operation_id));
        let file = std::fs::File::options().write(true).open(file);
        let long_ago = std::time::SystemTime::now() - 2 * response_journal::RECEIPT_TTL;
        file.expect("receipt")
            .set_modified(long_ago)
            .expect("aged receipt");
    }
    n.restart();
    n.svc.start().await.expect("started");
    tokio::time::timeout(WAIT, async {
        while receipt(&n, &old[0]).is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the finished one is gone");
    assert!(receipt(&n, &old[1]).is_some());
}

#[tokio::test]
async fn a_lookup_without_a_receipt_cannot_make_a_first_write() {
    let n = fixture(&[]).await;
    let mut p = request(&n, new_note("ops", "missing"), TEXT);
    p.check_only = true;
    assert_eq!(domain(ask_again(&n, &p).await), NotesError::AppendUncertain);
    assert!(files(&n.vault()).is_empty());
    assert!(!receipts(&n).exists());
}

#[tokio::test]
async fn a_replaced_vault_cannot_take_a_pending_insert_but_a_completed_one_is_found() {
    let mut n = fixture(&[(NOTE, "keep")]).await;
    let p = request(&n, new_note("ops", "new"), TEXT);
    let first = insert(&n, &p).await.expect("inserted");
    let pending = request(&n, shown(&n, NOTE).await, TEXT);
    place::after_first_read(&n, |vault| {
        std::fs::write(vault.join(NOTE), "edited").expect("changed");
    });
    assert_eq!(
        domain(insert(&n, &pending).await),
        NotesError::InsertTargetChanged
    );
    assert!(is_pending(&n, &pending));
    std::fs::rename(n.vault(), n.home.join("old")).expect("old vault");
    n.write(NOTE, "keep");
    n.restart();
    assert_eq!(
        domain(insert(&n, &pending).await),
        NotesError::InsertVaultChanged
    );
    let mut lookup = p;
    lookup.check_only = true;
    assert_eq!(
        ask_again(&n, &lookup).await.expect("committed result"),
        first
    );
    assert_eq!(n.read(NOTE), "keep");
    assert!(!n.vault().join(&first.path).exists());
}
