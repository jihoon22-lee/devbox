//! A note a window is editing, and a note that went away before the outcome was known.
use super::*;
use devbox_core::{HubMessage, HubReceiver};
use devbox_documents::{Claimed, Expect, SaveDocument};

const DRAFT: &str = "keep\nunsaved\n";

async fn next_rewrite(rx: &mut HubReceiver) -> RewriteRequest {
    match tokio::time::timeout(WAIT, rx.recv()).await {
        Ok(Some(HubMessage::Event { payload, .. })) => {
            serde_json::from_str(&payload).expect("rewrite request")
        }
        other => panic!("no rewrite request: {other:?}"),
    }
}
async fn no_rewrite(rx: &mut HubReceiver) {
    assert!(
        tokio::time::timeout(Duration::from_millis(40), rx.recv())
            .await
            .is_err(),
        "the window was asked again"
    );
}
/// The window puts the asked text at the end of its draft and saves the note.
async fn save(n: &Nx, open: &Claimed, asked: &RewriteRequest) {
    let end = DRAFT.encode_utf16().count() as u32;
    let [edit] = asked.edits.as_slice() else {
        panic!("one edit: {asked:?}");
    };
    assert_eq!((edit.from_utf16, edit.to_utf16), (end, end));
    let saved = n.docs.save(SaveDocument {
        lease_id: asked.lease_id.clone(),
        seq: asked.journal_seq + 1,
        base_rev: open.rev.clone(),
        expect: Expect::Present,
        text: format!("{DRAFT}{}", edit.text),
    });
    saved.await.expect("the window saved");
}
async fn reply(n: &Nx, asked: &RewriteRequest, applied: bool) {
    let declined_lease_id = (!applied).then(|| asked.lease_id.clone());
    let reply = n.svc.rewrite_reply(RewriteReply {
        op_id: asked.op_id.clone(),
        key: asked.key.clone(),
        applied,
        declined_lease_id,
    });
    reply.await.expect("the window answered");
}

#[tokio::test]
async fn an_open_draft_is_edited_by_its_window() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let open = n.open_note(NOTE, "w1", Some((1, DRAFT))).await;
    let mut rewrites = n.hub.subscribe("notes.rewrite_request");
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let task = start(&n, &p);
    let asked = next_rewrite(&mut rewrites).await;
    assert_eq!(n.read(NOTE), "keep\n");
    save(&n, &open, &asked).await;
    reply(&n, &asked, true).await;
    let done = task.await.expect("joined").expect("inserted");
    assert_eq!(ask_again(&n, &p).await.expect("the same answer"), done);
    no_rewrite(&mut rewrites).await;
    let saved = n.read(NOTE);
    assert!(
        saved.starts_with(&format!("{DRAFT}\n<!-- devbox:insert:")),
        "{saved}"
    );
    assert_eq!(saved.matches(TEXT).count(), 1);
}

#[tokio::test]
async fn a_window_that_declined_can_be_asked_again() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let open = n.open_note(NOTE, "w1", Some((1, DRAFT))).await;
    let mut rewrites = n.hub.subscribe("notes.rewrite_request");
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let task = start(&n, &p);
    reply(&n, &next_rewrite(&mut rewrites).await, false).await;
    assert_eq!(domain(task.await.expect("joined")), NotesError::OpenUnsaved);
    assert!(is_pending(&n, &p));
    let task = start(&n, &p);
    let asked = next_rewrite(&mut rewrites).await;
    save(&n, &open, &asked).await;
    reply(&n, &asked, true).await;
    task.await.expect("joined").expect("inserted");
    assert_eq!(marks(&n.read(NOTE)), 1);
}

#[tokio::test]
async fn a_window_that_saves_late_leaves_the_text_once() {
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    let open = n.open_note(NOTE, "w1", Some((1, DRAFT))).await;
    let mut rewrites = n.hub.subscribe("notes.rewrite_request");
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let task = start(&n, &p);
    let asked = next_rewrite(&mut rewrites).await;
    n.advance(crate::rename::REPLY_WAIT_MS);
    let first = tokio::time::timeout(WAIT, task).await.expect("bounded");
    assert_eq!(domain(first.expect("joined")), NotesError::AppendUncertain);
    assert_eq!(domain(ask_again(&n, &p).await), NotesError::AppendUncertain);
    assert_eq!(n.read(NOTE), "keep\n");
    save(&n, &open, &asked).await;
    n.restart();
    let found = ask_again(&n, &p).await.expect("found after the late save");
    assert_eq!(found.path, NOTE);
    no_rewrite(&mut rewrites).await;
    assert_eq!(n.read(NOTE).matches(TEXT).count(), 1);
}

#[tokio::test]
async fn a_draft_without_a_holder_is_left_alone() {
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    n.open_note(NOTE, "w1", Some((1, DRAFT))).await;
    n.restart();
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    assert_eq!(domain(insert(&n, &p).await), NotesError::OpenUnsaved);
    assert!(is_pending(&n, &p));
    assert_eq!(n.read(NOTE), "keep\n");
    let again = n.open_note(NOTE, "w2", None).await;
    let draft = again.journal.expect("the draft").text;
    assert_eq!(draft.as_deref(), Some(DRAFT));
}

#[tokio::test]
async fn a_renamed_note_stays_uncertain() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 3] = [
        ("renamed", |note| {
            std::fs::rename(note, note.with_file_name("b.md")).expect("renamed");
        }),
        ("deleted", |note| {
            std::fs::remove_file(note).expect("deleted")
        }),
        ("another note", |note| {
            std::fs::write(note, "another\n").expect("another note");
        }),
    ];
    for (what, change) in changes {
        let mut n = fixture(&[(NOTE, "keep\n")]).await;
        for target in [shown(&n, NOTE).await, new_note("ops", "new")] {
            let p = request(&n, target, TEXT);
            let done = insert(&n, &p).await.expect("inserted");
            lose_the_answer(&n, &p);
            change(&n.vault().join(&done.path));
            let before = files(&n.vault());
            for _ in 0..2 {
                let answer = ask_again(&n, &p).await;
                assert_eq!(domain(answer), NotesError::AppendUncertain, "{what}");
                n.restart();
            }
            assert_eq!(files(&n.vault()), before, "{what}");
        }
    }
}
