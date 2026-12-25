//! Conversations whose `codex` is the scripted app server (`fake-codex.py`), with its own
//! `CODEX_HOME`. No installed Codex is on the `PATH` of this daemon.

use super::chat::{Chat, request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The user's own settings file.
pub const SETTINGS: &str = "# mine\nmodel = \"fake-model\"\n";

pub struct Codex {
    pub chat: Chat,
    /// `CODEX_HOME`.
    pub home: PathBuf,
    /// The script of the program `codex`.
    body: String,
}

impl Codex {
    /// A daemon that is not launched yet.
    pub fn new() -> Self {
        let mut chat = Chat::new();
        let user = chat.daemon.home.path().to_path_buf();
        let home = user.join("codex-home");
        std::fs::create_dir(&home).expect("codex home");
        std::fs::write(home.join("config.toml"), SETTINGS).expect("settings");
        let fake = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../harness/fixtures/codex/fake-codex.py")
            .canonicalize()
            .expect("scripted Codex");
        let fake = devbox_core::sh_quote(fake.to_str().expect("UTF-8 path"));
        chat.without_installed_tools();
        chat.daemon
            .extra_env
            .push(("CODEX_HOME".into(), home.display().to_string()));
        // A terminal does not get the variables of the daemon.
        let own = devbox_core::sh_quote(home.to_str().expect("UTF-8 path"));
        let body = format!("#!/bin/sh\nexport CODEX_HOME={own}\nexec python3 -I {fake} \"$@\"\n");
        chat.fake("codex", &body);
        let codex = Self { chat, home, body };
        codex.set_up(json!({}));
        codex
    }

    /// A launched daemon whose scripted Codex is set up as `setup` says.
    pub fn launched(setup: Value) -> Self {
        let mut codex = Self::new();
        codex.set_up(setup);
        codex.chat.daemon.launch();
        codex
    }

    /// Writes `fake.json`, which each app server reads as it starts.
    pub fn set_up(&self, setup: Value) {
        std::fs::write(self.home.join("fake.json"), setup.to_string()).expect("setup");
    }

    /// The program a lookup finds.
    pub fn program(&self) -> PathBuf {
        self.chat.daemon.home.path().join("bin/codex")
    }

    /// Another program file under the same name, as an update of the tool leaves it.
    pub fn replace_program(&self) {
        let program = self.program();
        let mut body = std::fs::read_to_string(&program).unwrap_or_else(|_| self.body.clone());
        body.push_str("# updated\n");
        let _ = std::fs::remove_file(&program);
        devbox_test_support::write_executable(&program, &body);
    }

    pub fn request(&self, prompt: &str) -> Value {
        let target = json!({"kind":"directory","path":self.chat.folder,"projectId":null});
        request(target, "codex", prompt)
    }

    /// What the app servers were started with and received, and which turns they ended.
    pub fn received(&self) -> Vec<Value> {
        std::fs::read_to_string(self.home.join("fake-received.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The parameters of each request of `method`, in their order.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let received = self.received();
        let requests = received
            .iter()
            .filter(|line| line["line"]["method"] == method);
        requests
            .map(|line| line["line"]["params"].clone())
            .collect()
    }

    /// The text of each instruction, in their order.
    pub fn told(&self) -> Vec<String> {
        let instructs = |line: &Value| {
            let method = line["line"]["method"].as_str().unwrap_or_default();
            ["turn/start", "turn/steer"].contains(&method)
        };
        let received = self.received().into_iter();
        received
            .filter(instructs)
            .filter_map(|line| {
                let text = &line["line"]["params"]["input"][0]["text"];
                text.as_str().map(str::to_owned)
            })
            .collect()
    }

    /// The turns that have ended.
    pub fn completed(&self) -> usize {
        let received = self.received();
        received
            .iter()
            .filter(|line| line.get("completed").is_some())
            .count()
    }

    pub fn servers(&self) -> Vec<i32> {
        self.chat.processes("app-server")
    }
}
