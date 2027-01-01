//! Runs a recorded trace through the adapter, and checks every line the adapter writes against
//! the recorded schema. Line numbers are those of the file, from 1; line 0 stands for the replies
//! made up for requests the trace does not have.

mod answers;
mod schema;

pub(super) use schema::written;

use super::Codex;
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{ChatItemBody, ChatRequest, ChosenSettings, ReportedSettings};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

pub(super) const TRACES: [&str; 23] = [
    "01-protocol-errors",
    "01-startup-simple-turn",
    "03-code-mode-default-model",
    "03-end-states-noretry",
    "03-end-states-retry",
    "03-plan-and-reasoning",
    "03-second-turn-and-steer",
    "04-interrupt-approval",
    "04-interrupt-command",
    "04-interrupt-output",
    "05-approvals-command",
    "05-approvals-filechange",
    "05-server-requests",
    "06-danger-full-access-command-1-before-crash",
    "06-danger-full-access-command-2-resume",
    "06-first-rollout-kill-00-resume",
    "06-two-servers-B",
    "08-extra-checks",
    "08-settings",
    "09-tokens-and-compaction",
    "10-skills-and-mentions",
    "11-background-danger-full-access",
    "12-user-config",
];

const CUT: [&str; 2] = [
    "05-server-requests",
    "06-danger-full-access-command-1-before-crash",
];

pub(super) fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/codex/0.180.0")
        .join(name);
    std::fs::read_to_string(path).expect("a fixture")
}

#[derive(Default)]
pub(super) struct Play<'a> {
    /// The line of the reply that opens; the first one of a `thread/start` or `thread/resume`
    /// otherwise.
    pub opening: Option<usize>,
    /// `save()` and `load()` after every step.
    pub reload: bool,
    /// Fed before every line of the tool.
    pub noise: &'a [Vec<u8>],
    /// Whether the resumed conversation had an instruction; `true` when not said.
    pub used: Option<bool>,
    pub unsettled: &'a [&'a str],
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

    /// The bodies of the items, in order.
    pub fn items(&self) -> impl Iterator<Item = &ChatItemBody> {
        self.all().filter_map(|event| match event {
            Event::Item(update) => Some(&update.body),
            _ => None,
        })
    }
}

struct Run {
    adapter: Box<dyn Adapter>,
    contract: Contract,
    reload: bool,
    replay: Replay,
    /// The methods of the trace's own requests, by line.
    ahead: Vec<(usize, String)>,
    opening: usize,
    opening_reply: Value,
    at: usize,
    /// The cards of Codex's requests, by the id of the request.
    cards: BTreeMap<String, ChatRequest>,
    /// Requests of the adapter the trace has yet to reply to.
    unmatched: BTreeMap<String, VecDeque<u64>>,
}

impl Run {
    fn step(&mut self, input: Input<'_>, line: usize) {
        let mut inputs = VecDeque::new();
        let step = self.adapter.step(input.clone());
        self.settle(&input, step, line, &mut inputs);
        while let Some((input, line)) = inputs.pop_front() {
            let input = match &input {
                Ok(id) => Input::Wrote(*id),
                Err(bytes) => out(bytes),
            };
            let step = self.adapter.step(input.clone());
            self.settle(&input, step, line, &mut inputs);
        }
    }

    fn settle(
        &mut self,
        input: &Input<'_>,
        step: Step,
        line: usize,
        inputs: &mut VecDeque<(Result<u64, Vec<u8>>, usize)>,
    ) {
        if let Err(broken) = self.contract.see(input, &step) {
            panic!("line {line}: {broken:?}");
        }
        if !step.events.is_empty() {
            let events = self.replay.events.entry(line).or_default();
            events.extend(step.events.clone());
        }
        for (write, sent) in step.writes.iter().zip(written(&step)) {
            inputs.push_back((Ok(write.id), line));
            if let (Some(method), Some(id)) = (sent["method"].as_str(), sent["id"].as_u64()) {
                match self.canned(method) {
                    Some(result) => {
                        let reply = json!({"id": id, "result": result});
                        inputs.push_back((Err(reply.to_string().into_bytes()), 0));
                    }
                    None => {
                        let queue = self.unmatched.entry(method.into()).or_default();
                        queue.push_back(id);
                    }
                }
            }
            self.replay.writes.push((line, sent));
        }
        if self.reload {
            let saved = self.adapter.save();
            self.adapter = Codex.load(&saved).expect("loads");
        }
    }

    /// The reply to a request the trace has no line for.
    fn canned(&self, method: &str) -> Option<Value> {
        let until = if self.at < self.opening {
            self.opening
        } else {
            usize::MAX
        };
        let traced = self
            .ahead
            .iter()
            .any(|(line, traced)| *line > self.at && *line < until && traced == method);
        match method {
            // Always from the opening reply: the traces were opened with other rights.
            "config/read" => Some(config_of(&self.opening_reply)),
            _ if traced => None,
            "account/read" => Some(json!({"account": {}, "requiresOpenaiAuth": true})),
            "model/list" | "skills/list" => Some(json!({"data": []})),
            _ => None,
        }
    }

    fn take(&mut self, method: &str) -> Option<u64> {
        self.unmatched.get_mut(method)?.pop_front()
    }
}

/// One `user` layer that says what the opening reply echoes.
fn config_of(reply: &Value) -> Value {
    let result = &reply["result"];
    if result.is_null() {
        return json!({"layers": []});
    }
    let sandbox = &result["sandbox"];
    let mode = match sandbox["type"].as_str() {
        Some("readOnly") => "read-only",
        Some("dangerFullAccess") => "danger-full-access",
        _ => "workspace-write",
    };
    let mut config = json!({
        "approval_policy": result["approvalPolicy"],
        "approvals_reviewer": result["approvalsReviewer"],
        "sandbox_mode": mode,
    });
    if sandbox["type"] == "workspaceWrite" {
        config["sandbox_workspace_write"] = json!({
            "writable_roots": sandbox["writableRoots"],
            "network_access": sandbox["networkAccess"],
            "exclude_tmpdir_env_var": sandbox["excludeTmpdirEnvVar"],
            "exclude_slash_tmp": sandbox["excludeSlashTmp"],
        });
    }
    json!({"layers": [{"name": {"type": "user"}, "config": config}]})
}

fn out(bytes: &[u8]) -> Input<'_> {
    Input::Line {
        stream: Stream::Out,
        bytes,
    }
}

fn content(params: &Value) -> ChatContent {
    let input = params["input"].as_array().expect("input");
    let text: Vec<&str> = input.iter().filter_map(|i| i["text"].as_str()).collect();
    match input.iter().find(|i| i["type"] == "skill") {
        Some(skill) => ChatContent::Command {
            name: skill["name"].as_str().expect("a name").into(),
            args: text.join("\n"),
        },
        None => ChatContent::Text {
            text: text.join("\n"),
            images: vec![],
        },
    }
}

pub(super) fn replay(name: &str, play: &Play<'_>) -> Replay {
    let lines: Vec<Value> = fixture(&format!("{name}.jsonl"))
        .lines()
        .map(|line| serde_json::from_str(line).expect("a trace line"))
        .collect();
    let opens = |method: &Value| method == "thread/start" || method == "thread/resume";
    let request_of = |reply: &Value| {
        lines
            .iter()
            .map(|line| &line["msg"])
            .find(|msg| msg["id"] == reply["id"] && opens(&msg["method"]))
    };
    let opening = play.opening.or_else(|| {
        let reply = lines.iter().position(|line| {
            line["dir"] == "in"
                && line["msg"]["method"].is_null()
                && request_of(&line["msg"]).is_some()
        });
        reply.map(|at| at + 1)
    });
    let opening_reply = opening.map_or(Value::Null, |at| lines[at - 1]["msg"].clone());
    let request = opening.and_then(|_| request_of(&opening_reply));
    let params = request.map_or(Value::Null, |msg| msg["params"].clone());
    let resumed = request.is_some_and(|msg| msg["method"] == "thread/resume");
    let thread = opening_reply["result"]["thread"]["id"]
        .as_str()
        .or_else(|| params["threadId"].as_str())
        .unwrap_or_default()
        .to_owned();

    let open = Open {
        generation: 1,
        folder: PathBuf::from(params["cwd"].as_str().unwrap_or("/fixture/1/work")),
        conversation: resumed.then(|| Conversation {
            id: thread.clone(),
            used: play.used.unwrap_or(true),
        }),
        fresh: "f-1".into(),
        settings: ChosenSettings::default(),
        reported: ReportedSettings::default(),
        tokens: None,
        trust: FolderSettings::NotAsked,
        shown: Vec::new(),
        unsettled: play.unsettled.iter().map(|id| (*id).to_owned()).collect(),
        ignored: Vec::new(),
        client: "0.0.0".into(),
        program: String::new(),
        unsure: false,
        pi_home: None,
        from_terminal: false,
        delegate: None,
    };
    let ahead = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line["dir"] == "out")
        .filter_map(|(at, line)| Some((at + 1, line["msg"]["method"].as_str()?.to_owned())))
        .collect();
    let adapter = Codex.open(open);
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
        ahead,
        opening: opening.unwrap_or(usize::MAX),
        opening_reply,
        at: 0,
        cards: BTreeMap::new(),
        unmatched: BTreeMap::new(),
    };
    run.step(Input::Started, 0);

    // The trace's request numbers against the adapter's.
    let mut ids: BTreeMap<String, (u64, Option<String>)> = BTreeMap::new();
    // Ids made up for instructions that had none, and the item each went to.
    let mut unnamed: VecDeque<String> = VecDeque::new();
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        let at = at + 1;
        run.at = at;
        let mut msg = line["msg"].clone();
        if !msg.is_object() {
            continue;
        }
        let method = msg["method"].as_str().map(str::to_owned);
        if line["dir"] == "out" {
            if method.is_none()
                && let Some(card) = run.cards.get(&msg["id"].to_string())
                && let Some(answer) = answers::of(card, &msg["result"])
            {
                let command = Command::Answer {
                    request: card.id.clone(),
                    answer,
                };
                run.step(Input::Do(command), at);
                continue;
            }
            let (Some(method), false) = (method, msg["id"].is_null()) else {
                continue;
            };
            let params = &msg["params"];
            let command = match method.as_str() {
                "turn/interrupt" => Some(Command::Interrupt {
                    turn: params["turnId"].as_str().expect("a turn").into(),
                }),
                "thread/compact/start" => Some(Command::Compact),
                _ => None,
            };
            if let Some(command) = command {
                run.step(Input::Do(command), at);
            }
            let turn = matches!(method.as_str(), "turn/start" | "turn/steer");
            if opens(&msg["method"]) || turn && params["threadId"] != thread.as_str() {
                continue;
            }
            let mut filled = None;
            if turn {
                let id = match params["clientUserMessageId"].as_str() {
                    Some(id) => id.to_owned(),
                    None => {
                        let id = format!("line-{at}");
                        unnamed.push_back(id.clone());
                        filled = Some(id.clone());
                        id
                    }
                };
                let content = content(params);
                let command = if method == "turn/start" {
                    Command::Instruct {
                        id,
                        content,
                        settings: ChosenSettings::default(),
                        images: vec![],
                    }
                } else {
                    Command::Steer {
                        id,
                        turn: params["expectedTurnId"].as_str().expect("a turn").into(),
                        content,
                    }
                };
                run.step(Input::Do(command), at);
            }
            if let Some(id) = run.take(&method) {
                ids.insert(msg["id"].to_string(), (id, filled));
            }
            continue;
        }
        match method {
            Some(method) => {
                let item = &mut msg["params"]["item"];
                if method.starts_with("item/")
                    && item["type"] == "userMessage"
                    && item["clientId"].is_null()
                {
                    let key = item["id"].to_string();
                    let id = named.get(&key).cloned().or_else(|| unnamed.pop_front());
                    if let Some(id) = id
                        && msg["params"]["threadId"] == thread.as_str()
                    {
                        msg["params"]["item"]["clientId"] = json!(id);
                        named.insert(key, id);
                    }
                }
            }
            None => {
                let id = if Some(at) == opening {
                    let method = request.expect("the opening request")["method"].as_str();
                    run.take(method.expect("a method"))
                } else {
                    let found = ids.remove(&msg["id"].to_string());
                    if let Some((_, Some(filled))) = &found
                        && !msg["error"].is_null()
                    {
                        unnamed.retain(|id| id != filled);
                    }
                    found.map(|(id, _)| id)
                };
                let Some(id) = id else {
                    continue;
                };
                msg["id"] = json!(id);
            }
        }
        for noise in play.noise {
            run.step(out(noise), at);
        }
        run.step(out(msg.to_string().as_bytes()), at);
        if line["msg"]["method"].is_string() && !line["msg"]["id"].is_null() {
            let id = line["msg"]["id"].to_string();
            let asked = run.replay.at(at).iter().find_map(|event| match event {
                Event::Item(update) => match &update.body {
                    ChatItemBody::Request(card) => Some(card.as_ref().clone()),
                    _ => None,
                },
                _ => None,
            });
            if let Some(card) = asked {
                run.cards.insert(id, card);
            }
        }
    }
    // These stop with a turn open: the tool was killed, or the recording ends there.
    if CUT.contains(&name) {
        let ended = Input::Ended {
            code: None,
            signal: Some(9),
        };
        run.step(ended, lines.len() + 1);
    }
    if let Err(broken) = run.contract.finish() {
        panic!("{name}: {broken:?}");
    }
    run.replay.saved = run.adapter.save();
    run.replay
}
