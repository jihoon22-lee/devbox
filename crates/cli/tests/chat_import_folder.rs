//! Reading conversations of a folder that has settings files of the tool: they run programs, and
//! nobody has been asked about them. A tool that cannot be kept from them is not started.

mod support;

use serde_json::{Value, json};
use std::path::Path;
use support::{
    acp::{ANTIGRAVITY, AcpChat, GOOSE, OPENCODE, REGISTERED},
    chat::*,
    claude::Claude,
    codex::Codex,
    outside::import,
    rpc::{OMP, PI, RpcChat},
};

/// Hands on a few variables and loses the rest, as `sudo` does.
const LOSES: &str = "#!/bin/sh\nexec env -i HOME=\"$HOME\" PATH=\"$PATH\" \"$@\"\n";

/// Profiles with the hooks of `tool`, one for each command. Their IDs are `p0`, `p1` and so on.
fn profiles(tool: &str, commands: &[&str]) -> String {
    let profile = |(at, command): (usize, &&str)| {
        let command = serde_json::to_string(command).expect("TOML string");
        format!(
            "[[agents.profiles]]\nid='p{at}'\nlabel='p{at}'\ncommand={command}\nhooks='{tool}'\n"
        )
    };
    commands.iter().enumerate().map(profile).collect()
}

fn write(folder: &Path, name: &str) {
    let file = folder.join(name);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("owned folder");
    std::fs::write(file, "{}").expect("owned file");
}

fn asked(profile: &str, chat: &Chat) -> Value {
    json!({"profile":profile,"folder":chat.folder})
}

/// The same request for one conversation, with the yes to the question about other programs.
fn one(profile: &str, chat: &Chat) -> Value {
    let mut request = import(profile, &chat.folder, "one");
    request["alone"] = json!(true);
    request
}

#[tokio::test]
async fn a_folder_whose_settings_cannot_be_left_out_is_not_read() {
    let opencode: &[&str] = &[
        "env -i HOME=\"$HOME\" PATH=\"$PATH\" opencode",
        "env -u OPENCODE_DISABLE_PROJECT_CONFIG opencode",
        "OPENCODE_CONFIG_PROJECT_DISABLE=0 opencode",
        "loses opencode",
    ];
    // It has no way at all to leave them out.
    let antigravity: &[&str] = &["agy", "loses agy"];
    for (tool, commands) in [(OPENCODE, opencode), (ANTIGRAVITY, antigravity)] {
        let mut acp = AcpChat::new(tool);
        acp.chat.fake("loses", LOSES);
        let config = profiles(tool.profile, commands);
        acp.chat.daemon.write_config(&config);
        let folder = &acp.chat.folder;
        let talk = json!({"id":"one","title":"하나","folder":folder,"items":[{"user":"물음"}]});
        acp.set_up(json!({"past":[talk]}));
        write(folder, tool.file);
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let no = json!({"state":"no","reason":"folderSettings"});
        for (at, command) in commands.iter().enumerate() {
            let profile = format!("p{at}");
            let ask = asked(&profile, &acp.chat);
            let listed = call(&client, "agents.import_candidates", ask).await;
            assert_eq!(listed, no, "{command}");
            let request = one(&profile, &acp.chat);
            let (code, detail) = refused(&client, "agents.import_session", request).await;
            assert_eq!(code, "agents.import_refused", "{command}");
            assert_eq!(detail, json!({"reason":"folderSettings"}), "{command}");
            assert_eq!(acp.starts(), Vec::<Value>::new(), "{command}");
        }
        let tasks = acp.chat.query("SELECT id FROM agents_tasks").await;
        assert_eq!(tasks, Vec::<String>::new());
        let log = acp.chat.log();
        assert!(!log.contains(tool.file), "{log}");

        // It is these files alone: without them the same commands read the conversation.
        std::fs::remove_file(folder.join(tool.file)).expect("owned file");
        for (at, command) in commands.iter().enumerate() {
            let ask = asked(&format!("p{at}"), &acp.chat);
            let listed = call(&client, "agents.import_candidates", ask).await;
            assert_eq!(listed["items"][0]["id"], "one", "{command} {listed}");
        }
    }
}

#[tokio::test]
async fn opencode_leaves_out_the_settings_of_the_folder() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let folder = &acp.chat.folder;
    let talk = json!({"id":"one","title":"하나","folder":folder,"items":[{"user":"물음"}]});
    acp.set_up(json!({"past":[talk]}));
    write(folder, OPENCODE.file);
    let client = acp.chat.daemon.client().await;
    let ask = asked("opencode", &acp.chat);
    let listed = call(&client, "agents.import_candidates", ask).await;
    assert_eq!(listed["items"][0]["id"], "one", "{listed}");
    let imported = call(&client, "agents.import_session", one("opencode", &acp.chat)).await;
    assert_eq!(imported["existing"], json!(false));
    let starts = acp.starts();
    assert_eq!(starts.len(), 2);
    for start in starts {
        for name in [
            "OPENCODE_DISABLE_PROJECT_CONFIG",
            "OPENCODE_CONFIG_PROJECT_DISABLE",
        ] {
            assert_eq!(start["opencode"][name], "1", "{start}");
        }
    }
}

/// Codex is given no variable that could be lost. It reads the settings of a folder for a thread
/// that is started or opened again there, and a folder is no more than a filter of its list.
#[tokio::test]
async fn codex_opens_nothing_in_the_folder() {
    let mut codex = Codex::new();
    codex.chat.fake(
        "loses",
        "#!/bin/sh\nexec env -i HOME=\"$HOME\" PATH=\"$PATH\" CODEX_HOME=\"$CODEX_HOME\" \"$@\"\n",
    );
    let config = profiles("codex", &["loses codex"]);
    codex.chat.daemon.write_config(&config);
    let folder = codex.chat.folder.clone();
    let talk = json!({"id":"one","title":"하나","folder":folder,"items":[{"user":"물음"}]});
    codex.set_up(json!({"past":[talk]}));
    write(&folder, ".codex/config.toml");
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    let ask = asked("p0", &codex.chat);
    let listed = call(&client, "agents.import_candidates", ask).await;
    assert_eq!(listed["items"][0]["id"], "one", "{listed}");
    let imported = call(&client, "agents.import_session", one("p0", &codex.chat)).await;
    assert_eq!(imported["existing"], json!(false));

    let probe = codex.chat.daemon.paths.data_dir.join("agent-probe");
    let mut methods = Vec::new();
    for entry in codex.received() {
        if let Some(cwd) = entry.get("cwd") {
            assert_eq!(*cwd, json!(probe));
        }
        let Some(line) = entry.get("line") else {
            continue;
        };
        let method = line["method"].as_str().expect("a request").to_owned();
        let names = line.to_string().contains(folder.to_str().expect("UTF-8"));
        assert_eq!(names, method == "thread/list", "{line}");
        methods.push(method);
    }
    let list = ["initialize", "initialized", "thread/list"];
    let read = [
        "initialize",
        "initialized",
        "thread/read",
        "thread/items/list",
    ];
    assert_eq!(methods, [&list[..], &read].concat());
}

/// Their conversations are not read by a process, whatever the folder and the command are.
#[tokio::test]
async fn the_other_tools_are_not_started() {
    let mut claude = Claude::new();
    claude.chat.fake("loses", LOSES);
    let config = profiles("claude", &["loses claude"]);
    claude.chat.daemon.write_config(&config);
    write(&claude.chat.folder, ".claude/settings.json");
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let listed = call(
        &client,
        "agents.import_candidates",
        asked("p0", &claude.chat),
    )
    .await;
    assert_eq!(listed, json!({"state":"byId"}));
    let mut request = one("p0", &claude.chat);
    request["conversation"] = json!("11111111-2222-4333-8444-555555555555");
    let (_, detail) = refused(&client, "agents.import_session", request).await;
    assert_eq!(detail, json!({"reason":"notFound"}));
    assert_eq!(claude.received(), Vec::<Value>::new());

    let changes = json!({"state":"no","reason":"changes"});
    for (tool, file) in [
        (PI, ".pi/extensions/mine.ts"),
        (OMP, ".omp/extensions/mine.ts"),
    ] {
        let mut rpc = RpcChat::new(tool);
        rpc.chat.fake("loses", LOSES);
        rpc.profile(&format!("loses {}", tool.profile));
        write(&rpc.chat.folder, file);
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let ask = asked("other", &rpc.chat);
        let listed = call(&client, "agents.import_candidates", ask).await;
        assert_eq!(listed, changes, "{tool:?}");
        let request = one("other", &rpc.chat);
        let (_, detail) = refused(&client, "agents.import_session", request).await;
        assert_eq!(detail, json!({"reason":"changes"}), "{tool:?}");
        assert_eq!(rpc.received(), Vec::<Value>::new(), "{tool:?}");
    }

    let mut goose = AcpChat::new(REGISTERED);
    goose.chat.fake("loses", LOSES);
    let config = GOOSE.replace("acp=['goose'", "acp=['loses','goose'");
    goose.chat.daemon.write_config(&config);
    write(&goose.chat.folder, "goose.yaml");
    goose.chat.daemon.launch();
    let client = goose.chat.daemon.client().await;
    let ask = asked("goose", &goose.chat);
    let listed = call(&client, "agents.import_candidates", ask).await;
    assert_eq!(listed, changes);
    let request = one("goose", &goose.chat);
    let (_, detail) = refused(&client, "agents.import_session", request).await;
    assert_eq!(detail, json!({"reason":"changes"}));
    assert_eq!(goose.starts(), Vec::<Value>::new());
}
