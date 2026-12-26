//! `notes.with_tag` paging over the index, and the tree that says it is missing notes.
use crate::fixture::{Nx, T, domain, fixture};
use crate::index::analyze;
use crate::*;
use devbox_protocol::router::BoxFuture;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use tokio::sync::{Notify, Semaphore};

/// Indexes `paths` with `tag`, without writing thousands of files.
async fn index(n: &Nx, tag: &str, paths: impl IntoIterator<Item = String>) -> T {
    let text = format!("---\ntags: [{tag}]\n---\n");
    let notes = paths
        .into_iter()
        .map(|path| analyze(&path, "h".into(), Some(&text)))
        .collect();
    n.svc.s.index.upsert(notes).await?;
    Ok(())
}
async fn page(n: &Nx, tag: &str, cursor: Option<&str>) -> TaggedNotes {
    let p = WithTag {
        tag: tag.into(),
        cursor: cursor.map(Into::into),
    };
    n.svc.with_tag(p).await.expect("notes.with_tag")
}
fn paths(page: &TaggedNotes) -> Vec<&str> {
    page.items.iter().map(|i| i.path.as_str()).collect()
}
fn numbered(count: usize) -> impl Iterator<Item = String> {
    (0..count).map(|i| format!("n{i:05}.md"))
}

#[tokio::test]
async fn pages_follow_the_path_order_without_gaps() -> T {
    let n = Nx::empty();
    // Indexed out of order: the order is the query's.
    index(
        &n,
        "일",
        numbered(600).collect::<Vec<_>>().into_iter().rev(),
    )
    .await?;
    let mut seen: Vec<String> = Vec::new();
    let mut sizes = Vec::new();
    let mut cursor = None;
    loop {
        let next = page(&n, "일", cursor.as_deref()).await;
        sizes.push(next.items.len());
        seen.extend(next.items.into_iter().map(|i| i.path));
        cursor = next.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(sizes, [256, 256, 88]);
    assert_eq!(seen, numbered(600).collect::<Vec<_>>());
    Ok(())
}

#[tokio::test]
async fn a_note_removed_between_pages_hides_nobody_else() -> T {
    let n = Nx::empty();
    index(&n, "일", numbered(600)).await?;
    let first = page(&n, "일", None).await;
    n.svc
        .s
        .index
        .remove(vec!["n00010.md".into(), "n00300.md".into()])
        .await?;
    let second = page(&n, "일", first.next_cursor.as_deref()).await;
    let third = page(&n, "일", second.next_cursor.as_deref()).await;
    let seen: Vec<String> = [&first, &second, &third]
        .into_iter()
        .flat_map(paths)
        .map(str::to_owned)
        .collect();
    let want: Vec<String> = numbered(600).filter(|p| p != "n00300.md").collect();
    assert_eq!(seen, want);
    assert_eq!(third.next_cursor, None);
    Ok(())
}

#[tokio::test]
async fn a_tag_is_matched_exactly() -> T {
    let n = fixture(&[
        ("a.md", "---\ntitle: 하나\ntags: [일]\n---\n"),
        ("b.md", "---\ntags: [일일]\n---\n"),
        ("c.md", "---\ntags: [Dev]\n---\n"),
        ("d.md", "---\ntags: [dev]\n---\n"),
    ])
    .await;
    let day = page(&n, "일", None).await;
    assert_eq!(
        day.items,
        [TaggedNote {
            path: "a.md".into(),
            title: "하나".into()
        }]
    );
    assert_eq!(day.next_cursor, None);
    assert_eq!(paths(&page(&n, "일일", None).await), ["b.md"]);
    assert_eq!(paths(&page(&n, "Dev", None).await), ["c.md"]);
    assert_eq!(paths(&page(&n, "dev", None).await), ["d.md"]);
    Ok(())
}

#[tokio::test]
async fn an_unknown_tag_is_an_empty_page() -> T {
    let n = fixture(&[("a.md", "---\ntags: [일]\n---\n")]).await;
    let none = page(&n, "없음", None).await;
    assert_eq!((none.items.len(), none.next_cursor), (0, None));
    Ok(())
}

/// The index holds names a new note may not have; a page can still end on one.
#[tokio::test]
async fn any_indexed_name_can_end_a_page() -> T {
    let n = Nx::empty();
    let odd = "회의 10:30.md";
    assert!(!crate::vault::valid_note_path(odd));
    index(&n, "일", numbered(255)).await?;
    index(&n, "일", [odd.to_string(), "힣.md".to_string()]).await?;
    let first = page(&n, "일", None).await;
    assert_eq!(first.next_cursor.as_deref(), Some(odd));
    let rest = page(&n, "일", first.next_cursor.as_deref()).await;
    assert_eq!(paths(&rest), ["힣.md"]);
    Ok(())
}

#[tokio::test]
async fn a_cursor_or_tag_out_of_bounds_is_refused() -> T {
    let n = Nx::empty();
    let long = "a".repeat(4097);
    for bad in ["", long.as_str(), "a\0b"] {
        for p in [
            WithTag {
                tag: bad.into(),
                cursor: None,
            },
            WithTag {
                tag: "일".into(),
                cursor: Some(bad.into()),
            },
        ] {
            assert_eq!(domain(n.svc.with_tag(p).await), NotesError::InvalidInput);
        }
    }
    let edge = "a".repeat(4096);
    assert!(page(&n, &edge, Some(&edge)).await.items.is_empty());
    Ok(())
}

/// Holds each indexing or removing call until the test lets it go, so a scan can be looked at midway.
struct Held {
    entered: Arc<Notify>,
    go: Arc<Semaphore>,
}
impl NoteSink for Held {
    fn indexed(&self, _: Vec<u8>, _: Vec<SinkNote>) -> BoxFuture<()> {
        let (entered, go) = (self.entered.clone(), self.go.clone());
        Box::pin(async move {
            entered.notify_one();
            go.acquire().await.expect("open gate").forget();
        })
    }
    fn removed(&self, _: Vec<String>) -> BoxFuture<()> {
        self.indexed(Vec::new(), Vec::new())
    }
}
async fn incomplete(svc: &NotesService) -> bool {
    let tree = svc.tree(TreeParams { cursor: None }).await;
    tree.expect("notes.tree").incomplete
}
fn mode(n: &Nx, rel: &str, mode: u32) {
    std::fs::set_permissions(n.vault().join(rel), std::fs::Permissions::from_mode(mode))
        .expect("fixture permissions");
}
/// Scans with its one sink call held, before the index is written, and returns what the tree said meanwhile.
async fn midway(n: &Nx, entered: &Notify, go: &Semaphore) -> bool {
    let svc = n.svc.clone();
    let scan = tokio::spawn(async move { svc.rescan().await });
    let limit = std::time::Duration::from_secs(10);
    tokio::time::timeout(limit, entered.notified())
        .await
        .expect("the scan writes the index");
    let said = incomplete(&n.svc).await;
    go.add_permits(1);
    scan.await.expect("scan task").expect("scan");
    said
}

#[tokio::test]
async fn an_unreadable_folder_makes_the_tree_incomplete() -> T {
    let mut n = Nx::empty();
    n.write("a.md", "x\n");
    n.write("닫힘/b.md", "y\n");
    let (entered, go) = (Arc::new(Notify::new()), Arc::new(Semaphore::new(0)));
    let sink = Held {
        entered: entered.clone(),
        go: go.clone(),
    };
    n.restart_with(Arc::new(sink), false);
    assert!(incomplete(&n.svc).await, "nothing is read yet");
    assert!(midway(&n, &entered, &go).await, "during the first scan");
    assert!(!incomplete(&n.svc).await);

    mode(&n, "닫힘", 0o000);
    // Said before the notes of that folder leave the index, not after.
    let said = midway(&n, &entered, &go).await;
    let after = incomplete(&n.svc).await;
    mode(&n, "닫힘", 0o755);
    assert!(said, "while the unread notes are being removed");
    assert!(after, "a folder was not read");
    assert!(
        midway(&n, &entered, &go).await,
        "until the next scan is done"
    );
    assert!(!incomplete(&n.svc).await);

    // A saved note that cannot be read again leaves the index too.
    mode(&n, "a.md", 0o000);
    go.add_permits(1);
    let refreshed = n.svc.refresh(vec!["a.md".into()]).await;
    let said = incomplete(&n.svc).await;
    mode(&n, "a.md", 0o644);
    refreshed.expect("refresh");
    assert!(said, "a note was not read");

    // Reading that note again makes up for it, without a full scan.
    go.add_permits(1);
    n.svc.refresh(vec!["a.md".into()]).await.expect("refresh");
    assert!(!incomplete(&n.svc).await);
    Ok(())
}

#[tokio::test]
async fn twenty_thousand_notes_answer_from_one_read() -> T {
    let n = Nx::empty();
    index(&n, "일", numbered(crate::vault::MAX_NOTES)).await?;
    let first = page(&n, "일", None).await;
    assert_eq!(first.items.len(), 256);
    assert_eq!(first.next_cursor.as_deref(), Some("n00255.md"));
    Ok(())
}

/// The next `notes.changed`, if one is already there.
async fn published(rx: &mut devbox_core::HubReceiver) -> Option<NotesChanged> {
    let wait = std::time::Duration::from_millis(50);
    match tokio::time::timeout(wait, rx.recv()).await {
        Ok(Some(devbox_core::HubMessage::Event { payload, .. })) => {
            Some(serde_json::from_str(&payload).expect("notes.changed"))
        }
        Err(_) => None,
        Ok(_) => panic!("the subscription lagged or closed"),
    }
}

/// A screen that read the tree during a scan reads it again only when told to.
#[tokio::test]
async fn a_scan_that_only_changes_completeness_is_published() -> T {
    let mut n = fixture(&[("a.md", "x\n")]).await;
    std::fs::create_dir(n.vault().join("빈"))?;
    // The index is kept over a restart: the first scan finds nothing changed.
    n.restart();
    let mut rx = n.hub.subscribe("notes.changed");
    let before = n.svc.tree(TreeParams { cursor: None }).await;
    let before = before.expect("notes.tree");
    assert!(before.incomplete);

    n.svc.rescan().await.expect("scan");
    let told = published(&mut rx).await.expect("the tree became whole");
    assert!(told.paths.is_empty());
    assert!(told.rev.parse::<u64>()? > before.rev.parse::<u64>()?);
    assert_eq!(published(&mut rx).await, None, "once");
    assert!(!incomplete(&n.svc).await);

    n.svc.rescan().await.expect("scan");
    assert_eq!(published(&mut rx).await, None, "nothing changed");

    mode(&n, "빈", 0o000);
    let scanned = n.svc.rescan().await;
    mode(&n, "빈", 0o755);
    scanned.expect("scan");
    let told = published(&mut rx).await.expect("a folder was not read");
    assert!(told.paths.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_cursor_page_listed_before_the_vault_was_read_stays_incomplete() -> T {
    let n = Nx::empty();
    std::fs::create_dir_all(n.vault())?;
    index(&n, "일", numbered(300)).await?;
    let first = n.svc.tree(TreeParams { cursor: None }).await;
    let first = first.expect("notes.tree");
    assert!(first.incomplete && first.next_cursor.is_some());

    n.svc.rescan().await.expect("scan");
    assert!(!incomplete(&n.svc).await, "a new listing");
    let second = n.svc.tree(TreeParams {
        cursor: first.next_cursor,
    });
    assert!(second.await.expect("second page").incomplete);
    Ok(())
}

#[tokio::test]
async fn review_tag_pages_budget_the_serialized_titles_and_keep_the_cursor() -> T {
    let n = fixture(&[]).await;
    let notes = ["a.md", "b.md", "c.md"]
        .into_iter()
        .map(|path| {
            let mut note = analyze(path, "h".into(), Some("---\ntags: [one]\n---\n"));
            note.title = "\"".repeat(if path == "c.md" { 1024 * 1024 } else { 220_000 });
            note
        })
        .collect();
    n.svc.s.index.upsert(notes).await?;
    let mut cursor = None;
    let mut seen = Vec::new();
    loop {
        let got = page(&n, "one", cursor.as_deref()).await;
        assert!(serde_json::to_vec(&got)?.len() <= crate::tree::PAGE_BYTES);
        seen.extend(got.items.into_iter().map(|row| row.path));
        cursor = got.next_cursor;
        if cursor.is_none() {
            break;
        }
        assert_eq!(cursor.as_ref(), seen.last());
        assert!(seen.len() <= 3);
    }
    assert_eq!(seen, ["a.md", "b.md", "c.md"]);
    Ok(())
}
