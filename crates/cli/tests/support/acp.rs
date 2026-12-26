//! Conversations whose `opencode`, `agy` or registered `goose` is the scripted one
//! (`fake-acp.py`). No installed tool is on the `PATH` of this daemon.

use super::chat::{Chat, request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// A tool, with what the tests need to know of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Acp {
    /// The profile it comes with, which is also its name in the store. The user registered `goose`.
    pub profile: &'static str,
    /// What the scripted tool calls it.
    pub plays: &'static str,
    pub program: &'static str,
    /// A settings file of a folder that can run commands and approve in the user's place.
    pub file: &'static str,
    /// The permission that has the tool ask, where its own settings are not left to decide.
    pub asks: Option<&'static str>,
}

pub const OPENCODE: Acp = Acp {
    profile: "opencode",
    plays: "opencode",
    program: "opencode",
    file: "opencode.json",
    asks: Some("ask"),
};
pub const ANTIGRAVITY: Acp = Acp {
    profile: "antigravity",
    plays: "antigravity",
    program: "agy",
    file: ".agents/hooks.json",
    asks: Some("default"),
};
pub const BOTH: [Acp; 2] = [OPENCODE, ANTIGRAVITY];
/// Any tool that speaks the protocol. It has no settings file and no permission that is known.
pub const REGISTERED: Acp = Acp {
    profile: "goose",
    plays: "plain",
    program: "goose",
    file: "",
    asks: None,
};
/// The profile of [`REGISTERED`]. What a terminal runs is another command.
pub const GOOSE: &str = "[[agents.profiles]]\nid='goose'\nlabel='Goose'\ncommand='goose --tui'\n\
                     hooks='none'\nacp=['goose','acp','$HOME','a  *']\n";

pub struct AcpChat {
    pub chat: Chat,
    pub tool: Acp,
    /// Where the scripted tool keeps its files.
    pub dir: PathBuf,
}

impl AcpChat {
    /// A daemon that is not launched yet.
    pub fn new(tool: Acp) -> Self {
        let mut chat = Chat::new();
        let dir = chat.daemon.home.path().join("scripted");
        std::fs::create_dir(&dir).expect("folder of the scripted tool");
        chat.without_installed_tools();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../harness/fixtures/acp/fake-acp.py")
            .canonicalize()
            .expect("scripted tool");
        let quoted = |path: &Path| devbox_core::sh_quote(path.to_str().expect("UTF-8 path"));
        let (fake, name) = (quoted(&fake), tool.plays);
        let line = format!(
            "exec python3 -B {fake} --as {name} --dir {} \"$@\"",
            quoted(&dir)
        );
        chat.fake(tool.program, &format!("#!/bin/sh\n{line}\n"));
        if tool == REGISTERED {
            chat.daemon.write_config(GOOSE);
        }
        let acp = Self { chat, tool, dir };
        acp.set_up(json!({}));
        acp
    }

    /// A launched daemon whose scripted tool is set up as `setup` says.
    pub fn launched(tool: Acp, setup: Value) -> Self {
        let mut acp = Self::new(tool);
        acp.set_up(setup);
        acp.chat.daemon.launch();
        acp
    }

    pub fn program(&self) -> PathBuf {
        self.chat
            .daemon
            .home
            .path()
            .join("bin")
            .join(self.tool.program)
    }

    /// Writes `fake.json`, which each process reads as it starts.
    pub fn set_up(&self, setup: Value) {
        std::fs::write(self.dir.join("fake.json"), setup.to_string()).expect("setup");
    }

    /// Also has the profile `other`, which runs `command` with the hooks of this tool.
    pub fn profile(&self, command: &str) {
        let command = serde_json::to_string(command).expect("TOML string");
        let hooks = self.tool.profile;
        self.chat.daemon.write_config(&format!(
            "[[agents.profiles]]\nid='other'\nlabel='Other'\ncommand={command}\nhooks='{hooks}'\n"
        ));
    }

    /// A start in the folder of the conversation, without a permission.
    pub fn request(&self, prompt: &str) -> Value {
        let target = json!({"kind":"directory","path":self.chat.folder,"projectId":null});
        request(target, self.tool.profile, prompt)
    }

    /// The same with the permission that has the tool ask.
    pub fn asking(&self, prompt: &str) -> Value {
        let mut request = self.request(prompt);
        request["settings"] = json!({"permission":self.tool.asks});
        request
    }

    /// What the processes were started with and received.
    pub fn received(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("received.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The arguments, the folder and the variables of each process.
    pub fn starts(&self) -> Vec<Value> {
        let mut received = self.received();
        received.retain(|entry| entry.get("arguments").is_some());
        received
    }

    /// What the processes were sent with `method`, in its order.
    pub fn got(&self, method: &str) -> Vec<Value> {
        let received = self.received();
        let lines = received.iter().map(|entry| &entry["line"]);
        lines
            .filter(|line| line["method"] == method)
            .map(|line| line["params"].clone())
            .collect()
    }

    /// The text of each instruction, in their order.
    pub fn told(&self) -> Vec<String> {
        let text = |params: Value| params["prompt"][0]["text"].as_str().map(str::to_owned);
        let received = self.received();
        let lines = received.iter().map(|entry| &entry["line"]);
        lines
            .filter(|line| {
                let method = line["method"].as_str().unwrap_or_default();
                ["session/prompt", "_session/steering"].contains(&method)
            })
            .filter_map(|line| text(line["params"].clone()))
            .collect()
    }

    /// The IDs of the conversations the tool has kept.
    pub fn conversations(&self) -> Vec<String> {
        let kept = std::fs::read_to_string(self.dir.join("conversations.json"));
        let kept: Value = serde_json::from_str(&kept.unwrap_or_default()).unwrap_or_default();
        let kept = kept.as_object().into_iter().flatten();
        kept.map(|(id, _)| id.clone()).collect()
    }

    /// The command line of each process this instance has started and that runs.
    pub fn command_lines(&self) -> Vec<String> {
        let mine = format!("DEVBOX_INSTANCE={}", self.chat.daemon.instance);
        let read = |process: &Path, file: &str| {
            let read = std::fs::read(process.join(file)).unwrap_or_default();
            String::from_utf8_lossy(&read).replace('\0', "\n")
        };
        std::fs::read_dir("/proc")
            .expect("processes")
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|process| read(process, "environ").lines().any(|line| line == mine))
            .map(|process| read(&process, "cmdline"))
            .collect()
    }

    /// The scripted tools that run, without the shells around them.
    pub fn tools(&self) -> Vec<i32> {
        self.chat.processes("--as")
    }
}
