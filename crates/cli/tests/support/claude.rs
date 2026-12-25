//! Conversations whose `claude` is the scripted one (`fake-claude.py`), with its own
//! `CLAUDE_CONFIG_DIR`. No installed Claude Code is on the `PATH` of this daemon.

use super::chat::{Chat, request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The user's own files in the settings folder.
pub const OWN: [(&str, &str); 2] = [
    ("settings.json", "{\"model\": \"opus\"}\n"),
    (".claude.json", "{\"projects\": {}}\n"),
];

pub struct Claude {
    pub chat: Chat,
    /// `CLAUDE_CONFIG_DIR`.
    pub config: PathBuf,
}

impl Claude {
    /// A daemon that is not launched yet.
    pub fn new() -> Self {
        let mut chat = Chat::new();
        let user = chat.daemon.home.path().to_path_buf();
        let config = user.join("claude-config");
        std::fs::create_dir(&config).expect("settings folder");
        for (name, text) in OWN {
            std::fs::write(config.join(name), text).expect("settings");
        }
        let fake = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../harness/fixtures/claude/fake-claude.py")
            .canonicalize()
            .expect("scripted Claude Code");
        let fake = devbox_core::sh_quote(fake.to_str().expect("UTF-8 path"));
        // Not the `PATH` of this test: an installed Claude Code may be on it.
        let bin = user.join("bin");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        // The login shell that looks a tool up sets `PATH` anew.
        std::fs::write(user.join(".profile"), format!("PATH=\"{path}\"\n")).expect("profile");
        chat.daemon.extra_env.push(("PATH".into(), path));
        let folder = ("CLAUDE_CONFIG_DIR".into(), config.display().to_string());
        chat.daemon.extra_env.push(folder);
        let body = format!("#!/bin/sh\nexec python3 -B {fake} \"$@\"\n");
        chat.fake("claude", &body);
        let claude = Self { chat, config };
        claude.set_up(json!({}));
        claude
    }

    /// A launched daemon whose scripted Claude Code is set up as `setup` says.
    pub fn launched(setup: Value) -> Self {
        let mut claude = Self::new();
        claude.set_up(setup);
        claude.chat.daemon.launch();
        claude
    }

    /// Writes `fake.json`, which each process reads as it starts.
    pub fn set_up(&self, setup: Value) {
        std::fs::write(self.config.join("fake.json"), setup.to_string()).expect("setup");
    }

    pub fn request(&self, prompt: &str) -> Value {
        let target = json!({"kind":"directory","path":self.chat.folder,"projectId":null});
        request(target, "claude", prompt)
    }

    /// What the processes were started with and received, and how they ended.
    pub fn received(&self) -> Vec<Value> {
        std::fs::read_to_string(self.config.join("fake-received.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The folder, the arguments and the names of the variables of each process.
    pub fn starts(&self) -> Vec<Value> {
        let received = self.received();
        let starts = received.iter().filter_map(|line| line.get("start"));
        starts.cloned().collect()
    }

    /// The arguments of each process that begin with `start`.
    pub fn arguments(&self, start: &str) -> Vec<Vec<String>> {
        let of = |started: &Value| {
            let words = started["args"].as_array().expect("arguments");
            let words = words.iter().filter_map(Value::as_str);
            words
                .filter(|word| word.starts_with(start))
                .map(str::to_owned)
                .collect()
        };
        self.starts().iter().map(of).collect()
    }

    /// The lines of a `type` that the processes received, each with its `pid`.
    pub fn got(&self, kind: &str) -> Vec<Value> {
        let mut lines = self.received();
        lines.retain(|line| line["line"]["type"] == kind);
        lines
    }

    /// The text of each instruction, in their order.
    pub fn told(&self) -> Vec<String> {
        let lines = self.got("user");
        let text = |line: &Value| line["line"]["message"]["content"][0]["text"].clone();
        let texts = lines.iter().map(text);
        texts
            .filter_map(|text| text.as_str().map(str::to_owned))
            .collect()
    }

    /// Every line of the conversations the tool has kept.
    pub fn history(&self) -> String {
        let folders = std::fs::read_dir(self.config.join("projects"));
        let folders = folders.into_iter().flatten().flatten();
        let files = folders.flat_map(|folder| std::fs::read_dir(folder.path()).expect("folder"));
        files
            .map(|file| std::fs::read_to_string(file.expect("file").path()).expect("history"))
            .collect()
    }

    /// The scripted tools that run, without the shells around them.
    pub fn tools(&self) -> Vec<i32> {
        self.chat.processes("--input-format")
    }
}
