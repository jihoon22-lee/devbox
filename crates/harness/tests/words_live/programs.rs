//! The other programs on a conversation: one that only reads it, and the tool in a terminal.

use super::{PATIENCE, Place, lines_of, program};
use crate::running;
use devbox_harness::adapter::Family;
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// A tool that is asked one thing after another, as by the reader of past conversations.
pub struct Asked {
    family: Family,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    number: u64,
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Asked {
    /// Started in the home folder: which one is asked about says the request.
    pub fn open(place: &Place) -> Self {
        let mut process = program(place);
        match place.family {
            Family::Codex => process.arg("app-server"),
            Family::OpenCode => process.arg("acp"),
            _ => process.args(["acp", "--process-per-session"]),
        };
        let mut child = process
            .current_dir(place.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        Self {
            family: place.family,
            stdin: child.stdin.take().expect("stdin"),
            lines: lines_of(child.stdout.take().expect("stdout")),
            child,
            number: 0,
        }
    }

    /// The answer, and the lines that came before it.
    pub fn ask(&mut self, method: &str, params: &Value) -> (Value, Vec<Value>) {
        self.number += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.number, "method": method, "params": params});
        writeln!(self.stdin, "{line}").expect("write");
        let mut before = Vec::new();
        loop {
            let line = self.lines.recv_timeout(PATIENCE).expect("an answer");
            let line: Value = serde_json::from_str(&line).expect("JSON");
            if line["id"] == self.number {
                return (line, before);
            }
            before.push(line);
        }
    }

    /// The conversations of a folder: the ID and the title of each.
    pub fn listed(&mut self, folder: &Path) -> Vec<(String, String)> {
        let (method, list, id, title) = match self.family {
            Family::Codex => ("thread/list", "data", "id", "name"),
            _ => ("session/list", "sessions", "sessionId", "title"),
        };
        let answer = self.ask(method, &json!({"cwd": folder})).0;
        let list = answer["result"][list].as_array().expect("a list");
        let text = |value: &Value| value.as_str().expect("a text").to_owned();
        list.iter()
            .map(|talk| (text(&talk[id]), text(&talk[title])))
            .collect()
    }

    /// What was said in a conversation, without going on with it.
    pub fn said(&mut self, id: &str, folder: &Path) -> Vec<String> {
        let text = |text: &Value| text.as_str().map(str::to_owned);
        if self.family == Family::Codex {
            let answer = self.ask("thread/items/list", &json!({"threadId": id})).0;
            let items = answer["result"]["data"].as_array().expect("items").iter();
            let items = items.map(|entry| &entry["item"]);
            return items
                .filter_map(|item| text(&item["text"]).or(text(&item["content"][0]["text"])))
                .collect();
        }
        let load = json!({"sessionId": id, "cwd": folder, "mcpServers": []});
        let (answer, before) = self.ask("session/load", &load);
        assert!(answer["error"].is_null(), "{answer}");
        let updates = before.iter().map(|line| &line["params"]["update"]);
        updates
            .filter_map(|update| text(&update["content"]["text"]))
            .collect()
    }
}

/// The tool as the user starts it in a terminal, with a conversation it has had before.
pub struct Terminal {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs its arguments on a screen of their own.
const SCREEN: &str = "import pty, sys; pty.spawn(sys.argv[1:])";

impl Terminal {
    pub fn open(place: &Place, id: &str) -> Self {
        Self::start(place, program(place), id)
    }

    /// As in tmux, where the tool sees that it is on a screen.
    pub fn on_a_screen(place: &Place, id: &str) -> Self {
        let tool = program(place);
        let mut process = Process::new("python3");
        process.args(["-c", SCREEN]).arg(tool.get_program());
        process.args(tool.get_args());
        Self::start(place, process, id)
    }

    fn start(place: &Place, mut process: Process, id: &str) -> Self {
        let words: &[&str] = match place.family {
            Family::Codex => &["-c", "tui.x=1", "resume", id],
            Family::OpenCode => &["-s", id],
            Family::Antigravity => &["--conversation", id],
            Family::Pi => &["--session-id", id],
            _ => &["--resume", id],
        };
        let mut child = process
            .args(words)
            .current_dir(place.folder())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        Self {
            stdin: child.stdin.take(),
            lines: lines_of(child.stdout.take().expect("stdout")),
            child,
        }
    }

    /// The one answer to a line, `None` when the tool is gone.
    pub fn say(&mut self, text: &str) -> Option<String> {
        // One that refused does not read.
        let _ = writeln!(self.stdin.as_mut().expect("stdin"), "{text}");
        self.lines.recv_timeout(PATIENCE).ok()
    }

    /// Whether it ended well, and what it complained of.
    pub fn end(mut self, how: &str) -> (bool, String) {
        let _ = write!(self.stdin.as_mut().expect("stdin"), "{how}");
        if how.is_empty() {
            self.stdin = None;
        }
        let mut said = String::new();
        let mut stderr = self.child.stderr.take().expect("stderr");
        stderr.read_to_string(&mut said).expect("text");
        assert_eq!(self.lines.recv_timeout(PATIENCE).ok(), None);
        (self.child.wait().expect("the end").success(), said)
    }
}

/// How often a program opened this conversation while another one had it open. No other was.
pub fn overlaps(place: &Place, id: &str) -> usize {
    let log = std::fs::read_to_string(place.home.path().join("overlap.log")).unwrap_or_default();
    let ids: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("JSON")["id"].take())
        .collect();
    assert!(ids.iter().all(|one| one == id), "{ids:?}");
    ids.len()
}

/// Waits for what another process does.
pub fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < PATIENCE, "no {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How many processes run in this folder. One that has ended is in none.
pub fn here(folder: &Path) -> usize {
    let entries = std::fs::read_dir("/proc").expect("processes").flatten();
    let folders = entries.filter_map(|entry| std::fs::read_link(entry.path().join("cwd")).ok());
    folders.filter(|one| one == folder).count()
}

/// The processes a tool has left, ended with the test.
pub struct Left(pub Vec<u64>);

impl Left {
    /// Those it wrote down.
    pub fn of(place: &Place) -> Self {
        let record = place.record();
        let left = record.iter().filter_map(|line| line["left"].as_array());
        Self(left.flatten().filter_map(Value::as_u64).collect())
    }

    pub fn end(&mut self) {
        for pid in self.0.drain(..) {
            let pid_of = i32::try_from(pid).ok().and_then(Pid::from_raw);
            let _ = kill_process(pid_of.expect("a process"), Signal::KILL);
            let started = Instant::now();
            while running(pid) && started.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        self.end();
    }
}
