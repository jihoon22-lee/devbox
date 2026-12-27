use crate::files::{FileNames, GitConfig};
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
