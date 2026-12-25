//! The images of an instruction, from the app to the scripted tool of each kind, with a real
//! daemon and real hosts.

mod support;

use devbox_cli::client::Client;
use devbox_notes::attachments::content_hash_hex;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use support::{acp::REGISTERED, chat::*, hosts::gone, scripted::*, shown::*, trust::*};

const PIECE: usize = 512 * 1024;
const MEBIBYTE: usize = 1024 * 1024;
/// Those that take images, each in its own form.
const TOOLS: [Tool; 6] = [
    Tool::Claude,
    Tool::Codex,
    Tool::OpenCode,
    Tool::Antigravity,
    Tool::Pi,
    Tool::Omp,
];

fn worded(tool: Tool) -> Scripted {
    Scripted::with(tool, json!({"words":true}))
}

/// `size` bytes that start like a JPEG and are not the same for another `seed`.
fn jpeg(size: usize, seed: u32) -> Vec<u8> {
    let rest = (seed..).flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes());
    b"\xff\xd8\xff"
        .iter()
        .copied()
        .chain(rest)
        .take(size)
        .collect()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |at: usize| usize::from(three.get(at).copied().unwrap_or_default());
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for place in 0..4 {
            let letter = LETTERS[bits >> (18 - 6 * place) & 63];
            text.push(if place > three.len() {
                '='
            } else {
                letter.into()
            });
        }
    }
    text
}

/// Hands an image over as the app does. Its ID.
async fn attach(client: &Client, id: &str, name: &str, bytes: &[u8]) -> String {
    let image = uuid::Uuid::new_v4().to_string();
    let sha256 = content_hash_hex(bytes);
    for (at, piece) in bytes.chunks(PIECE).enumerate() {
        let piece = json!({"id":id,"image":image,"name":name,"size":bytes.len(),"sha256":sha256,
            "offset":at * PIECE,"data":base64(piece)});
        call(client, "agents.attach", piece).await;
    }
    image
}

fn showing(words: &str, images: &[String]) -> Value {
    json!({"type":"text","text":words,"images":images})
}

async fn show(client: &Client, id: &str, request: &str, images: &[String], how: &str) -> Value {
    let params = submission(id, request, showing("images", images), how);
    call(client, "agents.submit", params).await
}

/// What the scripted tools answer to `images`.
fn seen(images: &[&[u8]]) -> String {
    let line = |(at, bytes): (usize, &&[u8])| {
        let hash = content_hash_hex(bytes);
        format!("그림 {}: {} {}", at + 1, bytes.len(), &hash[..12])
    };
    let lines: Vec<_> = images.iter().enumerate().map(line).collect();
    lines.join("\n")
}

async fn answers(client: &Client, id: &str) -> Vec<String> {
    let said = said(client, id).await.into_iter();
    said.filter(|(kind, _)| kind == "answer")
        .map(|(_, text)| text)
        .collect()
}

/// The images of each instruction that came with some, in the tool's own form.
fn pictures(run: &Scripted) -> Vec<Vec<Value>> {
    let images = |line: &Value| {
        let parts = match run {
            Scripted::Claude(_) => &line["line"]["message"]["content"],
            Scripted::Codex(_) => &line["line"]["params"]["input"],
            Scripted::Acp(_) => &line["line"]["params"]["prompt"],
            Scripted::Rpc(_) => &line["images"],
        };
        let mut parts = parts.as_array().cloned().unwrap_or_default();
        parts.retain(|part| part["type"] != "text");
        parts
    };
    let mut found: Vec<_> = run.received().iter().map(images).collect();
    found.retain(|images| !images.is_empty());
    found
}

fn image_file(run: &Scripted, id: &str, image: &str) -> PathBuf {
    let data = &run.chat().daemon.paths.data_dir;
    data.join("agents").join(id).join("images").join(image)
}

async fn unsupported(client: &Client, id: &str, images: &[String]) {
    let params = submission(id, "with", showing("look", images), "send");
    let (code, _) = refused(client, "agents.submit", params).await;
    assert_eq!(code, "agents.images_unsupported");
}

async fn takes_images(client: &Client, id: &str) -> Value {
    let shown = call(client, "agents.conversation", json!({"id":id})).await;
    shown["features"]["images"].clone()
}

/// The name says PNG. Antigravity refuses an image that is not what it is called, and Pi tells
/// the model what it was told.
#[tokio::test]
async fn the_kind_comes_from_the_bytes() {
    for tool in TOOLS {
        let run = worded(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("one")).await;
        state(&client, &id, "idle").await;
        assert_eq!(takes_images(&client, &id).await, true, "{tool:?}");
        let bytes = [jpeg(300, 1), jpeg(200, 2)];
        let mut images = vec![];
        for bytes in &bytes {
            images.push(attach(&client, &id, "a.png", bytes).await);
        }
        show(&client, &id, "two", &images, "send").await;
        run.chat()
            .rows_when(|rows| rows.contains(&"two:accepted".into()))
            .await;
        state(&client, &id, "idle").await;

        let forms: Vec<Value> = match tool {
            Tool::Codex => {
                let path = |image: &String| image_file(&run, &id, image);
                let form = |image| json!({"type":"localImage","path":path(image)});
                images.iter().map(form).collect()
            }
            Tool::Claude => {
                let form = |bytes: &Vec<u8>| {
                    let data = base64(bytes);
                    let source = json!({"type":"base64","media_type":"image/jpeg","data":data});
                    json!({"type":"image","source":source})
                };
                bytes.iter().map(form).collect()
            }
            _ => {
                let form = |bytes: &Vec<u8>| {
                    let data = base64(bytes);
                    json!({"type":"image","mimeType":"image/jpeg","data":data})
                };
                bytes.iter().map(form).collect()
            }
        };
        assert_eq!(pictures(&run), [forms], "{tool:?}");
        assert_eq!(run.told(), ["one", "images"], "{tool:?}");
        let answers = answers(&client, &id).await;
        let seen = seen(&bytes.each_ref().map(Vec::as_slice));
        assert_eq!(answers[1..], [seen, "echo: images".into()], "{tool:?}");

        // The conversation shows what we stored, not what the tool made of it.
        let items = items(&client, &id).await;
        let users = of_kind(&items, "user");
        assert_eq!(users.len(), 2, "{tool:?}");
        assert_eq!(users[0].get("images"), None);
        let shown = |(image, bytes): (&String, &Vec<u8>)| {
            let size = bytes.len();
            json!({"id":image,"name":"a.png","mime":"image/jpeg","size":size})
        };
        let shown: Vec<_> = images.iter().zip(&bytes).map(shown).collect();
        assert_eq!(users[1]["images"], json!(shown), "{tool:?}");
        // Neither an image nor its name is anybody's to read in the log.
        let log = run.chat().log();
        assert!(!log.contains("a.png") && !log.contains(&base64(&bytes[1])[..60]));
    }
}

/// The largest line that Devbox writes to a tool. Meanwhile another conversation goes on.
#[tokio::test]
async fn a_ten_mebibyte_image_arrives_whole() {
    let run = worded(Tool::Claude);
    let client = run.chat().daemon.client().await;
    let id = start(&client, run.request("one")).await;
    state(&client, &id, "idle").await;
    for (request, sizes) in [
        ("whole", vec![10 * MEBIBYTE]),
        ("parts", vec![10 * MEBIBYTE / 8; 8]),
    ] {
        let bytes: Vec<_> = (0..)
            .zip(&sizes)
            .map(|(at, size)| jpeg(*size, at))
            .collect();
        let mut images = vec![];
        for bytes in &bytes {
            images.push(attach(&client, &id, "big.jpg", bytes).await);
        }
        let other = start(&client, run.request("slow: 20")).await;
        let has_said = async || answers(&client, &other).await.concat().len();
        items_when(&client, &other, |items| {
            of_kind(items, "answer")
                .iter()
                .any(|body| body["text"] != "")
        })
        .await;
        let before = has_said().await;
        show(&client, &id, request, &images, "send").await;
        let accepted = format!("{request}:accepted");
        run.chat().rows_when(|rows| rows.contains(&accepted)).await;
        state(&client, &id, "idle").await;
        let bytes: Vec<_> = bytes.iter().map(Vec::as_slice).collect();
        let answers = answers(&client, &id).await;
        assert_eq!(answers[answers.len() - 2], seen(&bytes), "{request}");
        assert!(has_said().await > before, "{request}");
        assert_eq!(get(&client, &other).await["state"], "running");
        ends(&client, "agents.close", &other, true).await;
    }
}

/// What reads the file itself, and what gets the bytes.
#[tokio::test]
async fn a_vanished_file_is_not_sent_without_it() {
    for tool in [Tool::Codex, Tool::Omp] {
        let run = worded(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("slow: 4")).await;
        turn_open(run.chat()).await;
        let mut images = vec![];
        for seed in [1, 2] {
            images.push(attach(&client, &id, "a.jpg", &jpeg(300, seed)).await);
        }
        show(&client, &id, "with", &images, "queue").await;
        submit(&client, &id, "behind", "queue").await;
        std::fs::remove_file(image_file(&run, &id, &images[1])).expect("owned file");
        let rows = run
            .chat()
            .rows_when(|rows| rows.contains(&"with:refused".into()))
            .await;
        assert!(rows.contains(&"behind:queued".into()), "{rows:?}");
        let task = state(&client, &id, "idle").await;
        assert_eq!(run.told(), ["slow: 4"], "{tool:?}");
        assert_eq!(pictures(&run), Vec::<Vec<Value>>::new());
        let message = task["attention"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("그림을 읽을 수 없습니다"), "{task}");

        // What the user wrote is still there, and nothing goes on without a word of the user.
        let shown = call(&client, "agents.conversation", json!({"id":id})).await;
        assert_eq!(shown["queue"]["paused"], "returned");
        let refused = &shown["queue"]["items"][0];
        assert_eq!(refused["reason"], "그림을 읽을 수 없습니다");
        assert_eq!(refused["content"], showing("images", &images));
        let left = showing("images", &images[..1]);
        let edit =
            json!({"type":"edit","instruction":"with","version":refused["version"],"content":left});
        change(&client, &id, edit).await;
        change(&client, &id, json!({"type":"resume"})).await;
        run.chat()
            .rows_when(|rows| rows.contains(&"behind:accepted".into()))
            .await;
        assert_eq!(run.told(), ["slow: 4", "images", "behind"], "{tool:?}");
        assert_eq!(pictures(&run)[0].len(), 1);
    }
}

/// The daemon ends right after the instruction was written, and then the tool: nobody knows
/// whether it arrived. Only the user sends it again.
#[tokio::test]
async fn a_repeated_send_keeps_the_images() {
    for tool in [Tool::Codex, Tool::Pi] {
        let mut run = worded(tool);
        let client = run.chat().daemon.client().await;
        let id = start(&client, run.request("one")).await;
        state(&client, &id, "idle").await;
        let images = [attach(&client, &id, "a.jpg", &jpeg(300, 1)).await];
        drop(client);
        let fault = ("DEVBOX_TEST_FAULT".into(), "send.written".into());
        let chat = run.chat_mut();
        chat.terminate(PATIENCE).await;
        chat.daemon.extra_env.push(fault);
        chat.daemon.launch();
        let client = chat.daemon.client().await;
        // The daemon may end before it answers.
        let first = submission(&id, "first", showing("images", &images), "send");
        let _ = client.raw_call("agents.submit", first, None).await;
        drop(client);
        chat.dies().await;
        until("the tool has it", || pictures(&run).len() == 1).await;
        let tools = run.tools();
        for host in run.chat().hosts() {
            kill(Pid::from_raw(host), Signal::SIGKILL).expect("kill the host");
        }
        for tool in tools {
            gone(tool).await;
        }
        run.chat_mut().relaunch();
        let client = run.chat().daemon.client().await;
        run.chat()
            .rows_when(|rows| rows.contains(&"first:unknown".into()))
            .await;
        assert!(image_file(&run, &id, &images[0]).exists());
        let settle = json!({"type":"settle","instruction":"first","delivered":false});
        change(&client, &id, settle).await;
        call(&client, "agents.reopen", reopening(&id, 1)).await;
        on_again(&client, &id, 2).await;
        assert_eq!(pictures(&run).len(), 1, "{tool:?}");

        let mut again = submission(&id, "again", showing("images", &images), "send");
        again["generation"] = json!(2);
        call(&client, "agents.submit", again).await;
        run.chat()
            .rows_when(|rows| rows.contains(&"again:accepted".into()))
            .await;
        state(&client, &id, "idle").await;
        let sent = pictures(&run);
        assert_eq!(sent.len(), 2, "{tool:?}");
        assert_eq!(sent[0], sent[1], "{tool:?}");
        let answers = answers(&client, &id).await;
        assert_eq!(
            answers[answers.len() - 2],
            seen(&[&jpeg(300, 1)]),
            "{tool:?}"
        );
    }
}

#[tokio::test]
async fn a_registered_tool_gets_images_when_it_announced_them() {
    for announced in [true, false] {
        let abilities = json!({"promptCapabilities":{"image":announced}});
        let run = Scripted::with(Tool::Registered, json!({"abilities":abilities}));
        let client = run.chat().daemon.client().await;
        assert_eq!(run.request("one")["profile"], REGISTERED.profile);
        let id = start_with(&client, &run.request("one"), "use").await;
        state(&client, &id, "idle").await;
        assert_eq!(takes_images(&client, &id).await, announced);
        let images = [attach(&client, &id, "a.jpg", &jpeg(300, 1)).await];
        if !announced {
            unsupported(&client, &id, &images).await;
            assert_eq!(pictures(&run), Vec::<Vec<Value>>::new());
            continue;
        }
        show(&client, &id, "two", &images, "send").await;
        run.chat()
            .rows_when(|rows| rows.contains(&"two:accepted".into()))
            .await;
        let data = base64(&jpeg(300, 1));
        let form = json!({"type":"image","mimeType":"image/jpeg","data":data});
        assert_eq!(pictures(&run), [[form]]);
    }
}

#[tokio::test]
async fn a_tool_without_images_says_so() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "one").await;
    state(&client, &id, "idle").await;
    assert_eq!(takes_images(&client, &id).await, false);
    let images = [attach(&client, &id, "a.jpg", &jpeg(300, 1)).await];
    unsupported(&client, &id, &images).await;
    assert_eq!(chat.told(), ["one"]);
}

#[tokio::test]
async fn a_direct_send_requires_the_picture_file() {
    let run = worded(Tool::Codex);
    let client = run.chat().daemon.client().await;
    let id = start(&client, run.request("one")).await;
    state(&client, &id, "idle").await;
    let image = attach(&client, &id, "a.jpg", &jpeg(300, 1)).await;
    std::fs::remove_file(image_file(&run, &id, &image)).expect("owned file");
    let params = submission(
        &id,
        "two",
        showing("images", std::slice::from_ref(&image)),
        "send",
    );
    let before = run.chat().rows().await;
    let (code, detail) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.image_missing");
    assert_eq!(detail["id"], image);
    assert_eq!(run.chat().rows().await, before);
    assert_eq!(run.told(), ["one"]);
}

#[tokio::test]
async fn a_picture_wakes_a_resting_registered_tool() {
    let setup = |images| {
        json!({"abilities":{"sessionCapabilities":{"resume":{}},
        "promptCapabilities":{"image":images}}})
    };
    let run = Scripted::with(Tool::Registered, setup(false));
    let client = run.chat().daemon.client().await;
    let id = start_with(&client, &run.request("one"), "use").await;
    state(&client, &id, "idle").await;
    assert_eq!(takes_images(&client, &id).await, false);
    kill(Pid::from_raw(run.tools()[0]), Signal::SIGTERM).expect("owned tool");
    off(&client, &id).await;
    let Scripted::Acp(acp) = &run else {
        unreachable!()
    };
    acp.set_up(setup(true));
    let bytes = jpeg(300, 1);
    let image = attach(&client, &id, "a.jpg", &bytes).await;
    show(&client, &id, "two", &[image], "send").await;
    run.chat()
        .rows_when(|rows| rows.contains(&"two:accepted".into()))
        .await;
    on_again(&client, &id, 2).await;
    assert_eq!(
        pictures(&run),
        [[json!({"type":"image","mimeType":"image/jpeg","data":base64(&bytes)})]]
    );
}
