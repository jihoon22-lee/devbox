//! Runs one recorded run of Pi or Oh My Pi through its adapter. Line numbers are those of the
//! trace file, from 1.
//!
//! Only the answer to the opening `get_state` is taken from the trace. Later ones are made up from
//! what the tool holds by then: the adapter may ask at other moments than the recording did.

mod checked;
mod input;
pub(in crate::adapter) use checked::checked;

use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{ChatItemBody, ChosenSettings, ReportedSettings};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// For a new conversation whose tool never said an id.
const FRESH: &str = "f1111111-2222-4333-8444-555555555555";
/// For a run that answers but has no opening `get_state`.
const MADE_FILE: &str = "/fixture/1/made.jsonl";
/// The file of a resumed Oh My Pi run that has no opening `get_state`.
const NO_FILE: &str = "/fixture/1/nope.jsonl";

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
    /// The lines of the tool that the adapter took to be of a turn whose start never came.
    pub headless: Vec<usize>,
    /// The lines at which the adapter asked how things went, as after lost lines.
    pub asked_after: Vec<usize>,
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
        Family::Omp => "omp/19.8.0",
        _ => panic!("no traces of this kind for {family:?}"),
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(version)
}

pub(in crate::adapter) fn trace(family: Family, name: &str) -> Vec<Value> {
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
        ignored: Vec::new(),
        client: "0.0.0".into(),
        program: String::new(),
        unsure: false,
        pi_home: None,
        from_terminal: false,
        delegate: None,
    };
    let mut held = (state["messageCount"].as_u64().unwrap_or(0) > 0)
        .then(|| (text(&state["sessionId"]), text(&state["sessionFile"])));
    // Oh My Pi resumed a conversation and did not say which.
    if state.is_null()
        && let Some(args) = run[0].1["msg"]["spawn"]["args"].as_array()
        && let Some(at) = args.iter().position(|arg| arg == "--resume")
    {
        held = Some((text(&args[at + 1]), NO_FILE.into()));
    }
    if let Some((id, file)) = held {
        let record = crate::adapter::rpc::Record {
            id,
            file: file.into(),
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
                    // Only Oh My Pi says what was configured, and its state has the field.
                    if self.state.get("configuredThinkingLevel").is_some() {
                        self.state["configuredThinkingLevel"] = level.clone();
                    }
                    self.state["thinkingLevel"] = level;
                }
            }
            _ => {}
        }
    }
}

struct Run<'a> {
    family: Family,
    /// The id of the conversation the adapter asks for.
    asked: String,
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
    /// The open turn and the open requests, as the events said them.
    turn: Option<String>,
    requests: BTreeSet<String>,
    /// The type of the recorded line we wrote last.
    wrote_last: String,
    generation: u32,
}

/// Something still to be given to the adapter.
enum Next {
    Wrote(u64),
    Reply(Value),
}

impl Run<'_> {
    /// Whether the tool said anything it could be asked after.
    fn has_responses(&self) -> bool {
        self.lines.iter().any(|(_, line)| {
            let kind = &line["msg"]["type"];
            line["dir"] == "in" && (kind == "response" || kind == "ready")
        })
    }

    /// Whether the rest of the run has a response to `command` that no waiting command takes.
    fn recorded(&self, command: &str) -> bool {
        // A later turn's statistics cannot stand in for this check. Some
        // recordings ask for totals only after several complete turns.
        if command == "get_session_stats"
            && self.opened
            && !self
                .lines
                .iter()
                .any(|(at, line)| *at == self.at + 1 && line["msg"]["type"] == command)
        {
            return false;
        }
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
                let id = &self.asked;
                self.held.state = json!({
                    "model": {"provider": "mock", "id": "mock-a"}, "thinkingLevel": "medium",
                    "sessionId": id, "sessionFile": MADE_FILE, "messageCount": 0,
                });
                reply(true, self.held.state.clone())
            }
            // Not in every recording of Oh My Pi.
            "set_event_filter" if !self.recorded(command) => reply(true, Value::Null),
            "set_model" | "set_thinking_level" if !converted => {
                if command == "set_thinking_level" {
                    self.held.level = Some(sent["level"].clone());
                }
                self.held.succeeded(sent, &Value::Null);
                reply(true, Value::Null)
            }
            // A recorded stop may be `abort` alone; we empty the queue before it all the same.
            "clear_queue" if converted && !self.recorded(command) => {
                reply(true, json!({"steering": [], "followUp": []}))
            }
            _ if converted || self.recorded(command) => None,
            "get_session_stats" => reply(true, json!({"sessionId":self.held.state["sessionId"]})),
            _ => reply(false, Value::Null),
        }
    }

    /// Pi says the level as `level`; Oh My Pi what is set and what it then is.
    fn level_changed(&mut self, msg: &Value) {
        let state = &mut self.held.state;
        if self.family == Family::Omp {
            let configured = &msg["configured"];
            let level = &msg["thinkingLevel"];
            let set = if configured.is_null() {
                level
            } else {
                configured
            };
            state["configuredThinkingLevel"] = set.clone();
            state["thinkingLevel"] = level.clone();
        } else {
            state["thinkingLevel"] = msg["level"].clone();
        }
        self.held.level = None;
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
            self.see(event);
        }
        if !step.events.is_empty() {
            let events = self.replay.events.entry(line).or_default();
            events.extend(step.events.clone());
        }
        if !step.writes.is_empty() && self.asked_how() {
            self.replay.asked_after.push(line);
        }
        for write in &step.writes {
            let bytes = write.bytes.strip_suffix(b"\n").expect("a line feed");
            assert!(!bytes.contains(&b'\n'), "one line");
            let sent: Value = serde_json::from_slice(bytes).expect("JSON");
            assert!(sent.is_object(), "one object: {sent}");
            next.push_back(Next::Wrote(write.id));
            // The answer of a dialog gets no response.
            if sent["type"] == "extension_ui_response" {
                self.replay.writes.push((line, sent));
                continue;
            }
            // One action of the user may write several commands: the recorded line is paired
            // with the one of its own type, else with the first.
            let recorded = self.lines.iter().find(|(at, _)| *at == line);
            let own = recorded.is_some_and(|(_, out)| out["msg"]["type"] == sent["type"]);
            if converted && (own || !self.converted.contains_key(&line)) {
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
        let asked = self.asked_at(at, &msg["id"]);
        // omp can answer one prompt twice, so its pairing is kept.
        if msg["command"] == "prompt"
            && self.family == Family::Omp
            && let Some(id) = asked
        {
            let mut msg = msg.clone();
            msg["id"] = id.as_str().into();
            return Some(msg);
        }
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
        // With a made-up opening the totals would name a conversation that was not opened.
        if self.opening.is_none() && msg["command"] == "get_session_stats" {
            msg["data"]["sessionId"] = self.asked.as_str().into();
        }
        Some(msg)
    }
}

/// The id `open` asks for: of the record of a used conversation, else the fresh one.
fn asked_id(open: &Open) -> String {
    let used = open.conversation.as_ref().is_some_and(|c| c.used);
    let record = used.then(|| crate::adapter::rpc::Record::of(open).ok().flatten());
    record
        .flatten()
        .map_or_else(|| open.fresh.clone(), |record| record.id)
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
    let generation = open.generation;
    let asked = asked_id(&open);
    let adapter = tool(family).open(open);
    let saved = adapter.save();
    let mut run = Run {
        family,
        asked,
        adapter,
        contract: Contract::default(),
        reload: play.reload,
        replay: Replay {
            events: BTreeMap::new(),
            writes: Vec::new(),
            args,
            saved,
            headless: Vec::new(),
            asked_after: Vec::new(),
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
        turn: None,
        requests: BTreeSet::new(),
        wrote_last: String::new(),
        generation,
    };
    run.step(Input::Started, spawn);

    let lines = run.lines.clone();
    let mut ended = false;
    let mut left_open = false;
    let mut before = lines[0].1["ms"].as_u64().unwrap_or(0);
    for &(at, line) in &lines[1..] {
        run.at = at;
        before = run.waited(before, line, at);
        let msg = &line["msg"];
        match line["dir"].as_str() {
            Some("in") => {
                for noise in play.noise {
                    run.step(out(noise), at);
                }
                let msg = if msg["type"] == "response" {
                    run.response(at, msg)
                } else if msg["type"] == "prompt_result" {
                    Some(run.resulted(msg))
                } else {
                    if msg["type"] == "thinking_level_changed" {
                        run.level_changed(msg);
                    }
                    Some(msg.clone())
                };
                if let Some(msg) = msg {
                    run.waiting.retain(|sent| sent["id"] != msg["id"]);
                    let bytes = msg.to_string().into_bytes();
                    if run.opened && run.headless(&bytes) {
                        run.replay.headless.push(at);
                    }
                    run.step(out(&bytes), at);
                }
            }
            // A tool that is not open is given no command.
            Some("out") if run.opened => {
                let command = run.command(msg);
                run.wrote_last = text(&msg["type"]);
                if let Some(command) = command {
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
                // This recording ends with its turn still open.
                left_open = family == Family::Omp && name == "steer_approval";
                if run.opened && !left_open {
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
    if (!ended || !run.opened || left_open)
        && let Err(broken) = run.contract.finish()
    {
        panic!("{name}@{spawn}: {broken:?}");
    }
    run.replay.saved = run.adapter.save();
    run.replay
}
