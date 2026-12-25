//! A scripted tool with conversations that were made outside Devbox, and the tool as another
//! program of the user runs it.

use super::{
    chat::{Chat, PATIENCE, call},
    scripted::{Scripted, Tool},
};
use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
};

/// A daemon with a scripted tool, in whose files conversations of before are.
pub struct Outside {
    tool: Tool,
    pub scripted: Scripted,
    pub client: Client,
}

impl Outside {
    /// `past` as the scripted tools have it, without the folder: the daemon's work folder.
    pub async fn new(tool: Tool, past: &[Value]) -> Self {
        let scripted = Scripted::launched(tool);
        let client = scripted.chat().daemon.client().await;
        let one = Self {
            tool,
            scripted,
            client,
        };
        one.set_up(past);
        one
    }

    pub fn set_up(&self, past: &[Value]) {
        let mut past = past.to_vec();
        for talk in &mut past {
            let folder = talk.get("folder").cloned();
            talk["folder"] = folder.unwrap_or_else(|| json!(self.chat().folder));
        }
        let setup = json!({"past":past,"words":true});
        std::fs::write(self.dir().join("fake.json"), setup.to_string()).expect("setup");
    }

    pub fn chat(&self) -> &Chat {
        self.scripted.chat()
    }

    /// Where the tool keeps its files.
    fn dir(&self) -> &Path {
        match &self.scripted {
            Scripted::Codex(one) => &one.home,
            Scripted::Acp(one) => &one.dir,
            _ => panic!("{:?} lists nothing", self.tool),
        }
    }

    pub fn profile(&self) -> &'static str {
        match self.tool {
            Tool::Codex => "codex",
            Tool::OpenCode => "opencode",
            Tool::Antigravity => "antigravity",
            other => panic!("{other:?} lists nothing"),
        }
    }

    /// Adjust the replies, leaving the scripted tool's own record and folder checks intact.
    pub fn edit_replies(&self, edits: &str) {
        let bin = self.chat().daemon.home.path().join("bin");
        let program = bin.join(self.profile());
        let original = bin.join("original");
        std::fs::rename(&program, &original).expect("owned program");
        let quoted = devbox_core::sh_quote(original.to_str().expect("UTF-8 path"));
        let edits = devbox_core::sh_quote(edits);
        let body = format!("#!/bin/sh\n{quoted} \"$@\" | sed -u {edits}\n");
        devbox_test_support::write_executable(&program, &body);
    }

    /// Every file of the tool, but for what it was given.
    pub fn record(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![self.dir().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("record") {
                let path = entry.expect("record").path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.to_string_lossy().ends_with("received.jsonl") {
                    let bytes = std::fs::read(&path).expect("record");
                    files.insert(path, bytes);
                }
            }
        }
        files
    }

    /// The lines the tool was sent, in their order.
    pub fn lines(&self) -> Vec<Value> {
        let received = self.scripted.received();
        let lines = received.iter().filter_map(|entry| entry.get("line"));
        lines.cloned().collect()
    }

    pub fn sent(&self, method: &str) -> usize {
        let lines = self.lines();
        lines.iter().filter(|line| line["method"] == method).count()
    }

    /// How often the tool was started.
    pub fn starts(&self) -> usize {
        let received = self.scripted.received();
        let start = |entry: &&Value| entry.get("args").or(entry.get("arguments")).is_some();
        received.iter().filter(start).count()
    }

    /// `agents.import_session`, with the yes to the question about other programs.
    pub fn import(&self, id: &str) -> Value {
        let mut request = import(self.profile(), &self.chat().folder, id);
        request["alone"] = json!(true);
        request
    }

    pub async fn imported(&self, id: &str) -> Value {
        call(&self.client, "agents.import_session", self.import(id)).await
    }

    pub async fn candidates(&self) -> Value {
        let ask = json!({"profile":self.profile(),"folder":self.chat().folder});
        call(&self.client, "agents.import_candidates", ask).await
    }

    pub async fn tasks(&self) -> usize {
        let tasks = self.chat().query("SELECT id FROM agents_tasks").await;
        tasks.len()
    }

    /// The tool as a program of the user starts it, beside Devbox.
    pub fn elsewhere(&self) -> Elsewhere {
        let (program, arguments): (_, &[&str]) = match self.tool {
            Tool::Codex => ("codex", &["app-server"]),
            Tool::OpenCode => ("opencode", &["acp"]),
            _ => ("agy", &["acp", "--process-per-session"]),
        };
        let home = self.chat().daemon.home.path();
        let asks = json!({"permissions":[{"action":"*","resource":"*","effect":"ask"}]});
        let mut child = Command::new(home.join("bin").join(program))
            .args(arguments)
            .current_dir(&self.chat().folder)
            .env("HOME", home)
            .env("CODEX_HOME", self.dir())
            .env("OPENCODE_CONFIG_CONTENT", asks.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the scripted tool");
        let output = BufReader::new(child.stdout.take().expect("output"));
        let (told, lines) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let line = serde_json::from_str(&line).expect("JSON");
                if told.send(line).is_err() {
                    return;
                }
            }
        });
        Elsewhere {
            input: child.stdin.take().expect("input"),
            child,
            lines,
            tool: self.tool,
        }
    }

    /// Another program that answers in the conversation `id` and waits for an approval.
    pub fn answering(&self, id: &str) -> (Elsewhere, Value) {
        let mut other = self.elsewhere();
        other.open(id, &self.chat().folder);
        let (method, params) = match self.tool {
            Tool::Codex => {
                let input = json!([{"type":"text","text":"run: echo 하나","text_elements":[]}]);
                ("turn/start", json!({"threadId":id,"input":input}))
            }
            _ => {
                let prompt = json!([{"type":"text","text":"run: echo 하나"}]);
                ("session/prompt", json!({"sessionId":id,"prompt":prompt}))
            }
        };
        other.send(json!({"id":3,"method":method,"params":params}));
        let asked = other.told(|line| line.get("id").is_some() && line.get("method").is_some());
        (other, asked)
    }
}

/// A process of the tool that is not Devbox's. It ends with the test.
pub struct Elsewhere {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    tool: Tool,
}

impl Drop for Elsewhere {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Elsewhere {
    fn send(&mut self, mut line: Value) {
        if self.tool != Tool::Codex {
            line["jsonrpc"] = json!("2.0");
        }
        writeln!(self.input, "{line}").expect("the scripted tool reads");
    }

    /// The next line that `wanted` holds for.
    fn told(&self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = self.lines.recv_timeout(PATIENCE).expect("a line in time");
            if wanted(&line) {
                return line;
            }
        }
    }

    fn reply(&self, id: u64) -> Value {
        let reply = self.told(|line| line["id"] == id && line.get("method").is_none());
        assert_eq!(reply.get("error"), None, "{reply}");
        reply
    }

    pub fn open(&mut self, id: &str, folder: &Path) {
        let params = json!({"protocolVersion":1,"clientCapabilities":{},
            "clientInfo":{"name":"other","version":"1"}});
        self.send(json!({"id":1,"method":"initialize","params":params}));
        self.reply(1);
        let (method, params) = match self.tool {
            Tool::Codex => ("thread/resume", json!({"threadId":id,"cwd":folder})),
            _ => {
                let params = json!({"sessionId":id,"cwd":folder,"mcpServers":[]});
                ("session/resume", params)
            }
        };
        self.send(json!({"id":2,"method":method,"params":params}));
        self.reply(2);
    }

    /// Says yes to what was `asked`, and waits for the end of the answer.
    pub fn finishes(&mut self, asked: &Value) {
        let (result, option) = match self.tool {
            Tool::Codex => (json!({"decision":"accept"}), None),
            Tool::OpenCode => (json!({}), Some("once")),
            _ => (json!({}), Some("allow")),
        };
        let result = option.map_or(
            result,
            |option| json!({"outcome":{"outcome":"selected","optionId":option}}),
        );
        self.send(json!({"id":asked["id"],"result":result}));
        if self.tool == Tool::Codex {
            let end = self.told(|line| line["method"] == "turn/completed");
            assert_eq!(end["params"]["turn"]["status"], "completed");
        } else {
            assert_eq!(self.reply(3)["result"]["stopReason"], "end_turn");
        }
    }

    pub fn runs(&mut self) -> bool {
        self.child.try_wait().expect("the scripted tool").is_none()
    }
}

/// `agents.import_session`, without an answer to the question about other programs.
pub fn import(profile: &str, folder: &Path, id: &str) -> Value {
    json!({"requestId":uuid::Uuid::new_v4().simple().to_string(),"profile":profile,
        "folder":folder,"conversation":id,"projectId":null})
}
