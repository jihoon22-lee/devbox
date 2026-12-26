//! The page is open, or the index did not take the change.
use super::*;
use crate::row_ops_tests::window::{edited, next, reply};
use crate::row_ops_tests::{saved, trouble};

#[tokio::test]
async fn an_open_page_is_changed_by_its_window() -> T {
    let start = page(&before());
    let shown = read(&start);
    let p = request(&shown, rename("due", "마감"));
    let both = |text: &str| replaced(text, "both", &[("기한", "마감")]);
    let draft = format!("{start} 쓰던 글 🚀");
    let opened = async |draft: &str| {
        let n = fixture(&[("db.md", &start)]).await;
        let open = n.open_note("db.md", "w1", Some((1, draft))).await;
        let rx = n.hub.subscribe("notes.rewrite_request");
        (n, open, rx)
    };
    let asked_for = |n: &Nx| {
        let (svc, p) = (n.svc.clone(), p.clone());
        tokio::spawn(async move { svc.database_update(p).await })
    };

    // What is being written around the definition is saved with the change.
    let (n, open, mut rx) = opened(&draft).await;
    let task = asked_for(&n);
    let asked = next(&mut rx).await;
    assert_eq!(edited(&draft, &asked), both(&draft));
    let typed = format!("{} 그리고 더", both(&draft));
    saved(&n, &open, 2, &open, &typed).await;
    reply(&n, &asked, true).await;
    let answer = tokio::time::timeout(WAIT, task).await??;
    assert_eq!(answer.expect("changed").definition, read(&typed));
    assert_eq!(n.read("db.md"), typed);
    assert_eq!(indexed(&n).await, Some(read(&typed)));

    // It says so, but what it saved has another definition.
    let (n, open, mut rx) = opened(&draft).await;
    let task = asked_for(&n);
    let asked = next(&mut rx).await;
    let other = replaced(&draft, "other", &[("기한", "끝")]);
    saved(&n, &open, 2, &open, &other).await;
    reply(&n, &asked, true).await;
    let answer = tokio::time::timeout(WAIT, task).await??;
    assert_eq!(domain(answer), NotesError::OpenUnsaved);
    assert_eq!(n.read("db.md"), other);

    // Its unsaved text has the change: true once it is saved.
    let (n, open, _rx) = opened(&both(&draft)).await;
    assert_eq!(domain(send(&n, p.clone()).await), NotesError::OpenUnsaved);
    assert_eq!(n.read("db.md"), start);
    saved(&n, &open, 2, &open, &both(&draft)).await;
    assert_eq!(
        send(&n, p.clone()).await.expect("saved"),
        read(&both(&draft))
    );

    // Its unsaved text has another definition or none. Reading the page again would show
    // what was shown before, so it is told what is in the way.
    let gone = "# 운영\n".to_owned();
    for unsaved in [&other, &gone] {
        let (n, _open, _rx) = opened(unsaved).await;
        assert_eq!(domain(send(&n, p.clone()).await), NotesError::OpenUnsaved);
        assert_eq!(n.read("db.md"), start);
        // Saved in between by somebody else: that one is to be read first.
        n.write("db.md", both(&start));
        assert_eq!(domain(send(&n, p.clone()).await), stale());
        assert_eq!(n.read("db.md"), both(&start));
    }
    Ok(())
}

#[tokio::test]
async fn a_change_that_the_index_missed_is_indexed_when_asked_again() -> T {
    let start = page(&before());
    let n = fixture(&[("db.md", &start)]).await;
    let p = request(&read(&start), rename("due", "마감"));
    trouble(
        &n,
        "CREATE TRIGGER owned_page_failure BEFORE INSERT ON notes_databases
         BEGIN SELECT RAISE(ABORT, 'owned page failure'); END;",
    )
    .await?;
    let answer = send(&n, p.clone()).await;
    assert!(
        matches!(answer, Err(devbox_protocol::Fail::Internal(_))),
        "{answer:?}"
    );
    trouble(&n, "DROP TRIGGER owned_page_failure").await?;
    let (file, written) = (n.read("db.md"), n.identity("db.md"));
    assert_eq!(file, replaced(&start, "written", &[("기한", "마감")]));
    assert_ne!(indexed(&n).await, Some(read(&file)));
    assert_eq!(send(&n, p).await.expect("there"), read(&file));
    assert_eq!(n.identity("db.md"), written, "not written twice");
    assert_eq!(indexed(&n).await, Some(read(&file)));
    Ok(())
}
