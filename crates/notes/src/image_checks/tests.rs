use super::*;
use crate::RenderNote;
use crate::fixture::*;
use std::fs;
use tokio_util::sync::CancellationToken;

const NOTE: &str = "d/a.md";
const PICTURE: &str = "d/local.png";

fn png(tag: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0".to_vec();
    bytes.resize(64, tag);
    bytes
}

async fn example() -> Nx {
    let n = fixture(&[(NOTE, "saved text with no pictures")]).await;
    n.write(PICTURE, png(0));
    n
}

fn note(markdown: &str) -> RenderNote {
    RenderNote {
        check_images: Some(true),
        path: Some(NOTE.into()),
        text: Some(format!("{markdown}\n\n{}", "x".repeat(16 * 1024))),
    }
}

async fn issue(n: &Nx, owner: Option<ChannelGeneration>) -> CheckNoteImages {
    let out = n
        .svc
        .render_for(
            note("![first][ref] ![second](local.png)\n\n[ref]: local.png"),
            owner,
        )
        .await
        .expect("draw");
    assert_eq!(out.html.matches("data:image/png;base64,").count(), 2);
    CheckNoteImages {
        path: NOTE.into(),
        token: out.image_token.expect("local token"),
    }
}

async fn current(n: &Nx, p: &CheckNoteImages) -> bool {
    n.svc
        .images_current(p.clone(), None)
        .await
        .expect("check")
        .current
}

#[tokio::test]
async fn replacement_checks_bytes_even_with_the_same_time_size_and_inode() -> T {
    let n = example().await;
    let p = issue(&n, None).await;
    assert!(current(&n, &p).await);
    let path = n.vault().join(PICTURE);
    let time = path.metadata()?.modified()?;
    n.write(PICTURE, png(1));
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(time)?;
    assert_eq!(path.metadata()?.modified()?, time);
    assert!(!current(&n, &p).await);
    let replaced = issue(&n, None).await;
    assert!(current(&n, &replaced).await);
    fs::remove_file(&path)?;
    assert!(!current(&n, &replaced).await);
    // A link to identical bytes outside the vault is still out of scope.
    let outside = n.home.join("picture.png");
    fs::write(&outside, png(1))?;
    std::os::unix::fs::symlink(outside, path)?;
    assert!(!current(&n, &replaced).await);
    Ok(())
}

#[tokio::test]
async fn path_channel_and_daemon_must_be_the_same() {
    let mut n = example().await;
    let lifetime = CancellationToken::new();
    let channel = ChannelGeneration::new(lifetime.clone());
    let p = issue(&n, Some(channel.clone())).await;
    let check = |req, owner| n.svc.images_current(req, Some(owner));
    assert!(
        check(p.clone(), channel.clone())
            .await
            .expect("live")
            .current
    );
    let other = ChannelGeneration::new(CancellationToken::new());
    assert!(!check(p.clone(), other).await.expect("other").current);
    assert!(!current(&n, &p).await);
    let mut moved = p.clone();
    moved.path = "d/b.md".into();
    assert!(!check(moved, channel.clone()).await.expect("path").current);
    lifetime.cancel();
    assert!(!check(p, channel).await.expect("expired").current);
    let old = issue(&n, None).await;
    n.restart();
    assert!(!current(&n, &old).await);
}

#[tokio::test]
async fn expiry_and_eviction_require_a_full_read() {
    let n = example().await;
    let old = issue(&n, None).await;
    n.advance(LIFETIME_MS - 1);
    assert!(current(&n, &old).await);
    n.advance(1);
    assert!(!current(&n, &old).await);
    let oldest = issue(&n, None).await;
    for _ in 1..MAX_CHECKS {
        issue(&n, None).await;
    }
    assert!(current(&n, &oldest).await);
    let newest = issue(&n, None).await;
    assert!(!current(&n, &oldest).await && current(&n, &newest).await);
    let entries = n.svc.s.image_checks.lock().expect("entries");
    assert_eq!(entries.entries.len(), MAX_CHECKS);
    assert!(
        entries
            .entries
            .iter()
            .all(|e| e.inputs.sources == ["local.png"])
    );
}

#[tokio::test]
async fn changed_vault_invalidates_both_live_and_unpublished_checks() -> T {
    let n = example().await;
    let p = issue(&n, None).await;
    let pending = n
        .svc
        .image_inputs(NOTE, &["local.png".into()], None)
        .expect("small");
    let backup = n.home.join("previous-vault");
    fs::rename(n.vault(), &backup)?;
    n.write(PICTURE, png(0));
    assert!(!current(&n, &p).await);
    n.svc.rescan().await.expect("new vault");
    fs::rename(n.vault(), n.home.join("replacement"))?;
    fs::rename(backup, n.vault())?;
    assert!(!current(&n, &p).await);
    assert!(n.svc.remember_images(pending, [0; 32]).is_none());
    Ok(())
}

#[tokio::test]
async fn checks_do_not_expand_the_set_of_loadable_images() {
    let n = example().await;
    for source in [
        "missing.png",
        "https://example.invalid/blocked",
        "//example.invalid/p",
        "local.png?private",
        "local.png#suffix",
        ".private.png",
        "../../outside",
    ] {
        let rendered = n
            .svc
            .render(note(&format!("![img]({source})")))
            .await
            .expect("fallback");
        assert!(rendered.image_token.is_none());
    }
    let too_many = vec!["a".into(); MAX_SOURCES + 1];
    assert!(n.svc.image_inputs(NOTE, &too_many, None).is_none());
    assert!(
        n.svc
            .image_inputs(NOTE, &["a".repeat(MAX_PATH_BYTES)], None)
            .is_none()
    );
    for text in [Some("![a](local.png)".to_owned()), None] {
        let out = n
            .svc
            .render(RenderNote {
                text,
                ..note("unused")
            })
            .await
            .expect("ordinary");
        assert!(out.image_token.is_none());
    }
    assert!(
        n.svc
            .s
            .image_checks
            .lock()
            .expect("checks")
            .entries
            .is_empty()
    );
}
