//! A note that is made with the text in it.
use super::*;

#[tokio::test]
async fn a_new_note_holds_the_text_from_its_first_byte() {
    let mut n = fixture(&[("templates/log.md", "# {{title}}\n\nintro\n")]).await;
    let mut p = request(&n, new_note("ops", "장애"), TEXT);
    if let InsertTarget::New { template, .. } = &mut p.target {
        *template = Some("log".into());
    }
    let path = n.vault().join("ops/장애.md");
    let gate = pause_first_write(&mut n);
    let task = start(&n, &p);
    reached(&gate).await;
    // The receipt already says where the text may be, and no empty note was made.
    let attempt = receipt(&n, &p).expect("receipt");
    assert!(matches!(attempt.phase, Phase::Attempted));
    assert_eq!(attempt.target.path, "ops/장애.md");
    assert!(!path.exists());
    let watched = path.clone();
    let first_seen = std::thread::spawn(move || {
        let until = std::time::Instant::now() + WAIT;
        while std::time::Instant::now() < until {
            if let Ok(text) = std::fs::read_to_string(&watched) {
                return text;
            }
        }
        panic!("no note was made");
    });
    reached(&gate).await;
    let done = task.await.expect("joined").expect("inserted");
    assert_eq!(done.path, "ops/장애.md");
    let saved = n.read(&done.path);
    assert_eq!(first_seen.join().expect("watched"), saved);
    assert!(
        saved.starts_with("# 장애\n\nintro\n\n<!-- devbox:insert:"),
        "{saved}"
    );
    assert!(saved.ends_with(&format!(" -->\n{TEXT}\n")), "{saved}");
    assert_eq!(n.index_title(&done.path).await.expect("indexed"), "장애");
}

#[tokio::test]
async fn a_taken_name_goes_to_the_next_one() {
    let mut n = fixture(&[("ops/web.md", "old\n")]).await;
    // A folder and a link that leads nowhere take a name too.
    std::fs::create_dir(n.vault().join("ops/web 2.md")).expect("folder");
    std::os::unix::fs::symlink("gone.md", n.vault().join("ops/web 3.md")).expect("link");
    // And the fourth is taken right before it would be written.
    let raced = n.vault().join("ops/web 4.md");
    before_first_write(&mut n, move || {
        std::fs::write(&raced, "raced\n").expect("raced note");
    });
    let p = request(&n, new_note("ops", "web"), TEXT);
    let done = insert(&n, &p).await.expect("inserted");
    assert_eq!(done.path, "ops/web 5.md");
    assert_eq!(receipt(&n, &p).expect("receipt").target.path, done.path);
    assert!(
        n.read(&done.path)
            .starts_with("# web\n\n<!-- devbox:insert:")
    );
    assert_eq!(n.read("ops/web.md"), "old\n");
    assert_eq!(n.read("ops/web 4.md"), "raced\n");
    assert!(!n.vault().join("ops/gone.md").exists());
    assert_eq!(files(&n.vault()).len(), 3);
}

#[tokio::test]
async fn a_new_note_that_cannot_be_made_leaves_nothing() {
    let n = fixture(&[]).await;
    let mut unknown = new_note("ops", "a");
    if let InsertTarget::New { template, .. } = &mut unknown {
        *template = Some("none".into());
    }
    for (target, expected) in [
        (new_note("ops", "//"), NotesError::InvalidName),
        (
            unknown,
            NotesError::InvalidTemplate {
                problem: TemplateProblem::NotFound,
            },
        ),
    ] {
        assert_eq!(
            domain(insert(&n, &request(&n, target, TEXT)).await),
            expected
        );
    }
    assert!(files(&n.vault()).is_empty());
    assert!(!receipts(&n).exists());
}

#[tokio::test]
async fn review_a_late_dangling_link_takes_the_name_only() {
    let mut n = fixture(&[("ops/keep.md", "old")]).await;
    let raced = n.vault().join("ops/web.md");
    before_first_write(&mut n, move || {
        std::os::unix::fs::symlink("elsewhere", &raced).expect("occupied name");
    });
    let p = request(&n, new_note("ops", "web"), TEXT);
    let done = insert(&n, &p).await.expect("next free name");
    assert!(!n.vault().join("ops/elsewhere").exists());
    assert_eq!(done.path, "ops/web 2.md");
    assert_eq!(receipt(&n, &p).expect("receipt").target.path, done.path);
}

#[tokio::test]
async fn review_a_pruned_insert_can_only_answer_with_the_original_file() {
    let mut n = fixture(&[]).await;
    let p = request(&n, new_note("ops", "web"), TEXT);
    let first = insert(&n, &p).await.expect("first insert");
    assert_eq!(
        response_journal::prune_as::<InsertIntent>(&receipts(&n), 0, Duration::ZERO),
        1
    );
    assert!(receipt(&n, &p).is_none());
    n.restart();
    let again = insert(&n, &p).await.expect("old result");
    assert_eq!(again, first);
    let mut other = p.clone();
    other.text = "different".into();
    assert_eq!(
        domain(ask_again(&n, &other).await),
        NotesError::AppendOperationMismatch
    );
    let proof = receipts(&n)
        .join("finished")
        .join(format!("{}.json", p.operation_id));
    let saved = std::fs::read_to_string(&proof).expect("compact result");
    assert!(!saved.contains("target") && !saved.contains("title") && !saved.contains("one line"));
    std::fs::write(proof, "{").expect("torn result");
    assert_eq!(domain(insert(&n, &p).await), NotesError::AppendUncertain);
    assert_eq!(files(&n.vault()).len(), 1);
}

#[tokio::test]
async fn a_link_replacing_a_parent_cannot_receive_a_new_note_or_its_folders() {
    let mut n = fixture(&[("other/keep.md", "keep")]).await;
    let linked = n.vault().join("ops");
    before_first_write(&mut n, move || {
        std::os::unix::fs::symlink("other", &linked).expect("replaced parent");
    });
    let p = request(&n, new_note("ops/nested", "web"), TEXT);
    assert!(insert(&n, &p).await.is_err());
    assert!(!n.vault().join("other/nested").exists());
}
