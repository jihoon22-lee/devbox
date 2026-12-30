//! A note that is on disk: is it still the one that was shown, and how the text stands in it.
use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

#[tokio::test]
async fn a_changed_note_is_refused_before_anything_is_written() {
    type Change = fn(&Nx);
    let changes: [(&str, Change); 5] = [
        ("edited in place", |n| n.write(NOTE, "keep\nmore\n")),
        ("another file", |n| {
            std::fs::write(n.vault().join("other"), "other\n").expect("other");
            std::fs::rename(n.vault().join("other"), n.vault().join(NOTE)).expect("replaced");
        }),
        ("deleted", |n| {
            std::fs::remove_file(n.vault().join(NOTE)).expect("deleted");
        }),
        ("a folder", |n| {
            std::fs::remove_file(n.vault().join(NOTE)).expect("deleted");
            std::fs::create_dir(n.vault().join(NOTE)).expect("folder");
        }),
        ("a linked folder", |n| {
            std::fs::rename(n.vault().join("ops"), n.vault().join("moved")).expect("moved");
            std::os::unix::fs::symlink("moved", n.vault().join("ops")).expect("link");
        }),
    ];
    for (what, change) in changes {
        let n = fixture(&[(NOTE, "keep\n")]).await;
        let p = request(&n, shown(&n, NOTE).await, TEXT);
        change(&n);
        let before = files(&n.vault());
        assert_eq!(
            domain(insert(&n, &p).await),
            NotesError::InsertTargetChanged,
            "{what}"
        );
        assert_eq!(files(&n.vault()), before, "{what}");
        assert!(!receipts(&n).exists(), "{what}");
    }
}

/// Runs `act` once on the vault, right after the note was read for the write.
pub(super) fn after_first_read(n: &Nx, act: fn(&Path)) {
    let (vault, done) = (n.vault(), AtomicBool::new(false));
    *n.svc.s.after_read.lock().expect("read hook") = Some(Arc::new(move || {
        if !done.swap(true, Ordering::SeqCst) {
            act(&vault);
        }
    }));
}

#[tokio::test]
async fn a_note_replaced_after_the_check_is_left_alone() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    // As an automatic save does it.
    after_first_read(&n, |vault| {
        std::fs::write(vault.join("saved"), "saved\n").expect("saved");
        std::fs::rename(vault.join("saved"), vault.join(NOTE)).expect("replaced");
    });
    assert_eq!(
        domain(insert(&n, &p).await),
        NotesError::InsertTargetChanged
    );
    assert_eq!(n.read(NOTE), "saved\n");
    assert!(is_pending(&n, &p));
}

#[tokio::test]
async fn a_note_edited_after_the_check_is_left_alone() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    after_first_read(&n, |vault| {
        std::fs::write(vault.join(NOTE), "keep\nmore\n").expect("edited in place");
    });
    // The same request asked again is still about the version that is gone.
    for _ in 0..2 {
        assert_eq!(
            domain(insert(&n, &p).await),
            NotesError::InsertTargetChanged
        );
        assert_eq!(n.read(NOTE), "keep\nmore\n");
        assert!(is_pending(&n, &p));
    }
    let looked_again = request(&n, shown(&n, NOTE).await, TEXT);
    insert(&n, &looked_again).await.expect("inserted");
    assert!(
        n.read(NOTE)
            .starts_with("keep\nmore\n\n<!-- devbox:insert:")
    );
}

#[tokio::test]
async fn a_place_behind_a_link_is_refused_when_it_is_shown() {
    use std::os::unix::fs::symlink;
    let n = fixture(&[(NOTE, "keep\n"), ("ops/deep/a.md", "a\n")]).await;
    symlink("ops", n.vault().join("linked")).expect("linked folder");
    symlink("web.md", n.vault().join("ops/link.md")).expect("linked note");
    let before = files(&n.vault());
    let existing = |path: &str| InsertPlace::Existing { path: path.into() };
    let new = |folder: &str| InsertPlace::New {
        folder: folder.into(),
        title: "new".into(),
        template: None,
    };
    for path in ["linked/web.md", "linked/deep/a.md", "ops/link.md"] {
        let refused = n.svc.insert_target(&existing(path)).await;
        assert_eq!(domain(refused), NotesError::ThroughLink, "{path}");
    }
    for folder in ["linked", "linked/deep", "linked/none/yet"] {
        let refused = n.svc.insert_target(&new(folder)).await;
        assert_eq!(domain(refused), NotesError::ThroughLink, "{folder}");
        // The folder may have become a link since it was shown.
        let p = request(&n, new_note(folder, "new"), TEXT);
        let refused = insert(&n, &p).await;
        assert_eq!(domain(refused), NotesError::ThroughLink, "{folder}");
    }
    assert_eq!(files(&n.vault()), before);
    assert!(!receipts(&n).exists());
    for place in [existing(NOTE), new("ops/deep"), new("none/yet"), new("")] {
        n.svc.insert_target(&place).await.expect("a real place");
    }
}

#[tokio::test]
async fn a_touched_note_is_still_the_same() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let note = std::fs::File::options()
        .write(true)
        .open(n.vault().join(NOTE));
    note.expect("note")
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .expect("touched");
    insert(&n, &p).await.expect("inserted");
    assert_eq!(marks(&n.read(NOTE)), 1);
}

#[tokio::test]
async fn a_note_that_is_being_renamed_is_busy() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let paths = &n.svc.s.renames.paths;
    paths.lock().expect("rename paths").insert(NOTE.into());
    assert_eq!(domain(insert(&n, &p).await), NotesError::Busy);
    assert_eq!(n.read(NOTE), "keep\n");
    paths.lock().expect("rename paths").clear();
    insert(&n, &p).await.expect("inserted after the rename");
}

#[tokio::test]
async fn a_folder_without_permission_says_so() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    let ops = n.vault().join("ops");
    if std::fs::metadata(&ops).expect("folder").uid() == 0 {
        return; // Nothing is refused to root.
    }
    let mode = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&ops, mode).expect("mode of the owned folder");
    };
    for target in [
        shown(&n, NOTE).await,
        new_note("ops", "new"),
        new_note("ops/a/b", "deep"),
    ] {
        let p = request(&n, target, TEXT);
        let before = files(&n.vault());
        mode(0o555);
        let refused = insert(&n, &p).await;
        mode(0o755);
        assert_eq!(domain(refused), NotesError::NotWritable);
        assert!(is_pending(&n, &p));
        assert_eq!(files(&n.vault()), before);
        assert!(files(&n.data.join("documents/tmp")).is_empty());
        let done = insert(&n, &p).await.expect("the same request goes in");
        assert_eq!(marks(&n.read(&done.path)), 1);
    }
}

#[tokio::test]
async fn crlf_and_bom_of_the_note_stay() {
    let n = fixture(&[]).await;
    n.write(NOTE, "\u{feff}keep\r\nmore\r\n");
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    insert(&n, &p).await.expect("inserted");
    let saved = n.read(NOTE);
    assert!(saved.starts_with("\u{feff}keep\r\nmore\r\n\r\n<!-- devbox:insert:"));
    assert!(!saved.replace("\r\n", "").contains('\n'), "{saved:?}");
    assert!(saved.replace("\r\n", "\n").ends_with(&format!("{TEXT}\n")));
    lose_the_answer(&n, &p);
    ask_again(&n, &p).await.expect("found in a CRLF note");
}

#[tokio::test]
async fn the_limit_of_two_mebibytes_leaves_the_note_untouched() {
    let limit = devbox_documents::NOTE_LIMIT;
    let n = fixture(&[(NOTE, &"x".repeat(limit as usize - 10))]).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let before = files(&n.vault());
    assert_eq!(domain(insert(&n, &p).await), NotesError::TooLarge { limit });
    assert_eq!(files(&n.vault()), before);
    assert!(is_pending(&n, &p));
}

#[tokio::test]
async fn a_blank_line_stands_before_the_mark() {
    let details = "<details>\n<summary>s</summary>\n\nx\n\n</details>";
    for (note, start) in [
        ("", String::new()),
        ("a", "a\n\n".into()),
        ("a\n", "a\n\n".into()),
        ("a\n\n", "a\n\n".into()),
        ("a\n \t\n", "a\n \t\n".into()),
        ("a\n  ", "a\n  \n".into()),
        ("a\n\u{3000}\n", "a\n\u{3000}\n\n".into()),
        (details, format!("{details}\n\n")),
    ] {
        let n = fixture(&[(NOTE, note)]).await;
        let source = InsertSource::Run {
            id: "r1".into(),
            label: "web".into(),
        };
        let unmasked = |text: &str| (text.to_owned(), 0);
        let (text, _) = compose("one", &[source], "now", unmasked).expect("composed");
        insert(&n, &request(&n, shown(&n, NOTE).await, &text))
            .await
            .expect("inserted");
        let saved = n.read(NOTE);
        assert!(
            saved.starts_with(&format!("{start}<!-- devbox:insert:")),
            "{note:?}: {saved:?}"
        );
        // The source line is a link and not letters inside a block of HTML.
        let path = Some(NOTE.to_owned());
        let read = n
            .svc
            .render(RenderNote {
                check_images: None,
                path,
                text: None,
            })
            .await;
        let html = read.expect("rendered").html;
        assert!(!html.contains("](devbox:run/r1)"), "{note:?}: {html}");
    }
}

#[tokio::test]
async fn a_summary_is_still_written_beside_an_inserted_log() {
    const DAILY: &str = "daily/2026-10-22.md";
    let n = fixture(&[(DAILY, "# day\n")]).await;
    let forged = format!("{}\nforged\n{SUMMARY_END}", summary_start("desk"));
    let source = InsertSource::Log {
        label: "file".into(),
    };
    let unmasked = |text: &str| (text.to_owned(), 0);
    let (text, _) = compose(&forged, &[source], "now", unmasked).expect("composed");
    insert(&n, &request(&n, shown(&n, DAILY).await, &text))
        .await
        .expect("inserted");
    for summary in ["first\n", "second\n"] {
        n.svc
            .insert_summary("2026-10-22", "desk", summary)
            .await
            .expect("summary");
    }
    let saved = n.read(DAILY);
    assert!(saved.contains(&text), "{saved}");
    assert_eq!(saved.matches(&summary_start("desk")).count(), 1, "{saved}");
    assert!(saved.contains("second") && !saved.contains("first"));
}

#[tokio::test]
async fn an_api_response_and_an_insert_take_turns() {
    async fn response(n: &Nx) -> AppendResponseNote {
        let target = ResponseNoteTarget::Existing { path: NOTE.into() };
        let target = SelectResponseNote { target };
        let selected = n.svc.select_response_target(target).await;
        AppendResponseNote {
            history_id: id(),
            selection: selected.expect("selected").selection,
            operation_id: id(),
        }
    }
    fn append(n: &Nx, p: AppendResponseNote) -> tokio::task::JoinHandle<R<ResponseNoteAppended>> {
        let svc = n.svc.clone();
        tokio::spawn(async move { svc.append_response(p, "payload".into()).await })
    }
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    let gate = pause_first_write(&mut n);
    // The response was selected before the insert, and waits for it.
    let earlier = response(&n).await;
    let inserting = start(&n, &request(&n, shown(&n, NOTE).await, TEXT));
    reached(&gate).await;
    let appending = append(&n, earlier);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(n.read(NOTE), "keep\n");
    reached(&gate).await;
    inserting.await.expect("joined").expect("inserted");
    assert_eq!(
        domain(appending.await.expect("joined")),
        NotesError::ResponseTargetChanged
    );
    let again = append(&n, response(&n).await).await;
    again.expect("joined").expect("selected again");
    let saved = n.read(NOTE);
    assert!(saved.starts_with("keep\n\n<!-- devbox:insert:"), "{saved}");
    for text in [TEXT, "payload"] {
        assert_eq!(saved.matches(text).count(), 1, "{saved}");
    }
    // The other way round: the note is not the one that was shown when the turn comes.
    let gate = pause_first_write(&mut n);
    let appending = append(&n, response(&n).await);
    reached(&gate).await;
    let p = request(&n, shown(&n, NOTE).await, TEXT);
    let inserting = start(&n, &p);
    tokio::time::sleep(Duration::from_millis(50)).await;
    reached(&gate).await;
    appending.await.expect("joined").expect("appended");
    assert_eq!(
        domain(inserting.await.expect("joined")),
        NotesError::InsertTargetChanged
    );
    assert_eq!(marks(&n.read(NOTE)), 1);
    assert!(receipt(&n, &p).is_none());
}
