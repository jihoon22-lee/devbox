//! Images that come in pieces, and what is left of them.

use super::images::*;
use super::test_fixture::Fixture;
use crate::{
    AgentsError, AgentsService, create::new_id, prepare::private_dir, service::now_ms,
    state::AgentState,
};
use data_encoding::{BASE64, HEXLOWER};
use devbox_harness::model::ChatImage;
use devbox_protocol::Fail;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

pub(super) type Outcome<T> = Result<T, Fail<AgentsError>>;
type Change = fn(&mut AttachPiece);
pub(super) const DAY: i64 = 24 * 3_600_000;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(super) fn folder(f: &Fixture, task: &str) -> PathBuf {
    f.svc.paths.data_dir.join("agents").join(task)
}

/// An idle conversation with the folder that its preparation made.
pub(super) async fn conversation(f: &Fixture) -> String {
    let id = new_id();
    f.chat(&id, AgentState::Idle).await;
    private_dir(&folder(f, &id)).expect("folder of the task");
    id
}

pub(super) fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// `size` bytes that start like a PNG and are not the same anywhere else.
pub(super) fn png(size: usize) -> Vec<u8> {
    let rest = (0u32..).flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes());
    PNG.iter().copied().chain(rest).take(size).collect()
}

/// The piece of `bytes` at `offset`.
pub(super) fn piece(
    task: &str,
    image: &str,
    name: &str,
    bytes: &[u8],
    offset: usize,
) -> AttachPiece {
    let end = bytes.len().min(offset + PIECE_BYTES);
    AttachPiece {
        id: task.into(),
        image: image.into(),
        name: name.into(),
        size: bytes.len() as u64,
        sha256: HEXLOWER.encode(&Sha256::digest(bytes)),
        offset: offset as u64,
        data: BASE64.encode(&bytes[offset..end]),
    }
}

/// A small image in one piece. Its ID.
pub(super) async fn small(f: &Fixture, task: &str) -> String {
    let image = uuid();
    let state = f.svc.attach(piece(task, &image, "a.png", &png(100), 0));
    assert!(state.await.expect("attach").done.is_some());
    image
}

pub(super) fn get(task: &str, image: &str) -> GetAttachment {
    GetAttachment {
        id: task.into(),
        image: image.into(),
    }
}

pub(super) fn going_on(received: usize) -> AttachState {
    AttachState {
        received: received as u64,
        done: None,
    }
}

pub(super) fn whole(image: &str, name: &str, mime: &str, size: usize) -> AttachState {
    AttachState {
        received: size as u64,
        done: Some(ChatImage {
            id: image.into(),
            name: name.into(),
            mime: mime.into(),
            size: size as u64,
        }),
    }
}

#[track_caller]
pub(super) fn refused<T: std::fmt::Debug>(outcome: Outcome<T>, with: AgentsError) {
    match outcome {
        Err(Fail::Domain(error)) => assert_eq!(error, with),
        other => panic!("not refused: {other:?}"),
    }
}

/// Writes a file that was last changed at that time.
pub(super) fn written(path: &Path, at_ms: i64) {
    fs::write(path, "x").expect("file");
    let at = UNIX_EPOCH + Duration::from_millis(at_ms as u64);
    let file = fs::File::options().write(true).open(path).expect("file");
    file.set_modified(at).expect("time of the file");
}

/// The names in the task's folder of images, sorted.
pub(super) fn files(f: &Fixture, task: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder(f, task).join("images")) else {
        return vec![];
    };
    let names = entries.map(|entry| entry.expect("entry").file_name());
    let mut names: Vec<_> = names
        .map(|name| name.into_string().expect("name"))
        .collect();
    names.sort();
    names
}

/// The images that have a row, sorted.
pub(super) async fn rows(f: &Fixture, task: &str) -> Vec<String> {
    let task = task.to_owned();
    let read = f.svc.db.read(move |tx| {
        tx.prepare("SELECT id FROM agents_images WHERE chat=?1 ORDER BY id")?
            .query_map([task], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()
    });
    read.await.expect("rows")
}

pub(super) async fn sql(f: &Fixture, sql: String) {
    let write = f.svc.db.write(move |tx| tx.execute_batch(&sql));
    write.await.expect("sql");
}

#[tokio::test]
async fn only_waiting_images_are_listed() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let waiting = |id: String| f.svc.attachments(crate::GetAgent { id });
    let missing = new_id();
    refused(
        waiting(missing.clone()).await,
        AgentsError::NotFound { id: missing },
    );
    small(&f, &conversation(&f).await).await;
    let used = small(&f, &task).await;
    sql(
        &f,
        format!("UPDATE agents_images SET used=1 WHERE id='{used}'"),
    )
    .await;
    let partial = uuid();
    let first = piece(&task, &partial, "p.png", &png(PIECE_BYTES + 1), 0);
    assert!(f.svc.attach(first).await.expect("piece").done.is_none());
    let mut expected = [small(&f, &task).await, partial];
    expected.sort();
    let mut images = waiting(task).await.expect("waiting").images;
    images.sort();
    assert_eq!(images, expected);
}

#[tokio::test]
async fn a_piece_sent_twice_is_stored_once() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(1_258_291));
    let send = |at| f.svc.attach(piece(&task, &image, "a.png", &bytes, at));
    let (second, third) = (PIECE_BYTES, 2 * PIECE_BYTES);
    assert_eq!(send(0).await.expect("first"), going_on(second));
    // At once, as two windows would.
    let (one, other) = tokio::join!(send(second), send(second));
    let (stored, again) = if one.is_ok() {
        (one, other)
    } else {
        (other, one)
    };
    assert_eq!(stored.expect("second"), going_on(third));
    let received = third as u64;
    refused(again, AgentsError::ImageOffset { received });
    refused(send(second).await, AgentsError::ImageOffset { received });
    let done = whole(&image, "a.png", "image/png", bytes.len());
    assert_eq!(send(third).await.expect("third"), done);
    let kept = fs::read(folder(&f, &task).join("images").join(&image)).expect("image");
    assert!(kept == bytes, "the stored bytes differ");
    assert_eq!(files(&f, &task), [image.as_str()]);

    // The answer to the last piece was lost.
    for at in [third, 0] {
        assert_eq!(send(at).await.expect("again"), done);
    }
    let read = f.svc.attachment(get(&task, &image)).await.expect("read");
    assert_eq!(Some(read.image), done.done);
    assert!(BASE64.decode(read.data.as_bytes()).expect("base64") == bytes);
}

#[tokio::test]
async fn an_upload_goes_on_after_a_restart() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(1_258_291));
    let part = |at| piece(&task, &image, "a.png", &bytes, at);
    for at in [0, PIECE_BYTES] {
        f.svc.attach(part(at)).await.expect("piece");
    }
    let svc: std::sync::Arc<AgentsService> = f.again();
    let received = 2 * PIECE_BYTES as u64;
    refused(
        svc.attach(part(0)).await,
        AgentsError::ImageOffset { received },
    );
    let done = whole(&image, "a.png", "image/png", bytes.len());
    let last = svc.attach(part(2 * PIECE_BYTES)).await;
    assert_eq!(last.expect("last"), done);

    // It ended after the last piece was written and before the image was checked: there is no
    // piece left that would go on, so any will do.
    let images = folder(&f, &task).join("images");
    let name = format!("{image}.part");
    let undone = "UPDATE agents_images SET done=0,mime=NULL";
    sql(&f, undone.into()).await;
    fs::rename(images.join(&image), images.join(&name)).expect("back");
    let last = svc.attach(part(2 * PIECE_BYTES)).await;
    assert_eq!(last.expect("checked now"), done);

    // It ended between the new name and the row: the image comes once more.
    sql(&f, undone.into()).await;
    let last = svc.attach(part(2 * PIECE_BYTES)).await;
    refused(last, AgentsError::ImageOffset { received: 0 });
    for at in [0, PIECE_BYTES] {
        svc.attach(part(at)).await.expect("piece");
    }
    let last = svc.attach(part(2 * PIECE_BYTES)).await;
    assert_eq!(last.expect("last"), done);
    assert_eq!(files(&f, &task), [image]);
}

#[tokio::test]
async fn the_bytes_decide_the_kind() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let wrong = || AgentsError::ImageRefused {
        reason: ImageRefusal::Type,
    };
    for bytes in [
        &b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"[..],
        b"<?xml version=\"1.0\"?><svg/>",
        b"<!doctype html><script>alert(1)</script>",
        b"RIFF\x10\0\0\0WAVEfmt ",
        b"GIF88a",
        b" \x89PNG\r\n\x1a\n",
    ] {
        let sent = f.svc.attach(piece(&task, &uuid(), "a.png", bytes, 0));
        refused(sent.await, wrong());
    }
    assert_eq!(files(&f, &task), [""; 0]);
    assert_eq!(rows(&f, &task).await, [""; 0]);

    for (bytes, mime) in [
        (PNG, "image/png"),
        (b"\xff\xd8\xff\xe0", "image/jpeg"),
        (b"GIF87a..", "image/gif"),
        (b"GIF89a..", "image/gif"),
        (b"RIFF\x10\0\0\0WEBPVP8 ", "image/webp"),
    ] {
        let image = uuid();
        let sent = f.svc.attach(piece(&task, &image, "a.txt", bytes, 0)).await;
        let done = whole(&image, "a.txt", mime, bytes.len());
        assert_eq!(sent.expect("attach"), done);
        let removed = f.svc.remove_attachment(get(&task, &image)).await;
        removed.expect("remove");
    }

    // The first piece is too short to tell. The whole of it is not one after all.
    let (image, bytes) = (uuid(), b"\x89PNG is a kind of image");
    let mut first = piece(&task, &image, "a.png", bytes, 0);
    first.data = BASE64.encode(&bytes[..4]);
    assert_eq!(f.svc.attach(first).await.expect("first"), going_on(4));
    let rest = f.svc.attach(piece(&task, &image, "a.png", bytes, 4));
    refused(rest.await, wrong());
    assert_eq!(files(&f, &task), [""; 0]);
    assert_eq!(rows(&f, &task).await, [""; 0]);
}

#[tokio::test]
async fn a_wrong_hash_leaves_nothing() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(PIECE_BYTES + 10));
    let mut changed = bytes.clone();
    changed[PIECE_BYTES + 5] ^= 1;
    let first = f.svc.attach(piece(&task, &image, "a.png", &bytes, 0));
    assert_eq!(first.await.expect("first"), going_on(PIECE_BYTES));
    let mut last = piece(&task, &image, "a.png", &bytes, PIECE_BYTES);
    last.data = BASE64.encode(&changed[PIECE_BYTES..]);
    let reason = ImageRefusal::Hash;
    refused(
        f.svc.attach(last).await,
        AgentsError::ImageRefused { reason },
    );
    assert_eq!(files(&f, &task), [""; 0]);
    assert_eq!(rows(&f, &task).await, [""; 0]);
}

#[tokio::test]
async fn ten_mebibytes_and_one_byte_is_refused() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    // Only what is announced counts here, so the bytes need not come.
    let announce = |size: u64| {
        let mut first = piece(&task, &uuid(), "a.png", &png(100), 0);
        first.size = size;
        f.svc.attach(first)
    };
    let refusal = |reason| AgentsError::ImageRefused { reason };
    refused(announce(IMAGE_BYTES + 1).await, refusal(ImageRefusal::Size));
    refused(announce(u64::MAX).await, refusal(ImageRefusal::Size));
    assert_eq!(rows(&f, &task).await, [""; 0]);
    assert_eq!(files(&f, &task), [""; 0]);
    announce(IMAGE_BYTES).await.expect("exactly 10 MiB");
    // Together they are too much for one instruction.
    refused(announce(100).await, refusal(ImageRefusal::Size));
    assert_eq!(files(&f, &task).len(), 1);

    // An instruction has it: the next one may have as much again, but not a ninth image.
    sql(&f, "UPDATE agents_images SET used=1".into()).await;
    for _ in 0..IMAGE_COUNT {
        small(&f, &task).await;
    }
    refused(announce(100).await, refusal(ImageRefusal::Count));
    assert_eq!(files(&f, &task).len(), 1 + IMAGE_COUNT);
    assert_eq!(rows(&f, &task).await.len(), 1 + IMAGE_COUNT);
    // Those of another conversation do not count.
    small(&f, &conversation(&f).await).await;
}

#[tokio::test]
async fn an_image_belongs_to_one_task() {
    let f = Fixture::new();
    let (task, other) = (conversation(&f).await, conversation(&f).await);
    let (image, bytes) = (uuid(), png(PIECE_BYTES + 10));
    let first = f.svc.attach(piece(&task, &image, "a.png", &bytes, 0));
    first.await.expect("first");
    let last = piece(&task, &image, "a.png", &bytes, PIECE_BYTES);
    let missing = |image: &str| AgentsError::ImageMissing { id: image.into() };
    refused(f.svc.attachment(get(&task, &image)).await, missing(&image));
    for done in [false, true] {
        let mut others = vec![last.clone(); 4];
        others[0].id = other.clone();
        others[1].name = "b.png".into();
        others[2].size += 1;
        others[3].sha256 = "0".repeat(64);
        for p in others {
            refused(f.svc.attach(p).await, AgentsError::InvalidInput);
        }
        refused(f.svc.attachment(get(&other, &image)).await, missing(&image));
        let removed = f.svc.remove_attachment(get(&other, &image)).await;
        removed.expect("nothing to remove");
        assert_eq!(rows(&f, &task).await, std::slice::from_ref(&image));
        assert_eq!(files(&f, &task).len(), 1);
        if !done {
            f.svc.attach(last.clone()).await.expect("last");
        }
    }
    assert_eq!(files(&f, &other), [""; 0]);
    let read = f.svc.attachment(get(&task, &image)).await;
    assert_eq!(read.expect("its own").image.size, bytes.len() as u64);
}

#[tokio::test]
async fn files_are_private() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let images = folder(&f, &task).join("images");
    let image = small(&f, &task).await;
    let mut first = piece(&task, &uuid(), "b.png", &png(100), 0);
    first.size += 1;
    let started = first.image.clone();
    f.svc.attach(first.clone()).await.expect("first");
    let mode = |path: &PathBuf| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode(&images), 0o700);
    let part = images.join(format!("{started}.part"));
    for file in [&images.join(&image), &part] {
        assert_eq!(mode(file), 0o600);
    }

    // A link in the place of a file.
    let outside = f.svc.paths.home.join("outside");
    fs::create_dir(&outside).expect("folder");
    let kept = outside.join(&image);
    fs::write(&kept, "사용자의 것").expect("file");
    fs::remove_file(&part).expect("owned file");
    symlink(&kept, &part).expect("link");
    let written = f.svc.attach(first).await;
    assert!(matches!(written, Err(Fail::Internal(_))), "{written:?}");
    fs::rename(images.join(&image), images.join("was")).expect("away");
    symlink(&kept, images.join(&image)).expect("link");
    let read = f.svc.attachment(get(&task, &image)).await;
    assert!(matches!(read, Err(Fail::Internal(_))), "{read:?}");
    // And in the place of the folder.
    fs::rename(&images, folder(&f, &task).join("away")).expect("away");
    symlink(&outside, &images).expect("link");
    let next = f.svc.attach(piece(&task, &uuid(), "c.png", &png(100), 0));
    let read = f.svc.attachment(get(&task, &image));
    for failed in [next.await.map(|_| ()), read.await.map(|_| ())] {
        let Err(Fail::Internal(said)) = failed else {
            panic!("a link was followed: {failed:?}");
        };
        let path = f.svc.paths.home.to_string_lossy().into_owned();
        assert!(!said.contains(&path) && !said.contains(".png"), "{said}");
    }
    let removed = f.svc.remove_attachment(get(&task, &image)).await;
    removed.expect("its row goes");
    f.svc
        .remove_unused_images(now_ms() + 8 * DAY)
        .await
        .expect("swept");
    assert_eq!(rows(&f, &task).await, [""; 0]);
    assert_eq!(files(&f, &task), [image.as_str()]);
    assert_eq!(fs::read(&kept).expect("file"), "사용자의 것".as_bytes());
}

#[tokio::test]
async fn unused_images_go_after_a_week() {
    let f = Fixture::new();
    let (task, bare) = (conversation(&f).await, conversation(&f).await);
    let now = now_ms();
    let old = small(&f, &task).await;
    let sent = small(&f, &task).await;
    let young = small(&f, &task).await;
    for (image, days, used) in [(&old, 8, 0), (&sent, 8, 1), (&young, 6, 0)] {
        let at = now - days * DAY;
        let set = format!("UPDATE agents_images SET at_ms={at},used={used} WHERE id='{image}'");
        sql(&f, set).await;
    }
    // Files that no row names: of an upload that was cut off, and in a conversation without any.
    let images = folder(&f, &task).join("images");
    private_dir(&folder(&f, &bare).join("images")).expect("folder");
    written(&images.join(format!("{}.part", uuid())), now - 8 * DAY);
    written(
        &folder(&f, &bare).join("images").join(uuid()),
        now - 8 * DAY,
    );
    // Not long ago: the database may be an older one that was put back.
    let fresh = uuid();
    written(&images.join(&fresh), now - 6 * DAY);
    // What Devbox did not name, and a task that this database does not know, such as after an
    // older one was put back.
    written(&images.join("note.txt"), now - 8 * DAY);
    let unknown = new_id();
    private_dir(&folder(&f, &unknown).join("images")).expect("folder");
    let unknown_image = folder(&f, &unknown).join("images").join(uuid());
    written(&unknown_image, now - 8 * DAY);

    f.svc.hourly(now).await.expect("hourly");
    let mut there = vec![sent.clone(), young.clone()];
    there.sort();
    assert_eq!(rows(&f, &task).await, there);
    there.extend([fresh, "note.txt".into()]);
    there.sort();
    assert_eq!(files(&f, &task), there);
    assert_eq!(files(&f, &bare), [""; 0]);
    assert_eq!(files(&f, &unknown).len(), 1);
    let gone = f.svc.attachment(get(&task, &old)).await;
    refused(gone, AgentsError::ImageMissing { id: old });

    // Its file is gone, however that came.
    fs::remove_file(images.join(&young)).expect("owned file");
    let gone = f.svc.attachment(get(&task, &young)).await;
    refused(gone, AgentsError::ImageMissing { id: young });
}

#[tokio::test]
async fn only_an_unused_image_is_removed() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (unused, sent) = (small(&f, &task).await, small(&f, &task).await);
    sql(
        &f,
        format!("UPDATE agents_images SET used=1 WHERE id='{sent}'"),
    )
    .await;
    let mut first = piece(&task, &uuid(), "b.png", &png(100), 0);
    first.size += 1;
    f.svc.attach(first.clone()).await.expect("first");
    // Twice, and one that never was.
    for image in [&unused, &sent, &first.image, &unused, &uuid()] {
        let removed = f.svc.remove_attachment(get(&task, image)).await;
        removed.expect("remove");
    }
    assert_eq!(rows(&f, &task).await, std::slice::from_ref(&sent));
    assert_eq!(files(&f, &task), [sent]);
}

#[tokio::test]
async fn only_an_open_conversation_takes_images() {
    let f = Fixture::new();
    let send = |task: &str| f.svc.attach(piece(task, &uuid(), "a.png", &png(100), 0));
    let unknown = new_id();
    refused(
        send(&unknown).await,
        AgentsError::NotFound {
            id: unknown.clone(),
        },
    );
    assert!(!folder(&f, &unknown).exists());

    let terminal = conversation(&f).await;
    let cli = "UPDATE agents_tasks SET body=json_set(body,'$.mode','cli') WHERE id=";
    sql(&f, format!("{cli}'{terminal}'")).await;
    refused(send(&terminal).await, AgentsError::NotChat {});

    // Its preparation takes no folder that is there already.
    let early = new_id();
    f.chat(&early, AgentState::Preparing).await;
    let state = "preparing".to_owned();
    refused(send(&early).await, AgentsError::BadState { state });
    assert!(!folder(&f, &early).exists());
    assert_eq!(rows(&f, &early).await, [""; 0]);

    // What a closed one has can be looked at, and removed if it was never sent.
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let closed = "state='closed',body=json_set(body,'$.state','closed')";
    sql(
        &f,
        format!("UPDATE agents_tasks SET {closed} WHERE id='{task}'"),
    )
    .await;
    let state = "closed".to_owned();
    refused(send(&task).await, AgentsError::BadState { state });
    let read = f.svc.attachment(get(&task, &image)).await;
    assert_eq!(read.expect("read").image.id, image);
    let removed = f.svc.remove_attachment(get(&task, &image)).await;
    removed.expect("remove");
    assert_eq!(files(&f, &task), [""; 0]);
}

/// What is no piece of an image is refused before anything is looked up or written.
#[tokio::test]
async fn a_malformed_piece_is_refused() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let bytes = png(100);
    let good = piece(&task, &uuid(), &"가".repeat(120), &bytes, 0);
    let wrong: [(&str, Change); 17] = [
        ("task above", |p| p.id = "../a".into()),
        ("task shape", |p| p.id = format!("a{}", "A".repeat(32))),
        ("image above", |p| p.image = "../../x".into()),
        ("image case", |p| p.image = p.image.to_uppercase()),
        ("image dashes", |p| p.image = p.image.replace('-', "")),
        ("image braces", |p| p.image = format!("{{{}}}", p.image)),
        ("no name", |p| p.name = String::new()),
        ("long name", |p| p.name = "a".repeat(121)),
        ("folder", |p| p.name = "a/b.png".into()),
        ("line", |p| p.name = "a\nb.png".into()),
        ("hash case", |p| p.sha256 = "A".repeat(64)),
        ("hash length", |p| p.sha256 = "a".repeat(63)),
        ("base64", |p| p.data = "?".repeat(8)),
        ("no data", |p| p.data = String::new()),
        ("big piece", |p| {
            p.size = IMAGE_BYTES;
            p.data = BASE64.encode(&png(PIECE_BYTES + 1));
        }),
        ("beyond the end", |p| p.offset = 1),
        ("far beyond", |p| p.offset = u64::MAX),
    ];
    for (what, change) in wrong {
        let mut p = good.clone();
        change(&mut p);
        match f.svc.attach(p).await {
            Err(Fail::Domain(AgentsError::InvalidInput)) => {}
            other => panic!("{what}: {other:?}"),
        }
    }
    assert!(!folder(&f, &task).join("images").exists());
    for (id, image) in [("../a", good.image.as_str()), (&task, "../run.sh")] {
        refused(
            f.svc.attachment(get(id, image)).await,
            AgentsError::InvalidInput,
        );
        let removed = f.svc.remove_attachment(get(id, image)).await;
        refused(removed, AgentsError::InvalidInput);
    }
    f.svc.attach(good).await.expect("the good one");
}
