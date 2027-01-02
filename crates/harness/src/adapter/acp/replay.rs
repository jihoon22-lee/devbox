//! Runs a recorded trace through the common part. Line numbers are those of the file, from 1;
//! line 0 stands for the replies made up for requests the trace does not have.

use super::{Part, Session};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, FieldAnswer, SettingKey,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) struct Traced {
    pub part: &'static dyn Part,
    folder: &'static str,
}

pub(super) const OPENCODE: Traced = Traced {
    part: &OpenCode,
    folder: "opencode/2.6.3",
};
pub(super) const ANTIGRAVITY: Traced = Traced {
    part: &Antigravity,
    folder: "antigravity/1.6.3",
};

impl Traced {
    fn path(&self) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(self.folder)
    }

    /// The names of all its traces.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.path())
            .expect("fixtures")
            .filter_map(|entry| {
                let name = entry.expect("an entry").file_name().into_string().ok()?;
                name.strip_suffix(".jsonl").map(str::to_owned)
            })
            .collect();
        names.sort();
        names
    }

    pub fn lines(&self, name: &str) -> Vec<Value> {
        std::fs::read_to_string(self.path().join(format!("{name}.jsonl")))
            .expect("a fixture")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a trace line"))
            .collect()
    }
}

#[derive(Default)]
pub(super) struct Replay {
    pub events: BTreeMap<usize, Vec<Event>>,
    pub writes: Vec<Value>,
    /// The same, by the line that made the adapter write them.
    pub sent: BTreeMap<usize, Vec<Value>>,
    /// What it asked to do with the process.
    pub processes: BTreeMap<usize, ProcessStep>,
    /// What `wake()` was after the last step of a line.
    pub wakes: BTreeMap<usize, Option<Duration>>,
}

/// The lines the adapter wrote.
pub(super) fn written(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| {
            let line = write.bytes.strip_suffix(b"\n").expect("a line feed");
            assert!(!line.contains(&b'\n'), "one line");
            let line: Value = serde_json::from_slice(line).expect("JSON");
            assert_eq!(line["jsonrpc"], "2.0", "{line}");
            line
        })
        .collect()
}

fn opens(method: &Value) -> bool {
    method == "session/new" || method == "session/resume"
}

struct Run<'a> {
    lines: &'a [Value],
    part: &'static dyn Part,
    session: Session,
    contract: Contract,
    replay: Replay,
    /// Whether the trace lists the conversations before it opens one.
    lists: bool,
    /// The last `configOptions` a reply had.
    options: Value,
    /// Requests of the adapter the trace has yet to reply to.
    unmatched: BTreeMap<&'a str, VecDeque<u64>>,
    /// The id of the latest `session/prompt` it wrote.
    prompted: Option<u64>,
    /// The adapter's id of a prompt by the trace's own: their replies come in any order.
    prompts: BTreeMap<String, u64>,
    /// The key of the open turn.
    turn: Option<String>,
    /// The tool started it: an instruction is then not steered into it.
    by_tool: bool,
    /// The last list of background work.
    work: Vec<ChatWork>,
}

impl<'a> Run<'a> {
    /// One line of the trace, and the `Wrote` of everything it made the adapter write.
    fn feed(&mut self, input: Input<'_>, line: usize, methods: &[&'a str]) {
        let mut next: VecDeque<(Result<u64, Vec<u8>>, usize)> = VecDeque::new();
        let step = self.session.step(input.clone());
        self.settle(&input, step, line, &mut next, methods);
        while let Some((queued, line)) = next.pop_front() {
            let input = match &queued {
                Ok(id) => Input::Wrote(*id),
                Err(bytes) => Input::Line {
                    stream: Stream::Out,
                    bytes,
                },
            };
            let step = self.session.step(input.clone());
            self.settle(&input, step, line, &mut next, methods);
        }
    }

    fn settle(
        &mut self,
        input: &Input<'_>,
        step: Step,
        line: usize,
        next: &mut VecDeque<(Result<u64, Vec<u8>>, usize)>,
        methods: &[&'a str],
    ) {
        if let Err(broken) = self.contract.see(input, &step) {
            panic!("line {line}: {broken:?}");
        }
        for (write, sent) in step.writes.iter().zip(written(&step)) {
            next.push_back((Ok(write.id), line));
            if let (Some(method), Some(id)) = (sent["method"].as_str(), sent["id"].as_u64()) {
                if method == "session/list" && !self.lists {
                    let reply = json!({"id": id, "result": {"sessions": []}});
                    next.push_back((Err(reply.to_string().into_bytes()), 0));
                } else if method == "session/set_config_option" && !self.traced(line, &sent) {
                    let reply = json!({"id": id, "result": self.set(&sent["params"])});
                    next.push_back((Err(reply.to_string().into_bytes()), 0));
                } else if method == "session/prompt" {
                    self.prompted = Some(id);
                } else if let Some(method) = methods.iter().find(|known| **known == method) {
                    self.unmatched.entry(method).or_default().push_back(id);
                }
            }
            self.replay.sent.entry(line).or_default().push(sent.clone());
            self.replay.writes.push(sent);
        }
        for event in &step.events {
            match event {
                Event::TurnStarted { turn, by, .. } => {
                    self.turn = Some(turn.clone());
                    self.by_tool = *by == TurnBy::Tool;
                }
                Event::TurnEnded { .. } => self.turn = None,
                Event::Work(Some(work)) => self.work = work.clone(),
                _ => {}
            }
        }
        if let Some(process) = step.process {
            self.replay.processes.insert(line, process);
        }
        if !step.events.is_empty() {
            self.replay
                .events
                .entry(line)
                .or_default()
                .extend(step.events);
        }
        let saved = self.session.save();
        let loaded = Session::load(self.part, &saved).expect("loads");
        assert_eq!(loaded.wake(), self.session.wake(), "line {line}");
        self.session = loaded;
        self.replay.wakes.insert(line, self.session.wake());
    }

    /// Whether the set it wrote is the one of that line, whose reply the trace then has.
    fn traced(&self, line: usize, sent: &Value) -> bool {
        let at = line.checked_sub(1).and_then(|at| self.lines.get(at));
        at.is_some_and(|theirs| {
            let theirs = &theirs["msg"];
            theirs["method"] == sent["method"]
                && theirs["params"]["configId"] == sent["params"]["configId"]
                && theirs["params"]["value"] == sent["params"]["value"]
        })
    }

    /// The made-up reply to a set: the last seen options with that value.
    fn set(&mut self, params: &Value) -> Value {
        let options = self.options.as_array_mut().into_iter().flatten();
        for option in options.filter(|option| option["id"] == params["configId"]) {
            option["currentValue"] = params["value"].clone();
        }
        json!({"configOptions": self.options})
    }
}

/// What the trace's reply to a request chose. A card that can only be refused is refused.
fn chosen(asked: &Value, reply: &Value, card: &ChatRequest) -> ChatAnswer {
    // The card's values are the words of the options, the trace's are the tool's constants.
    let worded = |name: &str, value: String| {
        let property = &asked["params"]["requestedSchema"]["properties"][name];
        let listed = [&property["oneOf"], &property["items"]["anyOf"]];
        let mut listed = listed.into_iter().filter_map(Value::as_array).flatten();
        let title = listed
            .find(|choice| choice["const"] == value.as_str())
            .and_then(|choice| choice["title"].as_str());
        title.map_or(value, str::to_owned)
    };
    let result = &reply["result"];
    let refuse = ChatAnswer::Choice {
        choice: ChatChoice::Refuse,
    };
    if !card.complete {
        return refuse;
    }
    let option = &result["outcome"]["optionId"];
    let options = asked["params"]["options"].as_array().into_iter().flatten();
    let allows = options.into_iter().any(|known| {
        let kind = known["kind"].as_str();
        known["optionId"] == *option && kind.is_some_and(|kind| kind.starts_with("allow"))
    });
    if allows {
        return ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        };
    }
    let ChatAsk::Question { fields, .. } = &card.ask else {
        return refuse;
    };
    if result["action"] != "accept" {
        return refuse;
    }
    if fields.is_empty() {
        return ChatAnswer::Choice {
            choice: ChatChoice::Accept,
        };
    }
    let mut given: Vec<FieldAnswer> = Vec::new();
    for (name, value) in result["content"].as_object().into_iter().flatten() {
        // A field that is not on the card takes what was typed for one that is.
        let shown = fields.iter().any(|field| field.name == *name);
        let owner = name.rsplit_once('_').filter(|_| !shown);
        let name = owner.map_or(name.as_str(), |(owner, _)| owner);
        let text = |value: &Value| {
            let text = value.as_str().map(str::to_owned);
            text.unwrap_or_else(|| value.to_string())
        };
        let values: Vec<String> = match value.as_array() {
            Some(all) => all.iter().map(text).collect(),
            None => vec![text(value)],
        };
        // What was typed stays as it is.
        let values: Vec<String> = match owner {
            Some(_) => values,
            None => values.into_iter().map(|v| worded(name, v)).collect(),
        };
        match given.iter_mut().find(|answer| answer.name == name) {
            Some(answer) => answer.values.extend(values),
            None => given.push(FieldAnswer {
                name: name.into(),
                values,
            }),
        }
    }
    ChatAnswer::Fields { fields: given }
}

/// Follows the first `session/new` or `session/resume` that was answered well, else the first.
pub(super) fn replay(traced: &Traced, name: &str) -> Replay {
    replay_with(traced, name, |_| {})
}

/// [`replay`] with an `Open` that `change` has had a look at.
pub(super) fn replay_with(traced: &Traced, name: &str, change: impl FnOnce(&mut Open)) -> Replay {
    follow(traced, name, None, change)
}

/// [`replay`] of the conversation that the request of line `opening` opens.
pub(super) fn replay_from(traced: &Traced, name: &str, opening: usize) -> Replay {
    follow(traced, name, Some(opening - 1), |_| {})
}

/// [`replay_from`] of the first `last` lines.
pub(super) fn replay_to(traced: &Traced, name: &str, opening: usize, last: usize) -> Replay {
    let mut lines = traced.lines(name);
    lines.truncate(last);
    follow_lines(name, traced.part, lines, Some(opening - 1), |_| {})
}

fn follow(
    traced: &Traced,
    name: &str,
    opening: Option<usize>,
    change: impl FnOnce(&mut Open),
) -> Replay {
    follow_lines(name, traced.part, traced.lines(name), opening, change)
}

fn follow_lines(
    name: &str,
    part: &'static dyn Part,
    lines: Vec<Value>,
    opening: Option<usize>,
    change: impl FnOnce(&mut Open),
) -> Replay {
    // The trace's own requests: the line and method of each, by id.
    let requests: BTreeMap<String, (usize, &str)> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line["dir"] == "out")
        .filter_map(|(at, line)| {
            let method = line["msg"]["method"].as_str()?;
            let id = line["msg"].get("id")?;
            Some((id.to_string(), (at, method)))
        })
        .collect();
    let answered = |at: usize| {
        lines.iter().any(|line| {
            line["dir"] == "in"
                && line["msg"]["id"] == lines[at]["msg"]["id"]
                && line["msg"]["result"].is_object()
        })
    };
    let openings = || (0..lines.len()).filter(|&at| opens(&lines[at]["msg"]["method"]));
    let followed = opening
        .or_else(|| openings().find(|&at| answered(at)))
        .or_else(|| openings().next());
    let params = followed.map_or(Value::Null, |at| lines[at]["msg"]["params"].clone());
    let mut open = Open {
        generation: 1,
        folder: PathBuf::from(params["cwd"].as_str().unwrap_or("/fixture/1/work")),
        conversation: params["sessionId"].as_str().map(|id| Conversation {
            id: id.into(),
            used: true,
        }),
        client: "0.0.0".into(),
        trust: FolderSettings::NotAsked,
        ..Open::default()
    };
    change(&mut open);
    let methods: Vec<&str> = requests.values().map(|(_, method)| *method).collect();
    let mut run = Run {
        lines: &lines,
        part,
        session: Session::new(part, open),
        contract: Contract::default(),
        replay: Replay::default(),
        lists: requests
            .values()
            .any(|(at, method)| *method == "session/list" && Some(*at) < followed),
        options: Value::Null,
        unmatched: BTreeMap::new(),
        prompted: None,
        prompts: BTreeMap::new(),
        turn: None,
        by_tool: false,
        work: Vec::new(),
    };
    run.feed(Input::Started, 0, &methods);
    let followed_id = &followed.map(|at| lines[at]["msg"]["id"].clone());
    let conversation = params["sessionId"].as_str().or_else(|| {
        let replies = lines.iter().filter(|line| line["dir"] == "in");
        let mut replies = replies.filter(|line| Some(&line["msg"]["id"]) == followed_id.as_ref());
        replies.find_map(|line| line["msg"]["result"]["sessionId"].as_str())
    });
    // The cards of the tool's requests, by the request's id, with the line that asked.
    let mut cards: BTreeMap<String, (usize, ChatRequest)> = BTreeMap::new();
    let mut before = 0;
    for (at, line) in lines.iter().enumerate() {
        // Time passes between two lines.
        let now = line["ms"].as_u64().unwrap_or(before);
        let waited = Duration::from_millis(now.saturating_sub(before));
        before = now;
        if run.session.wake().is_some_and(|wake| waited > wake) {
            run.feed(Input::Wake, at + 1, &methods);
        }
        if line["dir"] != "in" {
            let msg = &line["msg"];
            if msg["method"].is_null()
                && let Some((asked, card)) = cards.get(&msg["id"].to_string())
            {
                let answer = Command::Answer {
                    request: card.id.clone(),
                    answer: chosen(&lines[*asked]["msg"], msg, card),
                };
                run.feed(Input::Do(answer), at + 1, &methods);
                continue;
            }
            let ours = msg["params"]["sessionId"].as_str() == conversation;
            let content = || ChatContent::Text {
                text: msg["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
                images: vec![],
            };
            let id = format!("line-{}", at + 1);
            let key = match msg["params"]["configId"].as_str() {
                Some("model") => Some(SettingKey::Model),
                Some("effort" | "thought_level") => Some(SettingKey::Effort),
                Some("mode") => Some(SettingKey::Permission),
                _ => None,
            };
            let command = match msg["method"].as_str() {
                Some("session/set_config_option") if ours => key.map(|key| Command::Set {
                    key,
                    value: msg["params"]["value"].as_str().map(str::to_owned),
                }),
                Some("session/prompt")
                    if ours && msg["params"]["prompt"][0]["text"] == "/compact" =>
                {
                    Some(Command::Compact)
                }
                Some("session/prompt") if ours && (run.turn.is_none() || run.by_tool) => {
                    Some(Command::Instruct {
                        id,
                        content: content(),
                        settings: Default::default(),
                        images: vec![],
                    })
                }
                // One after the end of the turn names no turn that is open.
                Some("session/prompt" | "_session/steering") if ours => Some(Command::Steer {
                    id,
                    turn: run.turn.clone().unwrap_or_default(),
                    content: content(),
                }),
                // A close of a listed subagent ends it.
                Some("session/close") if !ours => {
                    let id = msg["params"]["sessionId"].as_str();
                    let listed = run.work.iter().find(|work| Some(work.id.as_str()) == id);
                    listed.map(|work| Command::EndWork {
                        work: work.id.clone(),
                    })
                }
                Some("session/cancel" | "session/close") if ours && run.turn.is_some() => {
                    run.turn.clone().map(|turn| Command::Interrupt { turn })
                }
                // At rest it ends what outlives the turns.
                Some("session/cancel") if ours => run.work.first().map(|first| Command::EndWork {
                    work: first.id.clone(),
                }),
                _ => None,
            };
            if let Some(command) = command {
                run.feed(Input::Do(command), at + 1, &methods);
                if let Some(id) = run.prompted.take() {
                    run.prompts.insert(msg["id"].to_string(), id);
                }
            }
            continue;
        }
        let mut msg = line["msg"].clone();
        if msg == "<stdout closed>" {
            let ended = Input::Ended {
                code: Some(0),
                signal: None,
            };
            run.feed(ended, at + 1, &methods);
            continue;
        }
        if msg["method"].is_null() {
            let Some(&(asked, method)) = requests.get(&msg["id"].to_string()) else {
                continue;
            };
            // A conversation that was closed to stop it is opened again.
            let reopens = followed.is_some_and(|from| {
                let between = lines.get(from..asked).unwrap_or_default();
                between.iter().any(|line| {
                    line["msg"]["method"] == "session/close"
                        && line["msg"]["params"]["sessionId"].as_str() == conversation
                })
            });
            if opens(&lines[asked]["msg"]["method"]) && Some(asked) != followed && !reopens {
                continue;
            }
            let id = if method == "session/prompt" {
                run.prompts.remove(&msg["id"].to_string())
            } else {
                run.unmatched.get_mut(method).and_then(VecDeque::pop_front)
            };
            let Some(id) = id else {
                continue;
            };
            msg["id"] = json!(id);
            if let Some(options) = msg["result"].get("configOptions") {
                run.options = options.clone();
            }
        }
        let bytes = msg.to_string().into_bytes();
        let input = Input::Line {
            stream: Stream::Out,
            bytes: &bytes,
        };
        run.feed(input, at + 1, &methods);
        if msg["method"] == "session/request_permission" || msg["method"] == "elicitation/create" {
            for event in run.replay.events.get(&(at + 1)).into_iter().flatten() {
                if let Event::Item(item) = event
                    && let ChatItemBody::Request(card) = &item.body
                {
                    cards.insert(msg["id"].to_string(), (at, card.as_ref().clone()));
                }
            }
        }
    }
    if let Err(broken) = run.contract.finish() {
        panic!("{name}: {broken:?}");
    }
    run.replay
}
