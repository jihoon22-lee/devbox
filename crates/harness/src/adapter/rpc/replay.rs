//! Runs one recorded run of Pi or Oh My Pi through its adapter. Line numbers are those of the
//! trace file, from 1.
//!
//! Only the answer to the opening `get_state` is taken from the trace. Later ones are made up from
//! what the tool holds by then: the adapter may ask at other moments than the recording did.

use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{ChatItemBody, ChosenSettings, ReportedSettings, SettingKey};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

/// For a new conversation whose tool never said an id.
const FRESH: &str = "f1111111-2222-4333-8444-555555555555";
/// For a run that answers but has no opening `get_state`.
const MADE_FILE: &str = "/fixture/1/made.jsonl";

#[derive(Default)]
pub(in crate::adapter) struct Play<'a> {
    /// The line of the `spawn` the run starts with, 0 for the first one.
    pub from: usize,
    pub open: Option<Open>,
    /// `save()` and `load()` after every step.
    pub reload: bool,
    /// Fed before every line of the tool.
    pub noise: &'a [Vec<u8>],
}

pub(in crate::adapter) struct Replay {
    pub events: BTreeMap<usize, Vec<Event>>,
    /// By the line that made the adapter write.
    pub writes: Vec<(usize, Value)>,
    pub args: Vec<String>,
    pub saved: Saved,
}

impl Replay {
    pub fn at(&self, line: usize) -> &[Event] {
        self.events.get(&line).map_or(&[], Vec::as_slice)
    }

    pub fn all(&self) -> impl Iterator<Item = &Event> {
        self.events.values().flatten()
    }

    /// The bodies of the items, in order.
    pub fn items(&self) -> impl Iterator<Item = &ChatItemBody> {
        self.all().filter_map(|event| match event {
            Event::Item(update) => Some(&update.body),
            _ => None,
        })
    }
}

fn folder_of(family: Family) -> PathBuf {
    let version = match family {
        Family::Pi => "pi/1.10.0",
        Family::Codex | Family::Synthetic => panic!("no traces of this kind for {family:?}"),
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(version)
}

fn trace(family: Family, name: &str) -> Vec<Value> {
    let file = folder_of(family).join(format!("{name}.jsonl"));
    std::fs::read_to_string(file)
        .expect("a fixture")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a trace line"))
        .collect()
}

/// Every recorded run of a tool: the trace and the line of its `spawn`.
pub(in crate::adapter) fn runs(family: Family) -> Vec<(String, usize)> {
    let mut names: Vec<String> = std::fs::read_dir(folder_of(family))
        .expect("the traces")
        .filter_map(|entry| {
            let name = entry.expect("an entry").file_name().into_string().ok()?;
            name.strip_suffix(".jsonl").map(str::to_owned)
        })
        .collect();
    names.sort();
    let mut runs = Vec::new();
    for name in names {
        for (at, line) in trace(family, &name).iter().enumerate() {
            if !line["msg"]["spawn"].is_null() {
                runs.push((name.clone(), at + 1));
            }
        }
    }
    runs
}

/// The lines of one run, its `spawn` first: the lines of its process up to that one's next
/// `spawn`.
fn run_of(lines: &[Value], from: usize) -> Vec<(usize, &Value)> {
    let spawns = |line: &Value| !line["msg"]["spawn"].is_null();
    let from = match from {
        0 => lines.iter().position(spawns).expect("a spawn") + 1,
        from => from,
    };
    let proc = &lines[from - 1]["proc"];
    assert!(spawns(&lines[from - 1]), "line {from} is no spawn");
    let rest = lines
        .iter()
        .enumerate()
        .skip(from)
        .filter(|(_, line)| &line["proc"] == proc)
        .take_while(|(_, line)| !spawns(line));
    std::iter::once((from - 1, &lines[from - 1]))
        .chain(rest)
        .map(|(at, line)| (at + 1, line))
        .collect()
}

/// The line and the answer of the `get_state` asked before the first instruction.
fn opening<'a>(run: &[(usize, &'a Value)]) -> Option<(usize, &'a Value)> {
    run.iter()
        .take_while(|(_, line)| !(line["dir"] == "out" && line["msg"]["type"] == "prompt"))
        .find(|(_, line)| {
            let msg = &line["msg"];
            line["dir"] == "in" && msg["type"] == "response" && msg["command"] == "get_state"
        })
        .map(|(at, line)| (*at, &line["msg"]))
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The `Open` of the run when a test gives none: a new conversation, or the one the tool went on
/// with.
pub(in crate::adapter) fn default_open(family: Family, name: &str, from: usize) -> Open {
    let lines = trace(family, name);
    let run = run_of(&lines, from);
    let folder = PathBuf::from(text(&run[0].1["msg"]["spawn"]["cwd"]));
    let state = opening(&run).map_or(Value::Null, |(_, msg)| msg["data"].clone());
    let mut open = Open {
        generation: 1,
        folder: folder.clone(),
        conversation: None,
        fresh: state["sessionId"].as_str().unwrap_or(FRESH).to_owned(),
        settings: ChosenSettings::default(),
        reported: ReportedSettings::default(),
        tokens: None,
        trust: FolderSettings::NotAsked,
        shown: Vec::new(),
        unsettled: Vec::new(),
        client: "0.0.0".into(),
    };
    if state["messageCount"].as_u64().unwrap_or(0) > 0 {
        let record = crate::adapter::rpc::Record {
            id: text(&state["sessionId"]),
            file: text(&state["sessionFile"]).into(),
            folder,
        };
        open.conversation = Some(Conversation {
            id: serde_json::to_string(&record).expect("a record"),
            used: true,
        });
        open.fresh = FRESH.into();
    }
    open
}

/// What the tool holds, as `get_state` says it.
struct Held {
    state: Value,
    /// A level asked for that no `thinking_level_changed` has confirmed: the tool had it already.
    level: Option<Value>,
}

impl Held {
    /// `asked` is the line the adapter wrote for a `set_*` that now succeeded.
    fn succeeded(&mut self, asked: &Value, data: &Value) {
        match asked["type"].as_str() {
            Some("set_model") => {
                self.state["model"] = if data["id"].is_null() {
                    json!({"provider": asked["provider"], "id": asked["modelId"]})
                } else {
                    data.clone()
                };
            }
            Some("set_thinking_level") => {
                if let Some(level) = self.level.take() {
                    self.state["thinkingLevel"] = level;
                }
            }
            _ => {}
        }
    }
}

struct Run<'a> {
    family: Family,
    adapter: Box<dyn Adapter>,
    contract: Contract,
    reload: bool,
    replay: Replay,
    lines: Vec<(usize, &'a Value)>,
    opening: Option<usize>,
    /// Where the trace is.
    at: usize,
    opened: bool,
    held: Held,
    /// Commands of the adapter that wait for a response of the trace.
    waiting: Vec<Value>,
    /// By the line of a recorded command turned into one of ours: the id of what was written.
    converted: BTreeMap<usize, String>,
}

/// Something still to be given to the adapter.
enum Next {
    Wrote(u64),
    Reply(Value),
}

impl Run<'_> {
    fn has_responses(&self) -> bool {
        self.lines
            .iter()
            .any(|(_, line)| line["dir"] == "in" && line["msg"]["type"] == "response")
    }

    /// Whether the rest of the run has a response to `command` that no waiting command takes.
    fn recorded(&self, command: &str) -> bool {
        let left = self.lines.iter().filter(|(at, line)| {
            let msg = &line["msg"];
            *at > self.at
                && line["dir"] == "in"
                && msg["type"] == "response"
                && msg["command"] == command
        });
        let taken = self.waiting.iter().filter(|line| line["type"] == command);
        left.count() > taken.count()
    }

    /// The answer the trace cannot give. `None` when the command waits for the trace, or gets none.
    fn made_up(&mut self, sent: &Value, converted: bool) -> Option<Value> {
        let command = sent["type"].as_str()?;
        let reply = |success: bool, data: Value| {
            let mut reply = json!({"id": sent["id"], "type": "response", "command": command,
                "success": success, "data": data});
            if !success {
                reply["error"] = "not recorded".into();
            }
            Some(reply)
        };
        let opening = self.held.state.is_null();
        match command {
            "get_state" if !opening => reply(true, self.held.state.clone()),
            "get_state" if self.opening.is_some() || !self.has_responses() => None,
            "get_state" => {
                let id = sent_id(&self.replay.args).unwrap_or(FRESH);
                self.held.state = json!({
                    "model": {"provider": "mock", "id": "mock-a"}, "thinkingLevel": "medium",
                    "sessionId": id, "sessionFile": MADE_FILE, "messageCount": 0,
                });
                reply(true, self.held.state.clone())
            }
            "set_model" | "set_thinking_level" if !converted => {
                if command == "set_thinking_level" {
                    self.held.level = Some(sent["level"].clone());
                }
                self.held.succeeded(sent, &Value::Null);
                reply(true, Value::Null)
            }
            _ if converted || self.recorded(command) => None,
            _ => reply(false, Value::Null),
        }
    }

    fn step(&mut self, input: Input<'_>, line: usize) {
        let mut next = VecDeque::new();
        self.one(input, line, &mut next);
        while let Some(input) = next.pop_front() {
            match input {
                Next::Wrote(id) => self.one(Input::Wrote(id), line, &mut next),
                Next::Reply(reply) => {
                    self.waiting.retain(|sent| sent["id"] != reply["id"]);
                    let bytes = reply.to_string().into_bytes();
                    self.one(out(&bytes), line, &mut next);
                }
            }
        }
    }

    fn one(&mut self, input: Input<'_>, line: usize, next: &mut VecDeque<Next>) {
        let converted = matches!(input, Input::Do(_));
        let step = self.adapter.step(input.clone());
        if let Err(broken) = self.contract.see(&input, &step) {
            panic!("line {line}: {broken:?}");
        }
        for event in &step.events {
            self.opened |= matches!(event, Event::Opened { .. });
        }
        if !step.events.is_empty() {
            let events = self.replay.events.entry(line).or_default();
            events.extend(step.events.clone());
        }
        for write in &step.writes {
            let bytes = write.bytes.strip_suffix(b"\n").expect("a line feed");
            assert!(!bytes.contains(&b'\n'), "one line");
            let sent: Value = serde_json::from_slice(bytes).expect("JSON");
            assert!(sent.is_object(), "one object: {sent}");
            next.push_back(Next::Wrote(write.id));
            if converted {
                self.converted.insert(line, text(&sent["id"]));
            }
            match self.made_up(&sent, converted) {
                Some(reply) => next.push_back(Next::Reply(reply)),
                None => self.waiting.push(sent.clone()),
            }
            self.replay.writes.push((line, sent));
        }
        if self.reload {
            let saved = self.adapter.save();
            self.adapter = tool(self.family).load(&saved).expect("loads");
        }
    }

    /// A recorded response, with the id of the command of ours that it answers.
    fn response(&mut self, at: usize, msg: &Value) -> Option<Value> {
        // Only the opening `get_state` is taken from the trace.
        if msg["command"] == "get_state" && Some(at) != self.opening {
            return None;
        }
        let asked = self
            .lines
            .iter()
            .rfind(|(line, out)| *line < at && out["dir"] == "out" && out["msg"]["id"] == msg["id"])
            .and_then(|(line, _)| self.converted.get(line));
        let waits = |sent: &Value| match asked {
            Some(id) => sent["id"] == id.as_str(),
            None => sent["type"] == msg["command"],
        };
        let sent = self.waiting.iter().find(|sent| waits(sent))?.clone();
        if Some(at) == self.opening {
            self.held.state = msg["data"].clone();
        } else if msg["success"] == true {
            self.held.succeeded(&sent, &msg["data"]);
        }
        let mut msg = msg.clone();
        msg["id"] = sent["id"].clone();
        Some(msg)
    }

    /// The user's action behind a line we wrote while recording, as far as one is read yet.
    fn command(&mut self, msg: &Value) -> Option<Command> {
        let steer = || Command::Steer {
            id: format!("s{}", self.at),
            turn: String::new(),
            content: content(&text(&msg["message"])),
        };
        let (key, value) = match msg["type"].as_str()? {
            "prompt" if msg["streamingBehavior"].is_null() => {
                return Some(Command::Instruct {
                    id: format!("i{}", self.at),
                    content: content(&text(&msg["message"])),
                    settings: ChosenSettings::default(),
                });
            }
            "prompt" if msg["streamingBehavior"] == "steer" => return Some(steer()),
            "steer" => return Some(steer()),
            "compact" => return Some(Command::Compact),
            "set_model" => (
                SettingKey::Model,
                format!("{}/{}", text(&msg["provider"]), text(&msg["modelId"])),
            ),
            "set_thinking_level" => {
                self.held.level = Some(msg["level"].clone());
                (SettingKey::Effort, text(&msg["level"]))
            }
            _ => return None,
        };
        Some(Command::Set {
            key,
            value: Some(value),
        })
    }
}

/// What the user wrote, as the app sends it.
fn content(text: &str) -> ChatContent {
    match text.strip_prefix('/') {
        Some(command) => {
            let (name, args) = command.split_once(' ').unwrap_or((command, ""));
            ChatContent::Command {
                name: name.into(),
                args: args.into(),
            }
        }
        None => ChatContent::Text { text: text.into() },
    }
}

/// The id the arguments ask for.
fn sent_id(args: &[String]) -> Option<&str> {
    let at = args.iter().position(|arg| arg == "--session-id")?;
    args.get(at + 1).map(String::as_str)
}

fn out(bytes: &[u8]) -> Input<'_> {
    Input::Line {
        stream: Stream::Out,
        bytes,
    }
}

pub(in crate::adapter) fn replay(family: Family, name: &str, play: &Play<'_>) -> Replay {
    let lines = trace(family, name);
    let lines = run_of(&lines, play.from);
    let spawn = lines[0].0;
    let open = play
        .open
        .clone()
        .unwrap_or_else(|| default_open(family, name, spawn));
    let args = tool(family).arguments(&open);
    let adapter = tool(family).open(open);
    let saved = adapter.save();
    let mut run = Run {
        family,
        adapter,
        contract: Contract::default(),
        reload: play.reload,
        replay: Replay {
            events: BTreeMap::new(),
            writes: Vec::new(),
            args,
            saved,
        },
        opening: opening(&lines).map(|(at, _)| at),
        lines,
        at: spawn,
        opened: false,
        held: Held {
            state: Value::Null,
            level: None,
        },
        waiting: Vec::new(),
        converted: BTreeMap::new(),
    };
    run.step(Input::Started, spawn);

    let lines = run.lines.clone();
    let mut ended = false;
    for &(at, line) in &lines[1..] {
        run.at = at;
        let msg = &line["msg"];
        match line["dir"].as_str() {
            Some("in") => {
                for noise in play.noise {
                    run.step(out(noise), at);
                }
                let msg = if msg["type"] == "response" {
                    run.response(at, msg)
                } else {
                    if msg["type"] == "thinking_level_changed" {
                        run.held.state["thinkingLevel"] = msg["level"].clone();
                        run.held.level = None;
                    }
                    Some(msg.clone())
                };
                if let Some(msg) = msg {
                    run.waiting.retain(|sent| sent["id"] != msg["id"]);
                    run.step(out(msg.to_string().as_bytes()), at);
                }
            }
            // A tool that is not open is given no command.
            Some("out") if run.opened => {
                if let Some(command) = run.command(msg) {
                    run.step(Input::Do(command), at);
                }
            }
            _ if msg["stdin"] == "EOF" => run.step(Input::Close, at),
            _ if !msg["exit"].is_null() => {
                for line in text(&msg["stderr"]).lines() {
                    let input = Input::Line {
                        stream: Stream::Err,
                        bytes: line.as_bytes(),
                    };
                    run.step(input, at);
                }
                // A tool that ended while open owes nothing more, so this is asked before.
                if run.opened {
                    run.contract.finish().expect("nothing left open");
                }
                let code = msg["exit"].as_i64().and_then(|code| code.try_into().ok());
                run.step(Input::Ended { code, signal: None }, at);
                ended = true;
                break;
            }
            _ => {}
        }
    }
    if (!ended || !run.opened)
        && let Err(broken) = run.contract.finish()
    {
        panic!("{name}@{spawn}: {broken:?}");
    }
    run.replay.saved = run.adapter.save();
    run.replay
}
