//! What is left of images when a write is cut off, a disk or a clock is wrong, or many come at
//! once.

use super::image_folder::Folder;
use super::images::*;
use super::images_tests::*;
use super::test_fixture::Fixture;
use crate::{AgentsError, DeleteHistory, service::now_ms};
use std::{
    cell::RefCell,
    collections::HashSet,
    fs::{self, File},
    io,
    os::unix::fs::symlink,
    time::Duration,
};

const HOUR: i64 = 3_600_000;

/// A piece that is being written when the record of its task is deleted leaves no folder behind.
#[tokio::test]
async fn a_late_piece_does_not_bring_a_deleted_task_back() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(PIECE_BYTES + 10));
    let part = |at| piece(&task, &image, "a.png", &bytes, at);
    f.svc.attach(part(0)).await.expect("first");
    let closed = "state='closed',body=json_set(body,'$.state','closed','$.worktreePath',NULL)";
    sql(&f, format!("UPDATE agents_tasks SET {closed}")).await;

    let writing = f.svc.chats.images.lock().await;
    let (svc, ids) = (f.svc.clone(), vec![task.clone()]);
    let deletion = tokio::spawn(async move {
        svc.delete_history(DeleteHistory {
            ids,
            confirmed_cleanup: vec![],
        })
        .await
    });
    let soon = Duration::from_secs(30);
    let gone = tokio::time::timeout(soon, async {
        while !rows(&f, &task).await.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    gone.await.expect("the rows go");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(folder(&f, &task).exists(), "the writer still has it");
    drop(writing);
    let ended = tokio::time::timeout(soon, deletion).await.expect("it ends");
    assert_eq!(
        ended.expect("run").expect("delete").deleted,
        [task.as_str()]
    );
    assert!(!folder(&f, &task).exists());
    refused(
        f.svc.attach(part(PIECE_BYTES)).await,
        AgentsError::NotFound { id: task.clone() },
    );
    assert!(!folder(&f, &task).exists());
}

/// The folder is looked at once. A link that gets its name after that leads nothing astray.
#[tokio::test]
async fn a_folder_that_is_replaced_meanwhile_is_still_the_one() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let kept = small(&f, &task).await;
    let (own, bytes) = (folder(&f, &task), png(100));
    let held = Folder::open(&own).expect("open").expect("there");

    let (images, away) = (own.join("images"), own.join("away"));
    let outside = f.svc.paths.home.join("outside");
    fs::create_dir(&outside).expect("folder");
    let new = piece(&task, &uuid(), "b.png", &bytes, 0);
    let theirs = [
        kept.clone(),
        format!("{kept}.part"),
        new.image.clone(),
        format!("{}.part", new.image),
    ];
    for name in &theirs {
        written(&outside.join(name), 0);
    }
    fs::rename(&images, &away).expect("away");
    symlink(&outside, &images).expect("link");

    assert!(held.read(&kept).expect("read") == Some(bytes.clone()));
    assert_eq!(held.add(&new, &bytes).expect("add"), Ok(100));
    assert_eq!(
        held.finish(&new, File::sync_all).expect("finish"),
        Ok("image/png")
    );
    assert!(fs::read(away.join(&new.image)).expect("image") == bytes);
    held.remove(&new.image);
    let now = now_ms();
    held.remove_unnamed(&HashSet::new(), now + HOUR)
        .expect("look");
    assert_eq!(fs::read_dir(&away).expect("folder").count(), 0);
    for name in &theirs {
        assert_eq!(fs::read(outside.join(name)).expect("theirs"), b"x");
    }
}

/// `done` is only said of an image that a loss of power cannot take: its bytes are on the disk,
/// and then its name.
#[tokio::test]
async fn what_is_not_on_the_disk_is_sent_again() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(PIECE_BYTES + 10));
    let part = |at| piece(&task, &image, "a.png", &bytes, at);
    let last = PIECE_BYTES;
    let held = || {
        let held = Folder::open(&folder(&f, &task)).expect("open");
        held.expect("there")
    };
    for fails_at in [1, 2] {
        f.svc.attach(part(0)).await.expect("first");
        let added = held().add(&part(last), &bytes[last..]).expect("add");
        assert_eq!(added, Ok(bytes.len() as u64));
        let asked = RefCell::new(vec![]);
        let finished = held().finish(&part(last), |file| {
            let is_folder = file.metadata()?.is_dir();
            asked.borrow_mut().push((is_folder, files(&f, &task)));
            if asked.borrow().len() == fails_at {
                return Err(io::Error::other("the disk"));
            }
            Ok(())
        });
        assert!(finished.is_err(), "{finished:?}");
        let steps = [
            (false, vec![format!("{image}.part")]),
            (true, vec![image.clone()]),
        ];
        assert_eq!(asked.into_inner(), steps[..fails_at]);
        // Asked again, the disk can say that all is well. So nothing stays that could be asked.
        assert_eq!(files(&f, &task), [""; 0]);
        let sent = f.svc.attach(part(last)).await;
        refused(sent, AgentsError::ImageOffset { received: 0 });
    }
    f.svc.attach(part(0)).await.expect("first");
    let done = whole(&image, "a.png", "image/png", bytes.len());
    assert_eq!(f.svc.attach(part(last)).await.expect("last"), done);
}

/// As a full disk leaves it.
#[tokio::test]
async fn a_piece_that_was_written_in_part_is_gone_on_with() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let (image, bytes) = (uuid(), png(2 * PIECE_BYTES));
    let send = |at| f.svc.attach(piece(&task, &image, "a.png", &bytes, at));
    send(0).await.expect("first");
    let part = folder(&f, &task)
        .join("images")
        .join(format!("{image}.part"));
    let there = PIECE_BYTES + 1000;
    fs::write(&part, &bytes[..there]).expect("half a piece");
    let received = there as u64;
    refused(
        send(PIECE_BYTES).await,
        AgentsError::ImageOffset { received },
    );
    let done = whole(&image, "a.png", "image/png", bytes.len());
    assert_eq!(send(there).await.expect("the rest"), done);
    let kept = image_path(&f.svc.paths, &task, &image);
    assert!(fs::read(kept).expect("image") == bytes);
    assert_eq!(files(&f, &task), [image]);
}

#[tokio::test]
async fn the_limits_hold_for_images_that_come_at_once() {
    let f = Fixture::new();
    let (many, big) = (conversation(&f).await, conversation(&f).await);
    let first = |task: &str, size: u64| {
        let mut first = piece(task, &uuid(), "a.png", &png(100), 0);
        first.size = size;
        f.svc.attach(first)
    };
    for (task, sizes, reason) in [
        (&many, vec![1000; IMAGE_COUNT + 1], ImageRefusal::Count),
        (&big, vec![6 * 1024 * 1024; 2], ImageRefusal::Size),
    ] {
        let taken = sizes.len() - 1;
        let sent = futures::future::join_all(sizes.iter().map(|size| first(task, *size))).await;
        let (stored, others): (Vec<_>, Vec<_>) = sent.into_iter().partition(Result::is_ok);
        assert_eq!(stored.len(), taken);
        for other in others {
            refused(other, AgentsError::ImageRefused { reason });
        }
        assert_eq!(rows(&f, task).await.len(), taken);
        assert_eq!(files(&f, task).len(), taken);
    }
}

/// One look at a clock that is a week ahead, as after a sleep of the PC, deletes nothing.
#[tokio::test]
async fn a_clock_that_is_ahead_takes_no_image() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let stray = uuid();
    let now = now_ms();
    written(&folder(&f, &task).join("images").join(&stray), now);
    let mut both = vec![image.clone(), stray];
    both.sort();
    let look = async |at: i64, there: &[String]| {
        f.svc.hourly(at).await.expect("hourly");
        assert_eq!(files(&f, &task), there, "{} hours", (at - now) / HOUR);
    };
    look(now, &both).await;
    look(now + 8 * DAY, &both).await;
    // It was set right: the next looks are a day later, and all is younger than a week.
    look(now + HOUR, &both).await;
    look(now + 26 * HOUR, &both).await;
    look(now + 3 * DAY, &both).await;

    // The PC was off for some weeks: it goes on after three hours.
    look(now + 30 * DAY, &both).await;
    look(now + 30 * DAY + 2 * HOUR, &both).await;
    look(now + 30 * DAY + 3 * HOUR, &[]).await;
    assert_eq!(rows(&f, &task).await, [""; 0]);
}

/// Each is held whole, twice for a moment.
#[tokio::test]
async fn whole_images_are_read_two_at_a_time() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let reads = f.svc.chats.image_reads.0.clone();
    assert_eq!(reads.available_permits(), 2);
    let others = reads.acquire_many(2).await.expect("both");
    let mut third = std::pin::pin!(f.svc.attachment(get(&task, &image)));
    let soon = tokio::time::timeout(Duration::from_millis(200), &mut third).await;
    assert!(soon.is_err(), "it did not wait: {soon:?}");
    drop(others);
    let read = tokio::time::timeout(Duration::from_secs(20), third).await;
    let read = read.expect("its turn").expect("read");
    assert_eq!(read.image.id, image);
    assert_eq!(f.svc.chats.image_reads.0.available_permits(), 2);
}

#[tokio::test]
async fn resuming_requires_a_private_single_link_and_preview_checks_the_digest() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let task = conversation(&f).await;
    let images = folder(&f, &task).join("images");
    let image = small(&f, &task).await;
    let mut changed = png(100);
    changed[99] ^= 1;
    fs::write(images.join(&image), changed).expect("replace");
    refused(
        f.svc.attachment(get(&task, &image)).await,
        AgentsError::ImageMissing { id: image },
    );
    let bytes = png(PIECE_BYTES + 1);
    for linked in [true, false] {
        let image = uuid();
        let send = |offset| f.svc.attach(piece(&task, &image, "a.png", &bytes, offset));
        send(0).await.expect("begin");
        let path = images.join(format!("{image}.part"));
        if linked {
            fs::hard_link(&path, images.join("other")).expect("link");
        } else {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("mode");
        }
        assert!(send(PIECE_BYTES).await.is_err());
        assert_eq!(
            fs::metadata(path).expect("untouched").len(),
            PIECE_BYTES as u64
        );
    }
}
