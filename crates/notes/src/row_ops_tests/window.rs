//! The note is open: its window changes its own text, or nothing is changed.
use super::*;
use devbox_core::{HubMessage, HubReceiver};

const DRAFT: &str = "---\ndevbox-row: ops/r1\ns: todo\n---\n본문\n쓰던 글 🚀";

pub(crate) async fn next(rx: &mut HubReceiver) -> RewriteRequest {
    match tokio::time::timeout(WAIT, rx.recv()).await {
        Ok(Some(HubMessage::Event { payload, .. })) => {
            serde_json::from_str(&payload).expect("rewrite request payload")
        }
        other => panic!("no rewrite request: {other:?}"),
    }
}
/// The window's text with the edits it was sent.
pub(crate) fn edited(text: &str, asked: &RewriteRequest) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    for edit in asked.edits.iter().rev() {
        let at = edit.from_utf16 as usize..edit.to_utf16 as usize;
        units.splice(at, edit.text.encode_utf16());
    }
    String::from_utf16(&units).expect("whole characters")
}
pub(crate) async fn reply(n: &Nx, asked: &RewriteRequest, applied: bool) {
    let reply = RewriteReply {
        op_id: asked.op_id.clone(),
        key: asked.key.clone(),
        applied,
        declined_lease_id: (!applied).then(|| asked.lease_id.clone()),
    };
    n.svc.rewrite_reply(reply).await.expect("reply");
}

/// `r.md` open in a window that has `draft` unsaved, and the change that is asked for.
async fn opened(draft: &str) -> (Nx, Claimed, HubReceiver, UpdateRow) {
    let note = row("ops/r1", "s: todo\n");
    let n = fixture(&[("db.md", &ops()), ("r.md", &note)]).await;
    let database = shown(&n).await;
    let open = n.open_note("r.md", "w1", Some((1, draft))).await;
    let rx = n.hub.subscribe("notes.rewrite_request");
    let done = set("s", text("todo"), text("done"));
    let p = request(&database, "r.md", Some("r1"), done);
    (n, open, rx, p)
}

#[tokio::test]
async fn an_open_note_is_changed_by_its_window() -> T {
    let disk = row("ops/r1", "s: todo\n");
    // It answers: what was being written is saved with the change.
    let (n, open, mut rx, p) = opened(DRAFT).await;
    let task = start(&n, p);
    let asked = next(&mut rx).await;
    let both = DRAFT.replace("s: todo", "s: done");
    assert_eq!(edited(DRAFT, &asked), both);
    let typed = format!("{both} 그리고 더");
    saved(&n, &open, 2, &open, &typed).await;
    reply(&n, &asked, true).await;
    assert_eq!(
        ended(task).await.expect("changed"),
        updated("r1", text("done"))
    );
    assert_eq!(n.read("r.md"), typed);
    assert_eq!(seen(&n, "r.md", "s").await, text("done"));

    // It says so, but its save has another value.
    let (n, open, mut rx, p) = opened(DRAFT).await;
    let task = start(&n, p);
    let asked = next(&mut rx).await;
    let other = format!("{DRAFT}!");
    saved(&n, &open, 2, &open, &other).await;
    reply(&n, &asked, true).await;
    assert_eq!(domain(ended(task).await), NotesError::OpenUnsaved);
    assert_eq!(n.read("r.md"), other);

    // It declines, then it does not answer at all.
    let (n, _open, mut rx, p) = opened(DRAFT).await;
    let task = start(&n, p.clone());
    let asked = next(&mut rx).await;
    reply(&n, &asked, false).await;
    assert_eq!(domain(ended(task).await), NotesError::OpenUnsaved);
    let task = start(&n, p);
    next(&mut rx).await;
    n.advance(crate::rename::REPLY_WAIT_MS);
    assert_eq!(domain(ended(task).await), NotesError::OpenUnsaved);
    assert_eq!(n.read("r.md"), disk);

    // Its unsaved text has the value: true once it is saved.
    let draft = DRAFT.replace("s: todo", "s: done");
    let (n, open, _rx, p) = opened(&draft).await;
    assert_eq!(domain(send(&n, p.clone()).await), NotesError::OpenUnsaved);
    assert_eq!(n.read("r.md"), disk);
    saved(&n, &open, 2, &open, &draft).await;
    assert_eq!(
        send(&n, p).await.expect("saved"),
        updated("r1", text("done"))
    );
    assert_eq!(n.read("r.md"), draft);

    // Its unsaved text has a third value: that is the current one.
    let (n, _open, _rx, p) = opened(&DRAFT.replace("s: todo", "s: doing")).await;
    let refused = domain(send(&n, p).await);
    assert_eq!(refused, changed(ChangedPart::Value, text("doing")));

    // A draft that no window holds.
    let (mut n, _open, _rx, p) = opened(DRAFT).await;
    n.restart();
    assert_eq!(domain(send(&n, p).await), NotesError::OpenUnsaved);
    assert_eq!(n.read("r.md"), disk);
    let again = n.open_note("r.md", "w2", None).await;
    let draft = again.journal.expect("the draft").text;
    assert_eq!(draft.as_deref(), Some(DRAFT));
    Ok(())
}

#[tokio::test]
async fn an_open_row_without_an_id_gets_one_from_its_window() -> T {
    let draft = DRAFT.replace("ops/r1", "ops");
    let (n, open, mut rx, mut p) = opened(&draft).await;
    p.row = None;
    p.rev = Some(n.file_rev("r.md"));
    let task = start(&n, p.clone());
    let asked = next(&mut rx).await;
    let text_now = edited(&draft, &asked);
    assert_eq!(
        text_now,
        draft
            .replace("s: todo", "s: done")
            .replace("row: ops", "row: ops/r")
    );
    // Saved without the ID: not what was asked for.
    let half = text_now.replace("ops/r", "ops/");
    let now = saved(&n, &open, 2, &open, &half).await;
    reply(&n, &asked, true).await;
    assert_eq!(domain(ended(task).await), NotesError::OpenUnsaved);
    // Its text has the value and no ID: only the ID is asked for.
    let journal = devbox_documents::WriteJournal {
        lease_id: open.lease_id.clone().expect("lease"),
        seq: 3,
        base_rev: now.rev.clone(),
        text: format!("{half}!"),
    };
    n.docs
        .journal(journal)
        .await
        .map_err(|e| format!("{e:?}"))?;
    p.rev = Some(n.file_rev("r.md"));
    let task = start(&n, p);
    let asked = next(&mut rx).await;
    let whole = edited(&format!("{half}!"), &asked);
    assert_eq!(whole, format!("{text_now}!"));
    saved(&n, &open, 4, &now, &whole).await;
    reply(&n, &asked, true).await;
    assert_eq!(
        ended(task).await.expect("changed"),
        updated("r", text("done"))
    );
    Ok(())
}
