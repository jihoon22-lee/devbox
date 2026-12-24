//! Runs a recorded trace through the adapter and checks the shape of every line the adapter
//! writes. Line numbers are those of the file, from 1. Line 0 stands for what follows from a
//! made up answer to a question the trace does not have; a made up empty answer stays on the line
//! that asked.

mod answers;

use super::Claude;
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{ChosenSettings, ReportedSettings, SettingKey};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

pub(super) fn traces_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/claude/2.1.357")
}

pub(super) fn trace(name: &str) -> Vec<Value> {
    let path = traces_folder().join(format!("{name}.jsonl"));
    let text = std::fs::read_to_string(path).expect("a trace");
    text.lines()
        .map(|line| serde_json::from_str(line).expect("a trace line"))
        .collect()
}

const DIRECTIVES: [&str; 5] = [
    "interrupt",
    "set_model",
    "set_permission_mode",
    "apply_flag_settings",
    "stop_task",
];

fn asks_in_plan(request: &Value) -> bool {
    !request["settings"]["useAutoModeDuringPlan"].is_null()
}

/// A message that makes the tool do something. The one that makes plan mode ask is a question of
/// the opening.
fn directs(request: &Value) -> bool {
    let subtype = request["subtype"].as_str().unwrap_or_default();
    DIRECTIVES.contains(&subtype) && !asks_in_plan(request)
}

/// The lines the adapter wrote, each of a known shape.
pub(super) fn written(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| {
            let line = write.bytes.strip_suffix(b"\n").expect("a line feed");
            assert!(!line.contains(&b'\n'), "one line");
            let line: Value = serde_json::from_slice(line).expect("JSON");
            check_shape(&line);
            line
        })
        .collect()
}

fn keys(value: &Value) -> Vec<&str> {
    let object = value.as_object().expect("an object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn check_shape(line: &Value) {
    match line["type"].as_str() {
        Some("user") => assert_eq!(
            keys(line),
            [
                "message",
                "parent_tool_use_id",
                "priority",
                "session_id",
                "type",
                "uuid"
            ]
        ),
        Some("control_request") => {
            assert_eq!(keys(line), ["request", "request_id", "type"]);
            let request = &line["request"];
            let fields: &[&str] = match request["subtype"].as_str() {
                Some("initialize") => &["hooks", "subtype"],
                Some("get_settings") => &["subtype"],
                Some("get_context_usage") => &["detail", "subtype"],
                Some("interrupt") => &["cancel_queued", "subtype"],
                Some("apply_flag_settings") => &["settings", "subtype"],
                Some("set_model") => &["model", "subtype"],
                Some("set_permission_mode") => &["mode", "subtype"],
                other => panic!("no shape for {other:?}"),
            };
            assert_eq!(keys(request), fields, "{line}");
        }
        Some("control_response") => answers::check_shape(line),
        other => panic!("no shape for {other:?}"),
    }
}

#[derive(Default)]
pub(super) struct Play<'a> {
    /// `save()` and `load()` after every step.
    pub reload: bool,
    /// Fed before every line of the tool.
    pub noise: &'a [Vec<u8>],
}

pub(super) struct Replay {
    pub events: BTreeMap<usize, Vec<Event>>,
    /// By the line that made the adapter write.
    pub writes: Vec<(usize, Value)>,
    pub saved: Saved,
}

impl Replay {
    pub fn at(&self, line: usize) -> &[Event] {
        self.events.get(&line).map_or(&[], Vec::as_slice)
    }

    pub fn all(&self) -> impl Iterator<Item = &Event> {
        self.events.values().flatten()
    }
}

enum Fed {
    Wrote(u64),
    Line(Vec<u8>),
}

struct Run {
    adapter: Box<dyn Adapter>,
    contract: Contract,
    reload: bool,
    replay: Replay,
    /// The lines of this run with their numbers.
    lines: Vec<(usize, Value)>,
    /// Where `lines` is.
    at: usize,
    /// The trace's request ids that have one of the adapter's.
    claimed: BTreeMap<String, String>,
    session: String,
    /// The last `initialize` answer the trace gave.
    initialized: Option<Value>,
    last_model: Option<String>,
    effort: Option<String>,
    failed: bool,
    opened: bool,
    /// The `Set` that has not finished.
    set: Option<(SettingKey, Option<String>)>,
    turn: bool,
    /// The adapter asked for `Terminate`.
    leaving: bool,
    /// Instructions not done yet, and whether each was accepted.
    unfinished: Vec<(String, bool)>,
    /// The requests that belong to no turn.
    turnless: Vec<String>,
}

impl Run {
    fn step(&mut self, input: Input<'_>, line: usize) {
        let mut queue = VecDeque::new();
        let set = matches!(input, Input::Do(Command::Set { .. }));
        let step = self.adapter.step(input.clone());
        self.settle(&input, step, line, set, &mut queue);
        while let Some((fed, line)) = queue.pop_front() {
            let input = match &fed {
                Fed::Wrote(id) => Input::Wrote(*id),
                Fed::Line(bytes) => out(bytes),
            };
            let step = self.adapter.step(input.clone());
            self.settle(&input, step, line, false, &mut queue);
        }
    }

    fn settle(
        &mut self,
        input: &Input<'_>,
        step: Step,
        line: usize,
        set: bool,
        queue: &mut VecDeque<(Fed, usize)>,
    ) {
        if let Err(broken) = self.contract.see(input, &step) {
            panic!("line {line}: {broken:?}");
        }
        for event in &step.events {
            self.note(event);
        }
        // Only a tool that left and was asked to end is waited for.
        self.leaving |= step.process == Some(ProcessStep::Terminate);
        self.leaving &= !matches!(input, Input::Wake | Input::Ended { .. });
        let wake = self.leaving.then(|| std::time::Duration::from_secs(10));
        assert_eq!(self.adapter.wake(), wake, "line {line}");
        if !step.events.is_empty() {
            let events = self.replay.events.entry(line).or_default();
            events.extend(step.events.clone());
        }
        for (write, sent) in step.writes.iter().zip(written(&step)) {
            queue.push_back((Fed::Wrote(write.id), line));
            if sent["type"] == "control_request" {
                self.answer(&sent, line, set, queue);
            }
            self.replay.writes.push((line, sent));
        }
        if self.reload {
            let saved = self.adapter.save();
            self.adapter = Claude.load(&saved).expect("loads");
        }
    }

    fn note(&mut self, event: &Event) {
        match event {
            Event::Opened { .. } => self.opened = true,
            Event::OpenFailed(_) => self.failed = true,
            Event::Reported(said) => {
                if (self.set.as_ref())
                    .is_some_and(|(key, value)| said.settles(*key, value.as_deref()))
                {
                    self.set = None;
                }
            }
            Event::SettingRefused { .. } => self.set = None,
            Event::TurnStarted { .. } => {
                self.turn = true;
                if let Some(at) = self.unfinished.iter().position(|(_, accepted)| *accepted) {
                    self.unfinished.remove(at);
                }
            }
            Event::TurnEnded { .. } => self.turn = false,
            Event::Item(update) if update.turn.is_none() => {
                self.turnless.push(update.key.clone());
            }
            Event::Accepted { instruction } => {
                for (id, accepted) in &mut self.unfinished {
                    *accepted |= id == instruction;
                }
            }
            Event::Returned { instruction }
            | Event::Finished { instruction }
            | Event::Refused { instruction, .. } => {
                self.unfinished.retain(|(id, _)| id != instruction);
            }
            _ => {}
        }
    }

    /// Takes the answer of the trace for a request, or makes one up.
    fn answer(&mut self, sent: &Value, line: usize, set: bool, queue: &mut VecDeque<(Fed, usize)>) {
        let request = &sent["request"];
        let subtype = request["subtype"].as_str().expect("a subtype");
        if let Some(effort) = request["settings"].get("effortLevel") {
            self.effort = effort.as_str().map(str::to_owned);
        }
        let id = sent["request_id"].as_str().expect("an id");
        let traced = !(set && subtype == "get_settings") && self.claim(request, id);
        // The traces were recorded without the mode an opening sets, so that is answered here.
        let opening_mode = subtype == "set_permission_mode" && !self.opened;
        if traced || directs(request) && !opening_mode {
            return;
        }
        let (body, at) = match subtype {
            "initialize" => (self.initialize(), 0),
            "get_settings" => (self.settings(), 0),
            "get_context_usage" => (json!({"totalTokens": 1000, "maxTokens": 400000}), 0),
            "set_permission_mode" => (json!({"mode": request["mode"]}), line),
            _ => (json!({}), line),
        };
        let answer = json!({"type": "control_response",
            "response": {"subtype": "success", "request_id": id, "response": body}});
        queue.push_back((Fed::Line(answer.to_string().into_bytes()), at));
        // As the real tool does after the second `initialize`: the first line with the id.
        if subtype == "initialize" && !id.ends_with("-r1") && !self.opened {
            let line = json!({"type": "system", "subtype": "background_tasks_changed",
                "tasks": [], "session_id": self.session});
            queue.push_back((Fed::Line(line.to_string().into_bytes()), at));
        }
    }

    fn claim(&mut self, request: &Value, id: &str) -> bool {
        for (_, line) in &self.lines[self.at..] {
            let msg = &line["msg"];
            if line["dir"] != "out" {
                continue;
            }
            if msg["type"] == "user" {
                return false;
            }
            let theirs = &msg["request"];
            if msg["type"] != "control_request" {
                continue;
            }
            let trace_id = msg["request_id"].as_str().expect("an id");
            if theirs["subtype"] == request["subtype"]
                && asks_in_plan(theirs) == asks_in_plan(request)
                && !self.claimed.contains_key(trace_id)
            {
                self.claimed.insert(trace_id.into(), id.into());
                return true;
            }
            if directs(theirs) && theirs["subtype"] != request["subtype"] {
                return false;
            }
        }
        false
    }

    fn first_init(&self, field: &str) -> Option<&str> {
        let mut inits = self.lines.iter().map(|(_, line)| &line["msg"]);
        inits
            .find(|msg| msg["type"] == "system" && msg["subtype"] == "init")?
            .get(field)?
            .as_str()
    }

    fn initialize(&self) -> Value {
        let mut body = self.initialized.clone().unwrap_or_else(|| {
            let mode = self.first_init("permissionMode").unwrap_or("default");
            json!({
                "claude_code_version": "2.1.357",
                "current_permission_mode": mode,
                "models": [
                    {"value": "default", "resolvedModel": "claude-opus-5-6"},
                    {"value": "opus", "resolvedModel": "claude-opus-5-6"},
                ],
                "commands": [{"name": "compact"}, {"name": "clear"}],
                "account": {"tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY",
                    "apiProvider": "firstParty"},
            })
        });
        body["session_state"] = json!("idle");
        body["work_in_flight"] = json!({"session_cron_list": []});
        body
    }

    fn settings(&self) -> Value {
        let model = self.last_model.as_deref();
        let model = model.or_else(|| self.first_init("model"));
        let effort = self.effort.as_deref().unwrap_or("medium");
        json!({
            "applied": {"model": model.unwrap_or("claude-opus-5-6"), "effort": effort},
            "effective": {},
            "sources": [],
        })
    }

    /// An `in` line of the trace.
    fn told(&mut self, at: usize, mut msg: Value) {
        if msg["type"] == "control_response" {
            let id = msg["response"]["request_id"].as_str().unwrap_or_default();
            let Some(ours) = self.claimed.get(id) else {
                return;
            };
            let ours = ours.clone();
            msg["response"]["request_id"] = json!(ours);
            let body = &msg["response"]["response"];
            if body.get("claude_code_version").is_some() {
                self.initialized = Some(body.clone());
            }
            if let Some(model) = body["model"].as_str() {
                self.last_model = Some(model.into());
            }
        }
        self.step(out(msg.to_string().as_bytes()), at);
    }

    /// An `out` line of the trace: what the user did.
    fn done(&mut self, at: usize, msg: &Value) {
        if self.failed {
            return;
        }
        if msg["type"] == "control_response" {
            if let Some(command) = answers::command(&msg["response"], &self.turnless) {
                self.step(Input::Do(command), at);
            }
            return;
        }
        if msg["type"] == "user" {
            let content = &msg["message"]["content"];
            let text = content.as_str().map(str::to_owned).unwrap_or_else(|| {
                let parts = content.as_array().expect("content");
                let texts = parts.iter().filter_map(|part| part["text"].as_str());
                texts.collect::<Vec<_>>().join("\n")
            });
            if text.starts_with("/compact") {
                return;
            }
            let content = match text.strip_prefix('/') {
                Some(command) => {
                    let (name, args) = command.split_once(' ').unwrap_or((command, ""));
                    ChatContent::Command {
                        name: name.into(),
                        args: args.into(),
                    }
                }
                None => ChatContent::Text { text },
            };
            let id = msg["uuid"].as_str().map(str::to_owned);
            let id = id.unwrap_or_else(|| format!("line-{at}"));
            let steer = self.turn || !self.unfinished.is_empty();
            self.unfinished.push((id.clone(), false));
            let command = if steer {
                Command::Steer {
                    id,
                    turn: "t".into(),
                    content,
                }
            } else {
                Command::Instruct {
                    id,
                    content,
                    settings: ChosenSettings::default(),
                }
            };
            self.step(Input::Do(command), at);
            return;
        }
        let request = &msg["request"];
        if !directs(request) || self.set.is_some() {
            return;
        }
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let (key, value) = match request["subtype"].as_str() {
            Some("set_model") => match text(&request["model"]) {
                Some(model) if model != "default" => (SettingKey::Model, Some(model)),
                _ => return,
            },
            Some("set_permission_mode") => (SettingKey::Permission, text(&request["mode"])),
            Some("apply_flag_settings") => (
                SettingKey::Effort,
                text(&request["settings"]["effortLevel"]),
            ),
            _ => return,
        };
        self.set = Some((key, value.clone()));
        self.step(Input::Do(Command::Set { key, value }), at);
    }
}

pub(super) fn out(bytes: &[u8]) -> Input<'_> {
    Input::Line {
        stream: Stream::Out,
        bytes,
    }
}

/// The value of an argument, written `--name value` or `--name=value`.
fn argument(args: &[String], name: &str) -> Option<String> {
    args.iter().enumerate().find_map(|(at, word)| {
        if word == name {
            return args.get(at + 1).cloned();
        }
        Some(word.strip_prefix(name)?.strip_prefix('=')?.to_owned())
    })
}

fn open_of(args: &[String], lines: &[(usize, Value)]) -> Open {
    let resume = argument(args, "--resume");
    let fresh = argument(args, "--session-id").unwrap_or_else(|| {
        let mut ids = lines
            .iter()
            .filter_map(|(_, line)| line["msg"]["session_id"].as_str());
        ids.find(|id| !id.is_empty()).unwrap_or("f-1").to_owned()
    });
    let bypass = args.iter().any(|a| a == "--dangerously-skip-permissions");
    Open {
        generation: 1,
        folder: PathBuf::from("/fixture/work"),
        conversation: resume.map(|id| Conversation { id, used: true }),
        fresh,
        settings: ChosenSettings {
            model: argument(args, "--model"),
            effort: argument(args, "--effort"),
            permission: argument(args, "--permission-mode")
                .or_else(|| bypass.then(|| "bypassPermissions".into())),
        },
        reported: ReportedSettings::default(),
        tokens: None,
        trust: FolderSettings::NotAsked,
        shown: Vec::new(),
        unsettled: Vec::new(),
        client: "0.0.0".into(),
    }
}

/// `run` is the `proc` of the run; the first one otherwise.
pub(super) fn replay(name: &str, run: Option<&str>, play: &Play<'_>) -> Replay {
    let numbered = trace(name)
        .into_iter()
        .enumerate()
        .map(|(at, line)| (at + 1, line));
    let numbered: Vec<(usize, Value)> = numbered.collect();
    let spawn = |line: &Value| line["msg"]["spawn"]["args"].clone();
    let started = numbered
        .iter()
        .find(|(_, line)| !spawn(line).is_null() && run.is_none_or(|run| line["proc"] == run))
        .expect("the run");
    let proc = started.1["proc"].clone();
    let args: Vec<String> = serde_json::from_value(spawn(&started.1)).expect("the arguments");
    let lines: Vec<(usize, Value)> = numbered
        .into_iter()
        .filter(|(_, line)| line["proc"] == proc)
        .collect();

    let open = open_of(&args, &lines);
    let session = match &open.conversation {
        Some(conversation) => conversation.id.clone(),
        None => open.fresh.clone(),
    };
    let adapter = Claude.open(open);
    let saved = adapter.save();
    let mut run = Run {
        adapter,
        contract: Contract::default(),
        reload: play.reload,
        replay: Replay {
            events: BTreeMap::new(),
            writes: Vec::new(),
            saved,
        },
        lines,
        at: 0,
        claimed: BTreeMap::new(),
        session,
        initialized: None,
        last_model: None,
        effort: None,
        failed: false,
        opened: false,
        set: None,
        turn: false,
        leaving: false,
        unfinished: Vec::new(),
        turnless: Vec::new(),
    };
    run.step(Input::Started, 0);
    for index in 0..run.lines.len() {
        run.at = index;
        let (at, line) = run.lines[index].clone();
        let msg = &line["msg"];
        match line["dir"].as_str() {
            Some("out") => run.done(at, msg),
            Some("in") => {
                for noise in play.noise {
                    run.step(out(noise), at);
                }
                run.told(at, msg.clone());
            }
            _ => {
                let Some(code) = msg["exit"].as_i64() else {
                    continue;
                };
                for text in msg["stderr"].as_str().into_iter().flat_map(str::lines) {
                    let input = Input::Line {
                        stream: Stream::Err,
                        bytes: text.as_bytes(),
                    };
                    run.step(input, at);
                }
                let code = i32::try_from(code).expect("a code");
                let ended = Input::Ended {
                    code: (code >= 0).then_some(code),
                    signal: (code < 0).then_some(-code),
                };
                run.step(ended, at);
                break;
            }
        }
    }
    if let Err(broken) = run.contract.finish() {
        panic!("{name} {proc}: {broken:?}");
    }
    run.replay.saved = run.adapter.save();
    run.replay
}
