//! `fake-acp.py` spoken with line by line: what no adapter writes, and the order of what comes.

use super::fields::kind;
use super::run::{Folders, PATIENCE, about, read};
use crate::adapter::{Family, Stream};
use serde_json::{Value, json};
use std::io::Write as _;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

pub(super) struct Pipe {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<(Stream, Vec<u8>)>,
    conversation: String,
    /// Every line of either side, in the order it was seen here.
    wrote: Vec<Value>,
    pub out: Vec<Value>,
    seen: usize,
}

impl Pipe {
    /// A new conversation in the work folder. OpenCode is told to ask.
    pub fn open(folders: &Folders) -> Self {
        let words: &[&str] = match folders.family {
            Family::OpenCode => &["acp"],
            _ => &["acp", "--process-per-session"],
        };
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        let ask = json!({"permissions": [{"action": "*", "resource": "*", "effect": "ask"}]});
        let mut child = folders
            .command(&words)
            .env("OPENCODE_CONFIG_CONTENT", ask.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        let (send, lines) = channel();
        read(Stream::Out, child.stdout.take().expect("stdout"), send);
        let mut pipe = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            conversation: String::new(),
            wrote: Vec::new(),
            out: Vec::new(),
            seen: 0,
        };
        let session = json!({"compaction": {}});
        let client = json!({"protocolVersion": 1, "clientCapabilities": {"session": session}});
        pipe.ask("initialize", client);
        let folder = json!({"cwd": folders.work(), "mcpServers": []});
        let opened = pipe.ask("session/new", folder);
        let id = opened["result"]["sessionId"].as_str().expect("an id");
        pipe.conversation = id.to_owned();
        // The first instruction gives the conversation its title, which is of no use here.
        pipe.reply_to("first");
        pipe
    }

    /// Lines of ours, in one write.
    pub fn send(&mut self, lines: &[Value]) {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let stdin = self.stdin.as_mut().expect("open");
        stdin.write_all(text.as_bytes()).expect("a write");
        self.wrote.extend_from_slice(lines);
    }

    fn request(&self, method: &str, mut params: Value) -> Value {
        if !self.conversation.is_empty() {
            params["sessionId"] = json!(self.conversation);
        }
        json!({"jsonrpc": "2.0", "method": method, "params": params})
    }

    /// An instruction, not sent yet. `id` is a number no other request has.
    pub fn prompt(&self, id: u64, text: &str) -> Value {
        let text = json!({"prompt": [{"type": "text", "text": text}]});
        let mut prompt = self.request("session/prompt", text);
        prompt["id"] = json!(id);
        prompt
    }

    pub fn cancel(&self) -> Value {
        self.request("session/cancel", json!({}))
    }

    /// Sends a request and gives what it is answered with.
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = json!(format!("ask{}", self.wrote.len()));
        let mut request = self.request(method, params);
        request["id"] = id.clone();
        self.send(&[request]);
        let answered = |line: &Value| line["id"] == id && line.get("method").is_none();
        self.until(answered).pop().expect("a reply")
    }

    /// Instructs at rest, and gives what the instruction is answered with.
    pub fn reply_to(&mut self, text: &str) -> Value {
        let prompt = json!({"prompt": [{"type": "text", "text": text}]});
        self.ask("session/prompt", prompt)
    }

    /// The lines not yet looked at, up to the one that `last` accepts.
    pub fn until(&mut self, last: impl Fn(&Value) -> bool) -> Vec<Value> {
        let from = self.seen;
        loop {
            while self.seen < self.out.len() {
                self.seen += 1;
                if last(&self.out[self.seen - 1]) {
                    return self.out[from..self.seen].to_vec();
                }
            }
            let line = self.lines.recv_timeout(PATIENCE);
            let Ok((_, line)) = line else {
                panic!("no such line in {:#?}", &self.out[from..]);
            };
            self.out.push(serde_json::from_slice(&line).expect("JSON"));
        }
    }

    pub fn until_text(&mut self, text: &str) -> Vec<Value> {
        self.until(|line| line["params"]["update"]["content"]["text"] == text)
    }

    /// Closes the input and gives what still comes, and the exit code.
    pub fn close_input(&mut self) -> (Vec<Value>, Option<i32>) {
        self.stdin = None;
        self.rest()
    }

    pub fn terminate(&mut self) -> (Vec<Value>, Option<i32>) {
        let pid = rustix::process::Pid::from_child(&self.child);
        rustix::process::kill_process(pid, rustix::process::Signal::TERM).expect("a signal");
        self.rest()
    }

    fn rest(&mut self) -> (Vec<Value>, Option<i32>) {
        let from = self.seen;
        loop {
            match self.lines.recv_timeout(PATIENCE) {
                Ok((_, line)) => self.out.push(serde_json::from_slice(&line).expect("JSON")),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the fake goes on"),
            }
        }
        self.seen = self.out.len();
        let status = self.child.wait().expect("wait");
        (self.out[from..].to_vec(), status.code())
    }

    /// How the instruction with this number was answered: every reply to it there was.
    pub fn replies(&self, id: u64) -> Vec<&str> {
        let lines = self.out.iter();
        // The numbers of the tool's own requests may be the same.
        let replies = lines.filter(|line| line["id"] == id && line.get("method").is_none());
        replies
            .map(|line| line["result"]["stopReason"].as_str().unwrap_or("error"))
            .collect()
    }

    pub fn kinds(&self, lines: &[Value]) -> Vec<String> {
        let kinds = lines
            .iter()
            .map(|line| kind(&about(line, &self.wrote), line));
        kinds.collect()
    }
}

impl Drop for Pipe {
    /// Only the process that was started here is ended, if it still runs.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
