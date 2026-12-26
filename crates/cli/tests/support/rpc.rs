//! Conversations whose `pi` or `omp` is the scripted one (`fake-pi.py`, `fake-omp.py`). No
//! installed tool is on the `PATH` of this daemon.

use super::chat::{Chat, request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// One of the two tools, with what the tests need to know of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rpc {
    /// The profile it comes with, which is also the name of its program.
    pub profile: &'static str,
    script: &'static str,
    mode: &'static str,
    /// A settings file of a folder that can start programs, and without which it can be opened.
    pub file: &'static str,
    /// The permission that has the tool run everything.
    pub unasked: &'static str,
}

pub const PI: Rpc = Rpc {
    profile: "pi",
    script: "pi/fake-pi.py",
    mode: "rpc",
    file: ".pi/settings.json",
    unasked: "unasked",
};
pub const OMP: Rpc = Rpc {
    profile: "omp",
    script: "omp/fake-omp.py",
    mode: "rpc-ui",
    file: ".mcp.json",
    unasked: "yolo",
};
pub const BOTH: [Rpc; 2] = [PI, OMP];

pub struct RpcChat {
    pub chat: Chat,
    pub tool: Rpc,
    /// Where the tool keeps its conversations and settings.
    pub dir: PathBuf,
}

impl RpcChat {
    /// A daemon that is not launched yet.
    pub fn new(tool: Rpc) -> Self {
        let mut chat = Chat::new();
        let dir = chat.daemon.home.path().join("scripted");
        std::fs::create_dir(&dir).expect("folder of the scripted tool");
        chat.without_installed_tools();
        let folder = ("PI_CODING_AGENT_DIR".into(), dir.display().to_string());
        chat.daemon.extra_env.push(folder);
        let mut rpc = Self { chat, tool, dir };
        rpc.probe_default(&rpc.dir.clone());
        rpc
    }

    /// The unconfigured tool sees this script even with a private HOME.
    pub fn probe_default(&mut self, folder: &Path) {
        let default = devbox_core::sh_quote(folder.to_str().expect("fixture folder"));
        // By its path: what it does with tools stands in a file beside it.
        let fake = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../harness/fixtures")
            .join(self.tool.script)
            .canonicalize()
            .expect("scripted tool");
        let fake = devbox_core::sh_quote(fake.to_str().expect("UTF-8 path"));
        let body = format!(
            "#!/bin/sh\nif test -z \"$PI_CODING_AGENT_DIR\"; then export PI_CODING_AGENT_DIR={default}; fi\nexec python3 -B {fake} \"$@\"\n"
        );
        self.chat.fake(self.tool.profile, &body);
    }

    /// A launched daemon whose scripted tool is set up as `setup` says.
    pub fn launched(tool: Rpc, setup: Value) -> Self {
        let mut rpc = Self::new(tool);
        rpc.set_up(setup);
        rpc.chat.daemon.launch();
        rpc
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

    /// The same with the permission that has the tool run everything.
    pub fn unasked(&self, prompt: &str) -> Value {
        let mut request = self.request(prompt);
        request["settings"] = json!({"permission":self.tool.unasked});
        request
    }

    /// What the processes were started with and received.
    pub fn received(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("fake-received.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The arguments and the folders of each process.
    pub fn starts(&self) -> Vec<Value> {
        let mut received = self.received();
        received.retain(|entry| entry.get("args").is_some());
        received
    }

    /// The commands of the type `kind`, in their order.
    pub fn got(&self, kind: &str) -> Vec<Value> {
        let mut received = self.received();
        received.retain(|entry| entry["type"] == kind);
        received
    }

    /// The text of each instruction, in their order.
    pub fn told(&self) -> Vec<String> {
        let texts = self.got("prompt").into_iter();
        texts
            .filter_map(|line| line["message"].as_str().map(str::to_owned))
            .collect()
    }

    /// The files of the conversations the tool has kept.
    pub fn conversations(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut folders = vec![self.dir.join("sessions")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten() {
                let path = entry.expect("conversation").path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|kind| kind == "jsonl") {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }

    /// The scripted tools that run, without the shells around them.
    pub fn tools(&self) -> Vec<i32> {
        self.chat.processes(self.tool.mode)
    }
}
