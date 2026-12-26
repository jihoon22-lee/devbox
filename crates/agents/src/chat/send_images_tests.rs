//! Which images an instruction may carry, and what its tool gets of them.

use super::images::*;
use super::images_tests::*;
use super::model::*;
use super::queue::change;
use super::send_images::load;
use super::store::content_hash;
use super::submit::{Refusal, submit};
use super::test_fixture::Fixture;
use crate::AgentsError;
use data_encoding::BASE64;
use devbox_harness::{
    adapter::{ChatContent, ChatFeatures, Family, InstructImage, tool},
    model::{ChatImage, ChatItemBody},
};
use std::{fs, os::unix::fs::symlink};

const TAKES: ChatFeatures = ChatFeatures {
    steer: true,
    compact: true,
    slash_text: true,
    stops_subagents: false,
    work: true,
    images: true,
};
const TAKES_NONE: ChatFeatures = ChatFeatures {
    images: false,
    ..TAKES
};

fn said(images: &[&str]) -> ChatContent {
    ChatContent::Text {
        text: "이 그림을 봐".into(),
        images: images.iter().map(|&image| image.to_owned()).collect(),
    }
}

fn domain<T>(asked: Result<T, Refusal>) -> rusqlite::Result<Result<(), AgentsError>> {
    match asked {
        Ok(_) => Ok(Ok(())),
        Err(Refusal::Domain(error)) => Ok(Err(error)),
        Err(Refusal::Sql(error)) => Err(error),
    }
}

async fn asked(
    f: &Fixture,
    (task, request): (&str, &str),
    content: ChatContent,
    how: SubmitHow,
    features: ChatFeatures,
) -> Result<(), AgentsError> {
    let p = SubmitInstruction {
        id: task.into(),
        request_id: request.into(),
        generation: 1,
        content,
        how,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(task, move |tx, chat, task| {
        domain(submit(tx, chat, task, &p, features, &paths, true))
    })
    .await
}

pub(super) async fn reserved(f: &Fixture, task: &str, request: &str, images: &[&str]) {
    let stored = asked(f, (task, request), said(images), SubmitHow::Queue, TAKES);
    stored.await.expect("stored");
}

async fn edited(
    f: &Fixture,
    (task, instruction, version): (&str, &str, u32),
    content: ChatContent,
    features: ChatFeatures,
) -> Result<(), AgentsError> {
    let p = ChangeQueue {
        id: task.into(),
        generation: 1,
        change: QueueChange::Edit {
            instruction: instruction.into(),
            version,
            content,
        },
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(task, move |tx, chat, task| {
        domain(change(tx, chat, task, &p, features, &paths))
    })
    .await
}

/// The images that an instruction has.
async fn used(f: &Fixture, task: &str) -> Vec<String> {
    let task = task.to_owned();
    let read = f.svc.db.read(move |tx| {
        tx.prepare("SELECT id FROM agents_images WHERE chat=?1 AND used=1 ORDER BY id")?
            .query_map([task], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()
    });
    read.await.expect("rows")
}

fn missing(id: &str) -> Result<(), AgentsError> {
    Err(AgentsError::ImageMissing { id: id.into() })
}

/// What a tool gets of the images, or the reason the user is told.
async fn loaded(
    f: &Fixture,
    task: &str,
    family: Family,
    images: &[&str],
) -> Result<Vec<InstructImage>, &'static str> {
    let (content, paths) = (said(images), f.svc.paths.clone());
    f.write(task, move |tx, chat, _| {
        load(tx, &paths, chat, tool(family), &content)
    })
    .await
}

/// What versions before images have stored and sent.
#[test]
fn old_requests_keep_their_hash() {
    let text = |text: &str| ChatContent::Text {
        text: text.into(),
        images: vec![],
    };
    let steer = SubmitHow::Steer { turn: "t1".into() };
    let command = ChatContent::Command {
        name: "compact".into(),
        args: "짧게".into(),
    };
    for (content, how, json, hash) in [
        (
            text("안녕\n\"둘\""),
            SubmitHow::Send,
            r#"{"type":"text","text":"안녕\n\"둘\""}"#,
            "11727a4f2d0c26757ae1aaf2c4536b1e8aeeb5314da1578b92d9e339214bc118",
        ),
        (
            text("go left"),
            steer,
            r#"{"type":"text","text":"go left"}"#,
            "91eeac596f1e46422f610a000a9694b9ae66c846edff926f1ed6c3460cf5b8a4",
        ),
        (
            command,
            SubmitHow::Queue,
            r#"{"type":"command","name":"compact","args":"짧게"}"#,
            "4df9e071378aea329e69afe6c8f583748c090511cf51535ab8d861253f0f82fd",
        ),
    ] {
        assert_eq!(serde_json::to_string(&content).expect("encode"), json);
        let read: ChatContent = serde_json::from_str(json).expect("an old one");
        assert_eq!(read, content);
        assert_eq!(content_hash(&content, &how).expect("hash"), hash);
    }
    let hash = |images| content_hash(&said(images), &SubmitHow::Send).expect("hash");
    let hashes = [hash(&[]), hash(&["a", "b"]), hash(&["b", "a"])];
    assert!(hashes[0] != hashes[1] && hashes[1] != hashes[2]);
}

#[tokio::test]
async fn an_instruction_cannot_carry_the_image_of_another_task() {
    let f = Fixture::new();
    let (task, other) = (conversation(&f).await, conversation(&f).await);
    let (own, foreign) = (small(&f, &task).await, small(&f, &other).await);
    let all = async || {
        let (one, two) = (f.dump(&task).await, f.dump(&other).await);
        (one, two, used(&f, &task).await, used(&f, &other).await)
    };
    // The first write of a conversation also tells its task what it does.
    f.write(&task, |_, _, _| Ok(())).await;
    let before = all().await;
    for how in [SubmitHow::Send, SubmitHow::Queue] {
        let with = said(&[&own, &foreign]);
        let answer = asked(&f, (&task, "r1"), with, how, TAKES).await;
        assert_eq!(answer, missing(&foreign));
        assert_eq!(all().await, before);
    }
    reserved(&f, &task, "r2", &[]).await;
    let before = all().await;
    let answer = edited(&f, (&task, "r2", 1), said(&[&foreign]), TAKES).await;
    assert_eq!(answer, missing(&foreign));
    assert_eq!(all().await, before);
}

/// An image waits a week for its instruction. From then on nothing takes it away.
#[tokio::test]
async fn an_image_stays_with_its_instruction() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let mut images = [small(&f, &task).await, small(&f, &task).await];
    images.sort();
    let [first, second] = images.each_ref().map(String::as_str);
    reserved(&f, &task, "r1", &[first]).await;
    assert_eq!(used(&f, &task).await, [first]);
    // The answer was lost: the same again is fine, and with another image it is something else.
    reserved(&f, &task, "r1", &[first]).await;
    for other in [vec![], vec![second], vec![first, second]] {
        let again = asked(&f, (&task, "r1"), said(&other), SubmitHow::Queue, TAKES);
        assert_eq!(again.await, Err(AgentsError::InstructionReused {}));
    }
    assert_eq!(used(&f, &task).await, [first]);
    edited(&f, (&task, "r1", 1), said(&[second]), TAKES)
        .await
        .expect("edited");
    assert_eq!(used(&f, &task).await, [first, second]);
    // Sent once more under another number.
    reserved(&f, &task, "r2", &[second, first]).await;
    for image in [first, second] {
        let removed = f.svc.remove_attachment(get(&task, image)).await;
        removed.expect("nothing to do");
    }
    assert_eq!(files(&f, &task), [first, second]);
}

#[tokio::test]
async fn an_instruction_is_not_taken_without_all_its_images() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let images = folder(&f, &task).join("images");
    let send = async |ids: &[&str]| {
        let how = SubmitHow::Send;
        asked(&f, (&task, "r"), said(ids), how, TAKES).await
    };
    let good = small(&f, &task).await;

    let (begun, unknown) = (uuid(), uuid());
    let mut first = piece(&task, &begun, "a.png", &png(100), 0);
    first.size += 1;
    f.svc.attach(first).await.expect("first piece");
    let gone = small(&f, &task).await;
    let shorter = small(&f, &task).await;
    let linked = small(&f, &task).await;
    fs::remove_file(images.join(&gone)).expect("owned file");
    fs::write(images.join(&shorter), png(99)).expect("owned file");
    fs::rename(images.join(&linked), images.join("elsewhere")).expect("owned file");
    symlink(images.join("elsewhere"), images.join(&linked)).expect("link");
    for id in [&begun, &unknown, &gone, &shorter, &linked] {
        assert_eq!(send(&[&good, id]).await, missing(id));
    }
    let above = send(&["../../run.sh"]).await;
    assert_eq!(above, Err(AgentsError::InvalidInput));

    let refused = |reason| Err(AgentsError::ImageRefused { reason });
    assert_eq!(
        send(&[good.as_str(); 9]).await,
        refused(ImageRefusal::Count)
    );
    let half = uuid();
    let bytes = png(IMAGE_BYTES as usize / 2 + 1);
    for at in (0..bytes.len()).step_by(PIECE_BYTES) {
        let sent = f.svc.attach(piece(&task, &half, "b.png", &bytes, at));
        sent.await.expect("piece");
    }
    assert_eq!(send(&[half.as_str(); 2]).await, refused(ImageRefusal::Size));
    assert_eq!(used(&f, &task).await, [""; 0]);
    send(&[&good, &half]).await.expect("taken");
}

/// The text of an instruction with images is still asked for, and counts as before.
#[tokio::test]
async fn images_do_not_stand_for_the_text() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let with = |text: &str| ChatContent::Text {
        text: text.into(),
        images: vec![image.clone()],
    };
    let send = async |text| asked(&f, (&task, "r"), with(text), SubmitHow::Queue, TAKES).await;
    assert_eq!(send(" \n").await, Err(AgentsError::InvalidInput));
    assert_eq!(send("/clear").await, Err(AgentsError::TextMayBeCommand {}));
    send("이 그림을 봐").await.expect("taken");
}

#[tokio::test]
async fn a_tool_that_takes_no_images_gets_none() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let unsupported = Err(AgentsError::ImagesUnsupported {});
    let how = SubmitHow::Queue;
    let answer = asked(&f, (&task, "r"), said(&[&image]), how, TAKES_NONE).await;
    assert_eq!(answer, unsupported);
    reserved(&f, &task, "r", &[]).await;
    let answer = edited(&f, (&task, "r", 1), said(&[&image]), TAKES_NONE).await;
    assert_eq!(answer, unsupported);
    // Into a running turn no tool takes them.
    let steer = SubmitHow::Steer { turn: "t".into() };
    let answer = asked(&f, (&task, "s"), said(&[&image]), steer, TAKES).await;
    assert_eq!(answer, unsupported);
    assert_eq!(used(&f, &task).await, [""; 0]);

    // The tool was opened again, as one that no longer says it takes them.
    f.write(&task, |_, chat, _| {
        chat.record.features = Some(TAKES_NONE);
        Ok(())
    })
    .await;
    let answer = loaded(&f, &task, Family::OpenCode, &[&image]).await;
    assert_eq!(answer, Err("이 도구는 그림을 받지 않습니다"));
}

#[tokio::test]
async fn a_tool_gets_the_path_or_the_bytes() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let jpeg = [b"\xff\xd8\xff".as_slice(), &png(200)].concat();
    let ids = [uuid(), uuid()];
    for (id, bytes) in ids.iter().zip([&jpeg, &png(100)]) {
        let sent = f.svc.attach(piece(&task, id, "a.png", bytes, 0));
        assert!(sent.await.expect("attach").done.is_some());
    }
    let [one, two] = ids.each_ref().map(String::as_str);
    let expected = |id: &str, mime: &str, data: String| InstructImage {
        mime: mime.into(),
        path: folder(&f, &task).join("images").join(id),
        data,
    };
    // In the order of the instruction.
    let path = loaded(&f, &task, Family::Codex, &[two, one]).await;
    let paths = [
        expected(two, "image/png", String::new()),
        expected(one, "image/jpeg", String::new()),
    ];
    assert_eq!(path.expect("loaded"), paths);
    let bytes = loaded(&f, &task, Family::Claude, &[one, two]).await;
    let whole = [
        expected(one, "image/jpeg", BASE64.encode(&jpeg)),
        expected(two, "image/png", BASE64.encode(&png(100))),
    ];
    assert_eq!(bytes.expect("loaded"), whole);
    let none = loaded(&f, &task, Family::Synthetic, &[]).await;
    assert_eq!(none.expect("nothing to load"), []);

    let unreadable = Err("그림을 읽을 수 없습니다");
    let file = folder(&f, &task).join("images").join(two);
    // As long as before, but not what came.
    let mut other = png(100);
    other[50] ^= 1;
    fs::write(&file, other).expect("owned file");
    for family in [Family::Codex, Family::Claude] {
        assert_eq!(loaded(&f, &task, family, &[one, two]).await, unreadable);
    }
    fs::remove_file(&file).expect("owned file");
    for family in [Family::Codex, Family::Claude] {
        assert_eq!(loaded(&f, &task, family, &[one, two]).await, unreadable);
    }
}

/// What the tool says it was given is not looked at: the item has what the instruction had.
#[tokio::test]
async fn the_conversation_shows_the_images_of_the_instruction() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    reserved(&f, &task, "with", &[&image]).await;
    reserved(&f, &task, "without", &[]).await;
    let items = f.write(&task, |tx, chat, _| {
        for request in ["with", "without"] {
            let (_, row) = super::store::instruction(tx, request)?.expect("stored");
            let content = row.stored.expect("readable").content;
            super::apply::user(tx, chat, request, content, 7, None)?;
        }
        let mut read = tx.prepare(
            "SELECT json_extract(body,'$.item') FROM agents_items WHERE chat=?1 ORDER BY position",
        )?;
        let rows = read.query_map([&chat.id], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    });
    let items = items.await;
    let item = |text: &str| serde_json::from_str::<ChatItemBody>(text).expect("an item");
    let shown = |request: &str, images| ChatItemBody::User {
        text: "이 그림을 봐".into(),
        instruction: Some(request.into()),
        images,
    };
    let stored = ChatImage {
        id: image,
        name: "a.png".into(),
        mime: "image/png".into(),
        size: 100,
    };
    assert_eq!(item(&items[0]), shown("with", vec![stored]));
    assert_eq!(item(&items[1]), shown("without", vec![]));
    assert!(!items[1].contains("images"));
}

#[tokio::test]
async fn a_direct_send_checks_the_picture_again_after_acceptance() {
    let f = Fixture::new();
    let task = conversation(&f).await;
    let image = small(&f, &task).await;
    let content = said(&[&image]);
    asked(&f, (&task, "direct"), content, SubmitHow::Send, TAKES)
        .await
        .expect("accepted");
    assert_eq!(f.row(&task).await.record.direct.as_deref(), Some("direct"));
    fs::remove_file(folder(&f, &task).join("images").join(&image)).expect("owned file");
    let answer = loaded(&f, &task, Family::Codex, &[&image]).await;
    assert_eq!(answer, Err("그림을 읽을 수 없습니다"));
}
