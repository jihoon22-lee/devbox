use crate::files::{FileNames, GitConfig, Listed, ls_files};
use crate::fixture::script;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_half_filtered_git_listing_does_not_keep_a_full_batch_of_empty_slots() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let prefix = "p".repeat(64);
    let mut output = String::new();
    for dir in ["private", "src"] {
        for i in 0..1024 {
            output.push_str(&format!("{dir}/{prefix}/{i}.rs\0"));
        }
    }
    std::fs::write(root.join("git.names"), output).expect("two batches");
    let files = FileNames::new(GitConfig {
        program: script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#),
        max_files: 2048,
        ..GitConfig::default()
    });
    let listing = files.list(root, &[], &[root.join("private")]).await;
    assert!(!listing.truncated && !listing.failed);
    assert_eq!(listing.names.len(), 1024);
    assert_eq!(listing.hints.len(), listing.names.len());
    for capacity in [listing.names.capacity(), listing.hints.capacity()] {
        assert!(capacity - listing.names.len() < 1024, "capacity {capacity}");
    }
}

#[tokio::test]
async fn git_batches_keep_distinct_utf8_order_caps_and_matching_hints() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let program = script(&root.join("git"), r#"exec /usr/bin/cat "$0.names""#);
    let mut raw: Vec<_> = (0..2051).map(|i| format!("src/{i}.rs")).collect();
    raw[1023] = "private/a.rs".into();
    raw[1024] = "src/components/Needle.ts".into();
    raw[2047] = "src/한글/📦.md".into();
    raw[2048] = "web/dist/a.js".into();
    raw[2049] = ".hidden/a.rs".into();
    raw[2050] = "src/Needle.rs".into();
    let visible: Vec<_> = raw
        .iter()
        .filter(|s| s.starts_with("src/"))
        .cloned()
        .collect();
    let mut output = Vec::new();
    for (i, name) in raw.iter().enumerate() {
        if i == 1024 || i == 2048 {
            output.extend_from_slice(b"src/0.rs\0\0bad-\xff\0");
        }
        output.extend_from_slice(name.as_bytes());
        output.push(0);
    }
    output.extend_from_slice(b"src/0.rs\0\0bad-\xff\0");
    let exact = output.len();
    output.extend_from_slice("다음.rs\0".as_bytes());
    for (size, max_output, truncated) in [
        (exact, exact, false),
        (output.len(), output.len(), true),
        (output.len(), exact + 1, true),
    ] {
        std::fs::write(root.join("git.names"), &output[..size]).expect("Git output");
        let files = FileNames::new(GitConfig {
            program: program.clone(),
            max_files: raw.len(),
            max_output,
            ..GitConfig::default()
        });
        assert_eq!(
            ls_files(&files.git, root).await,
            Listed::Files(raw.clone(), truncated)
        );
        let listing = files
            .list(root, &["dist/".into()], &[root.join("private")])
            .await;
        assert!(!listing.failed);
        assert_eq!(listing.truncated, truncated);
        assert_eq!(*listing.names, visible);
        assert_eq!(listing.hints.len(), visible.len());
        let cancel = CancellationToken::new();
        let cached = crate::files::rank("needle", None, listing.paths("p"), false, 5, &cancel);
        let plain = visible.iter().map(|path| ("p", path.as_str()));
        assert_eq!(cached.0.len(), 2);
        assert_eq!(
            cached,
            crate::files::rank("needle", None, plain, false, 5, &cancel)
        );
    }
}

#[tokio::test]
async fn cancelled_or_failed_git_output_cannot_publish_a_prefix_or_replace_a_retry() {
    let folder = tempfile::tempdir().expect("fixture");
    let base = folder.path();
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".git")).expect("work tree");
    std::fs::write(root.join("fallback.rs"), "").expect("walk result");
    let output: String = (0..4096).map(|i| format!("stale/{i}.rs\0")).collect();
    std::fs::write(base.join("git.names"), output).expect("partial output");
    let files = FileNames::new(GitConfig {
        program: script(
            &base.join("git"),
            r#"
            if [ ! -e "$0.started" ]; then
                /usr/bin/cat "$0.names"
                : > "$0.started"
                exec sleep 30
            fi
            if [ ! -e "$0.failed" ]; then
                /usr/bin/cat "$0.names"
                : > "$0.failed"
                exit 1
            fi
            printf 'fresh.rs\0'
        "#,
        ),
        timeout: Duration::from_secs(30),
        ..GitConfig::default()
    });
    let cancel = CancellationToken::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        let stop = async {
            while !base.join("git.started").exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cancel.cancel();
        };
        let (listing, ()) = tokio::join!(files.list_cancellable(&root, &[], &[], &cancel), stop);
        assert!(listing.is_none());
    })
    .await
    .expect("cancel after Git wrote several batches");
    let failed = files.list(&root, &[], &[]).await;
    assert!(failed.failed && !failed.truncated);
    assert_eq!(failed.names.as_slice(), ["fallback.rs"]);
    let fresh = files.list(&root, &[], &[]).await;
    assert!(!fresh.failed && !fresh.truncated);
    assert_eq!(fresh.names.as_slice(), ["fresh.rs"]);
    let cached = files.list(&root, &[], &[]).await;
    assert!(std::sync::Arc::ptr_eq(&fresh.names, &cached.names));
    assert!(std::sync::Arc::ptr_eq(&fresh.hints, &cached.hints));
}

#[tokio::test]
async fn a_late_listing_cannot_replace_a_newer_result_for_the_same_root() {
    let folder = tempfile::tempdir().expect("fixture");
    let root = folder.path();
    let started = root.join("reading");
    let release = root.join("release");
    let hidden: String = (0..2048).map(|i| format!(".hidden/{i}.rs\0")).collect();
    std::fs::write(root.join("git.names"), hidden).expect("old listing prefix");
    let names = FileNames::new(GitConfig {
        program: script(
            &root.join("git"),
            &format!(
                "if mkdir '{0}' 2>/dev/null; then
                     while [ ! -e '{1}' ]; do sleep .01; done
                     /usr/bin/cat \"$0.names\"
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
    assert!(std::sync::Arc::ptr_eq(&fresh.hints, &cached.hints));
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
