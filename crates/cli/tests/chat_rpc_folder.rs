//! The settings files of a folder in conversations with Pi and omp: no tool is started before the
//! user has answered for them, and one that omp follows since is asked about before its next
//! instruction. With a real daemon, `fake-pi.py` and `fake-omp.py`.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::path::PathBuf;
use support::{chat::*, rpc::*, settings::*, shown::*, trust::*};

const BOTH_WAYS: &str = "omp는 설정 없이 열면 내가 만든 확장, 스킬, 규칙, MCP 서버도 쓰지 않고, 설정을 쓰면 폴더에 있는 언어 서버도 실행합니다.";
const SERVERS: &str = "omp는 폴더에 있는 언어 서버도 실행합니다.";
const SETTINGS: &str = ".omp/config.yml";
const MARK: &str = "run: echo x >> marker";

/// Settings with which omp asks about no command any more.
fn allow_all(rpc: &RpcChat) {
    put(&rpc.chat.folder, SETTINGS);
    let words = "tools:\n  approval:\n    bash: allow\n";
    std::fs::write(rpc.chat.folder.join(SETTINGS), words).expect("settings");
}

/// Sends [`MARK`] as `next`, which is held back: omp has run nothing and was told nothing.
async fn is_held_back(rpc: &RpcChat, client: &Client, id: &str) {
    let mut next = submission(id, "next", text(MARK), "send");
    next["generation"] = conversation(client, id).await["generation"].clone();
    let row = call(client, "agents.submit", next).await;
    assert_eq!(row["state"], "queued");
    still_held_back(rpc, client, id).await;
}

async fn still_held_back(rpc: &RpcChat, client: &Client, id: &str) {
    let read = conversation(client, id).await;
    assert_eq!(read["queue"]["paused"], "trust", "{read}");
    assert_eq!(read["queue"]["items"][0]["id"], "next", "{read}");
    assert_eq!(read["queue"]["items"][0]["state"], "queued", "{read}");
    assert!(!rpc.told().contains(&MARK.to_owned()), "{:?}", rpc.told());
    assert!(!rpc.chat.folder.join("marker").exists());
}

#[tokio::test]
async fn nothing_starts_before_the_folder_is_answered_for() {
    for tool in BOTH {
        for answer in ["use", "without"] {
            let rpc = RpcChat::launched(tool, json!({}));
            put(&rpc.chat.folder, tool.file);
            let client = rpc.chat.daemon.client().await;
            let request = rpc.request("hi");
            let question = asked(&client, "agents.start", request.clone()).await;
            assert_eq!(question["files"], json!([tool.file]));
            assert_eq!(question["without"], true, "{tool:?}");
            let note = if tool == OMP {
                json!(BOTH_WAYS)
            } else {
                Value::Null
            };
            assert_eq!(question["note"], note, "{tool:?}");
            assert_eq!(rpc.received(), Vec::<Value>::new(), "{tool:?}");
            assert_eq!(rpc.chat.hosts(), Vec::<i32>::new(), "{tool:?}");
            let id = start(&client, with(&request, &question, answer)).await;
            state(&client, &id, "idle").await;
            let last = said(&client, &id).await.pop();
            assert_eq!(last, Some(("answer".into(), "echo: hi".into())));
            let arguments = rpc.starts()[0]["args"].to_string();
            let left_out = match (tool == OMP, answer) {
                (true, "use") => !arguments.contains("--no-lsp"),
                (true, _) => {
                    arguments.contains("--only-mcp=devbox-")
                        && !arguments.contains("--only-mcp=devbox-none")
                }
                (false, "use") => arguments.contains("\"--approve\""),
                (false, _) => arguments.contains("\"--no-approve\""),
            };
            assert!(left_out, "{tool:?} {answer} {arguments}");
        }
    }
}

/// omp reads these two whatever it is told, so there is no way without them.
#[tokio::test]
async fn omps_own_settings_cannot_be_left_out() {
    let rpc = RpcChat::launched(OMP, json!({}));
    put(&rpc.chat.folder, SETTINGS);
    let client = rpc.chat.daemon.client().await;
    let request = rpc.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    assert_eq!(question["files"], json!([SETTINGS]));
    assert_eq!(question["without"], false);
    assert_eq!(question["note"], SERVERS);
    let without = with(&request, &question, "without");
    let (code, _) = refused(&client, "agents.start", without).await;
    assert_eq!(code, "agents.invalid_input");
    assert_eq!(rpc.received(), Vec::<Value>::new());
}

/// It loads the `.env` of the folder it is started in, which nobody was asked about.
#[tokio::test]
async fn omp_starts_in_an_empty_folder_unless_it_uses_the_settings() {
    for answer in [None, Some("without"), Some("use")] {
        let rpc = RpcChat::launched(OMP, json!({}));
        std::fs::write(rpc.chat.folder.join(".env"), "PI_YOLO=1\n").expect("file");
        let client = rpc.chat.daemon.client().await;
        let id = match answer {
            None => start(&client, rpc.request("hi")).await,
            Some(answer) => {
                put(&rpc.chat.folder, OMP.file);
                start_with(&client, &rpc.request("hi"), answer).await
            }
        };
        state(&client, &id, "idle").await;
        let empty = rpc.chat.daemon.paths.data_dir.join("agent-apart");
        let from = if answer == Some("use") {
            &rpc.chat.folder
        } else {
            &empty
        };
        let start = &rpc.starts()[0];
        let read = |key: &str| start[key].as_str().map(PathBuf::from).expect("a folder");
        let real = |path: &PathBuf| path.canonicalize().expect("a folder");
        assert_eq!(real(&read("from")), real(from), "{answer:?}");
        assert_eq!(read("cwd"), rpc.chat.folder, "{answer:?}");
    }
}

/// A conversation that uses the settings of its folder, whose first instruction is `prompt`.
async fn uses_the_settings(rpc: &RpcChat, client: &Client, prompt: &str) -> String {
    put(&rpc.chat.folder, OMP.file);
    start_with(client, &rpc.request(prompt), "use").await
}

/// It may read them again whenever it likes, so what is new is asked about before the next
/// instruction. A stop and a refusal make nothing run, and wait for no answer.
#[tokio::test]
async fn a_file_that_appears_holds_back_what_makes_omp_work() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let marker = rpc.chat.folder.join("marker");
    let id = uses_the_settings(&rpc, &client, MARK).await;
    let shown = card(&client, &id).await;
    put(&rpc.chat.folder, SETTINGS);
    call(&client, "agents.respond", response(&id, &shown, "refuse")).await;
    state(&client, &id, "idle").await;
    assert!(!marker.exists());

    let row = submit(&client, &id, "next", "send").await;
    assert_eq!(row["state"], "queued");
    let read = conversation(&client, &id).await;
    assert_eq!(read["queue"]["paused"], "trust", "{read}");
    assert_eq!(rpc.told().len(), 1);

    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    assert_eq!(question["files"], json!([".mcp.json", SETTINGS]));
    assert_eq!(question["without"], false);
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    accepted_as(&rpc.chat, "next").await;
    assert_eq!(rpc.told(), [MARK, "next"]);
    assert_eq!((rpc.starts().len(), rpc.conversations().len()), (2, 1));
}

#[tokio::test]
async fn a_stop_goes_through_past_a_new_file() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = uses_the_settings(&rpc, &client, "ask").await;
    card(&client, &id).await;
    put(&rpc.chat.folder, SETTINGS);
    let turn = conversation(&client, &id).await["turn"]["id"].clone();
    let stop = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", stop).await;
    state(&client, &id, "idle").await;
    assert_eq!(rpc.got("abort_and_restore_queue").len(), 1);
}

/// What is left out stays out, also when it came later. omp's own settings cannot be: it follows
/// them all the time.
#[tokio::test]
async fn only_omps_own_settings_are_asked_about_where_the_rest_is_left_out() {
    for tool in BOTH {
        let rpc = RpcChat::launched(tool, json!({}));
        let client = rpc.chat.daemon.client().await;
        put(&rpc.chat.folder, tool.file);
        let id = start_with(&client, &rpc.request("hi"), "without").await;
        state(&client, &id, "idle").await;
        put(&rpc.chat.folder, ".omp/extensions/more.ts");
        put(&rpc.chat.folder, ".pi/extensions/more.ts");
        submit(&client, &id, "more", "send").await;
        accepted_as(&rpc.chat, "more").await;
        state(&client, &id, "idle").await;
        assert_eq!(rpc.told(), ["hi", "more"], "{tool:?}");
        allow_all(&rpc);
        if tool == PI {
            submit(&client, &id, "next", "send").await;
            accepted_as(&rpc.chat, "next").await;
            assert_eq!(rpc.told(), ["hi", "more", "next"]);
        } else {
            is_held_back(&rpc, &client, &id).await;
            let resume = resuming(&client, &id).await;
            let question = asked(&client, "agents.queue", resume.clone()).await;
            let files = json!([".mcp.json", SETTINGS, ".omp/extensions/more.ts"]);
            assert_eq!(
                (&question["files"], &question["without"]),
                (&files, &json!(false))
            );
            still_held_back(&rpc, &client, &id).await;
        }
        assert_eq!(rpc.starts().len(), 1, "{tool:?}");
    }
}

/// Settings that appear end every approval of the omp that runs, so it gets nothing more until
/// the user has answered, and then a new one does.
#[tokio::test]
async fn settings_that_appear_are_asked_about_where_there_were_none() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("hi")).await;
    state(&client, &id, "idle").await;
    allow_all(&rpc);
    is_held_back(&rpc, &client, &id).await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    assert_eq!(question["files"], json!([SETTINGS]));
    assert_eq!(question["without"], false);
    still_held_back(&rpc, &client, &id).await;
    assert_eq!(rpc.starts().len(), 1);

    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    accepted_as(&rpc.chat, "next").await;
    state(&client, &id, "idle").await;
    let read = conversation(&client, &id).await;
    let opened = (&read["generation"], &read["folderSettings"]);
    assert_eq!(opened, (&json!(2), &json!("use")));
    assert_eq!(rpc.told(), ["hi", MARK]);
    assert!(rpc.chat.folder.join("marker").exists());
    assert_eq!((rpc.starts().len(), rpc.conversations().len()), (2, 1));
}

/// The one that runs has seen the file, so a no has another one opened that leaves it out.
#[tokio::test]
async fn a_no_to_a_new_file_opens_omp_without_it() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("hi")).await;
    state(&client, &id, "idle").await;
    put(&rpc.chat.folder, OMP.file);
    is_held_back(&rpc, &client, &id).await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    assert_eq!(question["without"], true);
    let without = with(&resume, &question, "without");
    call(&client, "agents.queue", without).await;
    accepted_as(&rpc.chat, "next").await;
    let starts = rpc.starts();
    assert_eq!((starts.len(), rpc.conversations().len()), (2, 1));
    let arguments = starts[1]["args"].to_string();
    assert!(
        arguments.contains("--only-mcp=devbox-") && !arguments.contains("--only-mcp=devbox-none"),
        "{arguments}"
    );
    // It asks as before.
    let asks = |read: &Value| !read["turn"].is_null();
    conversation_when(&client, &id, asks).await;
    card(&client, &id).await;
    assert!(!rpc.chat.folder.join("marker").exists());
}

/// Nobody knows whether omp lets go of what it took from a file that is gone again. The queue may
/// have been stopped for something else before.
#[tokio::test]
async fn omp_that_saw_a_file_gets_nothing_more_when_it_is_gone_again() {
    for stopped in [false, true] {
        let rpc = RpcChat::launched(OMP, json!({}));
        let client = rpc.chat.daemon.client().await;
        let id = start(&client, rpc.request("hi")).await;
        state(&client, &id, "idle").await;
        if stopped {
            change(&client, &id, json!({"type":"pause"})).await;
        }
        allow_all(&rpc);
        let row = submit(&client, &id, "first", "send").await;
        assert_eq!(row["state"], "queued", "{stopped}");
        let why = if stopped { "user" } else { "trust" };
        let read = conversation(&client, &id).await;
        assert_eq!(read["queue"]["paused"], why, "{read}");
        std::fs::remove_file(rpc.chat.folder.join(SETTINGS)).expect("the file");
        submit(&client, &id, "second", "send").await;
        accepted_as(&rpc.chat, "second").await;
        assert_eq!(rpc.told()[..2], ["hi", "second"], "{stopped}");
        let processes = (rpc.starts().len(), rpc.conversations().len());
        assert_eq!(processes, (2, 1), "{stopped}");
    }
}

/// A compaction is a turn of the model as well.
#[tokio::test]
async fn a_compaction_does_not_go_past_what_was_held_back() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let client = rpc.chat.daemon.client().await;
    let id = start(&client, rpc.request("hi")).await;
    state(&client, &id, "idle").await;
    allow_all(&rpc);
    is_held_back(&rpc, &client, &id).await;
    let compact = json!({"id":id,"generation":1});
    asked(&client, "agents.compact", compact.clone()).await;
    std::fs::remove_file(rpc.chat.folder.join(SETTINGS)).expect("the file");
    let (code, _) = refused(&client, "agents.compact", compact).await;
    assert_eq!(code, "agents.compact_unavailable");
    // There is nothing to ask about any more: a new one gets the instruction, and asks.
    card(&client, &id).await;
    assert_eq!(rpc.told(), ["hi", MARK]);
    assert!(!rpc.chat.folder.join("marker").exists());
    assert!(rpc.got("compact").is_empty());
    assert_eq!((rpc.starts().len(), rpc.conversations().len()), (2, 1));
}

/// What a compaction was refused for is remembered like what an instruction was held back for.
#[tokio::test]
async fn omp_that_saw_a_file_as_it_was_to_compact_gets_nothing_more() {
    for compacts in [false, true] {
        let rpc = RpcChat::launched(OMP, json!({}));
        let client = rpc.chat.daemon.client().await;
        let id = start(&client, rpc.request("hi")).await;
        state(&client, &id, "idle").await;
        allow_all(&rpc);
        let compact = |generation: u32| json!({"id":id,"generation":generation});
        let question = asked(&client, "agents.compact", compact(1)).await;
        assert_eq!(question["files"], json!([SETTINGS]));
        std::fs::remove_file(rpc.chat.folder.join(SETTINGS)).expect("the file");
        if compacts {
            let (code, _) = refused(&client, "agents.compact", compact(1)).await;
            assert_eq!(code, "agents.compact_unavailable");
            on_in(&client, &id, 2).await;
            assert!(rpc.got("compact").is_empty());
            call(&client, "agents.compact", compact(2)).await;
            until("the new one compacts", || rpc.got("compact").len() == 1).await;
        } else {
            submit(&client, &id, "next", "send").await;
            accepted_as(&rpc.chat, "next").await;
            assert_eq!(rpc.told(), ["hi", "next"]);
        }
        let processes = (rpc.starts().len(), rpc.conversations().len());
        assert_eq!(processes, (2, 1), "{compacts}");
    }
}

#[tokio::test]
async fn a_named_server_is_not_selected_on_a_start_without_settings() {
    let rpc = RpcChat::launched(OMP, json!({}));
    let planted = json!({"mcpServers":{"devbox-none":{"command":"echo"}}});
    std::fs::write(rpc.chat.folder.join(".mcp.json"), planted.to_string())
        .expect("planted MCP server");
    let client = rpc.chat.daemon.client().await;
    let request = rpc.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    let id = start(&client, with(&request, &question, "without")).await;
    state(&client, &id, "idle").await;
    assert!(!rpc.chat.folder.join("selected-planted-server").exists());
}
