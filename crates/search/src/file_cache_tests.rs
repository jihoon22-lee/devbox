use crate::files::{FileNames, GitConfig, Listed, ls_files};
use crate::fixture::script;
use std::time::Duration;

#[tokio::test]
async fn a_late_listing_cannot_replace_a_newer_result_for_the_same_root() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let started = root.join("reading");
    let release = root.join("release");
    let names = FileNames::new(GitConfig {
        program: script(
            &root.join("git"),
            &format!(
                "if mkdir '{0}' 2>/dev/null; then
                     while [ ! -e '{1}' ]; do sleep .01; done
                     printf 'old.rs\\0'
                 else
                     printf 'current.rs\\0'
                 fi",
                started.display(),
                release.display(),
            ),
        ),
        timeout: Duration::from_secs(10),
        ..GitConfig::default()
    });
    let newer = async {
        while !started.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let fresh = names.list(root, &[], &[]).await;
        std::fs::write(&release, "").expect("finish first read");
        fresh
    };
    let (earlier, fresh) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(names.list(root, &[], &[]), newer)
    })
    .await
    .expect("overlapping searches");
    assert!(!earlier.failed);
    assert_eq!(earlier.names.as_slice(), ["old.rs"]);
    assert_eq!(fresh.names.as_slice(), ["current.rs"]);
    let cached = names.list(root, &[], &[]).await;
    assert!(std::sync::Arc::ptr_eq(&fresh.names, &cached.names));
}

#[tokio::test]
async fn git_listing_rejects_malformed_names_before_comparing_relative_paths() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let mut output = Vec::new();
    for name in [
        "한글/첫째.rs",
        "/absolute.rs",
        "src//empty.rs",
        "folder/",
        "../escape.rs",
        "src/../back.rs",
        "./local.rs",
        "dir/./local.rs",
        ".hidden",
        "nested/.hidden/file",
        "nested/.trash/toss",
        "nested/.git/index",
        "tmp/.devbox-tmp-test",
        "한글/첫째.rs",
        r"src/a\b.rs",
        "line\nbreak",
        "끝/😀.md",
    ] {
        output.extend_from_slice(name.as_bytes());
        output.push(0);
    }
    output.extend_from_slice(b"\0bad-\xff.rs\0");
    std::fs::write(root.join("git.names"), output).expect("NUL-delimited names");
    let files = FileNames::new(GitConfig {
        program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
        ..GitConfig::default()
    });
    let listing = files.list(root, &[], &[root.join("private")]).await;
    assert!(!listing.failed && !listing.truncated);
    assert_eq!(
        listing.names.as_slice(),
        ["한글/첫째.rs", r"src/a\b.rs", "line\nbreak", "끝/😀.md"]
    );
    assert_eq!(listing.hints.len(), listing.names.len());
}

#[tokio::test]
async fn private_git_names_match_whole_components_and_the_current_settings() {
    let folder = tempfile::tempdir().expect("fixture");
    let files = FileNames::new(GitConfig {
        program: script(
            &folder.path().join("git"),
            r#"printf 'src/비밀/a\0src/비밀2/a\0src/비밀\0dist/out\0keep\0'"#,
        ),
        ..GitConfig::default()
    });
    for root in [folder.path().join("repo"), "parent/repo".into()] {
        let parent = root.parent().expect("parent");
        let private = [parent.join("repo2"), root.join("src/./비밀/")];
        let first = files.list(&root, &[], &private).await;
        assert_eq!(first.names.as_slice(), ["src/비밀2/a", "dist/out", "keep"]);
        let glob = ["dist/".to_owned()];
        let filtered = files.list(&root, &glob, &private).await;
        assert_eq!(filtered.names.as_slice(), ["src/비밀2/a", "keep"]);
        let changed = files.list(&root, &glob, &[root.join("keep")]).await;
        assert_eq!(
            changed.names.as_slice(),
            ["src/비밀/a", "src/비밀2/a", "src/비밀"]
        );
        for ancestor in [root.clone(), parent.to_owned()] {
            let hidden = files.list(&root, &[], &[ancestor]).await;
            assert!(hidden.names.is_empty() && !hidden.failed && !hidden.truncated);
        }
    }
}

#[tokio::test]
async fn git_listing_counts_distinct_utf8_names_before_applying_the_file_cap() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let mut git = GitConfig {
        program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
        max_files: 3,
        ..GitConfig::default()
    };
    let mut output = b"z\0\0bad-\xff\0".to_vec();
    output.extend_from_slice("한글/둘.rs\0a\0z\0한글/둘.rs\0".as_bytes());
    output.extend_from_slice(b"\xff\0\0");
    let expected = ["z", "한글/둘.rs", "a"].map(str::to_owned).to_vec();
    let data = root.join("git.names");
    std::fs::write(&data, &output).expect("exact cap with trailing duplicates");
    assert_eq!(
        ls_files(&git, root).await,
        Listed::Files(expected.clone(), false)
    );
    let end = output.len();
    output.extend_from_slice("다음.rs\0".as_bytes());
    std::fs::write(&data, output).expect("one more entry");
    assert_eq!(
        ls_files(&git, root).await,
        Listed::Files(expected.clone(), true)
    );
    git.max_files = usize::MAX;
    git.max_output = end + 1;
    assert_eq!(ls_files(&git, root).await, Listed::Files(expected, true));
}

#[tokio::test]
async fn git_listing_drops_filtered_storage_but_keeps_the_original_cap() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let mut output = String::new();
    for i in 0..2048 {
        output.push_str(&format!("src/.hidden/{i}.rs\0"));
    }
    output.push_str("visible.rs\0");
    std::fs::write(root.join("git.names"), output).expect("hidden names followed by a visible one");
    let files = FileNames::new(GitConfig {
        program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
        max_files: 2048,
        ..GitConfig::default()
    });
    let listing = files.list(root, &[], &[]).await;
    assert!(listing.truncated && !listing.failed);
    assert!(listing.names.is_empty() && listing.hints.is_empty());
    assert_eq!(listing.names.capacity(), 0);
}

#[tokio::test]
async fn capped_git_listing_does_not_cache_spare_slots_past_the_limit() {
    for parent in ["a", &"a".repeat(64)] {
        let folder = tempfile::tempdir().expect("fixture");
        let root = folder.path();
        let limit = 1025;
        let mut output = String::new();
        for i in 0..=limit {
            output.push_str(&format!("{parent}/{i}.rs\0"));
        }
        std::fs::write(root.join("git.names"), output).expect("one more than the limit");
        let files = FileNames::new(GitConfig {
            program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
            max_files: limit,
            ..GitConfig::default()
        });
        let listing = files.list(root, &[], &[]).await;
        assert!(listing.truncated && !listing.failed);
        assert_eq!(listing.names.len(), limit);
        assert_eq!(listing.names.capacity(), limit);
    }
}

#[tokio::test]
async fn git_visibility_agrees_with_the_component_rules_across_batches() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let parts = [
        "",
        ".",
        "..",
        ".git",
        ".trash",
        ".devbox-tmp-x",
        ".env",
        "a.b",
        "한글",
        "📦",
        "a\nb",
        r"a\b",
        "git",
        "trash",
        "devbox-tmp-x",
        "a.git",
    ];
    let mut expected = Vec::new();
    let mut output = Vec::new();
    for parent in parts {
        for leaf in parts {
            let name = format!("{parent}/{leaf}");
            output.extend_from_slice(name.as_bytes());
            output.push(0);
            if name
                .split('/')
                .all(|c| !c.is_empty() && !c.starts_with('.'))
                && !devbox_documents::is_internal(&name)
            {
                expected.push(name);
            }
        }
    }
    std::fs::write(root.join("git.names"), output).expect("relative names");
    let files = FileNames::new(GitConfig {
        program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
        ..GitConfig::default()
    });
    let listing = files.list(root, &[], &[]).await;
    assert!(!listing.failed && !listing.truncated);
    assert_eq!(listing.names.as_slice(), expected);
    assert_eq!(listing.hints.len(), expected.len());
}
