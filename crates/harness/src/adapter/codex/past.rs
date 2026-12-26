//! Reading the threads Codex has. Listing and reading take no lock and write nothing, also while
//! another program has the thread open; resuming one would, so that is never asked for.

use super::items;
use super::open::initialize_params;
use super::wire::{self, Envelope, Initialized};
use super::{CODEX_MIN_VERSION, codex_version};
use crate::adapter::importing::{is_id, omissions, one_line};
use crate::adapter::{
    PastAsk, PastFound, PastItem, PastReader, PastRefusal, PastStep, PastTalk, ProbeInput, older,
};
use crate::model::text::short_id;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::path::PathBuf;

const THREADS: u32 = 20;
const ITEMS: u32 = 100;
const MAX_PAGES: u32 = 10;
/// Of the first instruction, for a thread without a name.
const MAX_PREVIEW: usize = 80;

/// What Codex says of a thread that it does not have, and of an ID that is none of its own.
const UNKNOWN: [&str; 4] = [
    "thread not loaded",
    "no rollout found",
    "thread not found",
    "invalid thread id",
];

/// A thread of `thread/list` and `thread/read`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: String,
    cwd: PathBuf,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    preview: Option<String>,
    /// In seconds.
    #[serde(default)]
    updated_at: Option<i64>,
}

#[derive(Deserialize)]
struct ThreadReply {
    thread: Thread,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    /// Read one by one: a thread that cannot be read hides no other.
    data: Vec<Box<RawValue>>,
    #[serde(default)]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    turn_id: String,
    item: Box<RawValue>,
    #[serde(default)]
    started_at_ms: Option<i64>,
    #[serde(default)]
    completed_at_ms: Option<i64>,
}

impl Thread {
    fn talk(self) -> PastTalk {
        let name = one_line(&self.name.unwrap_or_default());
        PastTalk {
            title: if name.is_empty() {
                short(&self.preview.unwrap_or_default())
            } else {
                name
            },
            id: self.id,
            folder: self.cwd,
            updated_ms: self.updated_at.map(|at| at.saturating_mul(1000)),
        }
    }
}

/// The first line of the first instruction. It is cut between two words: what is left of a token
/// that was cut would not be known for one and be shown.
fn short(preview: &str) -> String {
    let mut lines = preview.lines().map(one_line);
    let line = lines.find(|line| !line.is_empty()).unwrap_or_default();
    let Some((end, next)) = line.char_indices().nth(MAX_PREVIEW) else {
        return line;
    };
    let cut = &line[..end];
    if next == ' ' {
        return cut.to_owned();
    }
    cut.rsplit_once(' ')
        .map_or("", |(whole, _)| whole)
        .to_owned()
}

fn entry(raw: &RawValue) -> Option<PastItem> {
    let entry: Entry = wire::read(raw)?;
    Some(PastItem {
        turn: Some(short_id(&entry.turn_id)),
        at_ms: entry.started_at_ms.or(entry.completed_at_ms),
        body: items::past(&entry.item)?,
    })
}

enum Asked {
    Initialize,
    Threads,
    Thread,
    Items(PastTalk),
}

pub(super) struct Reading {
    ask: PastAsk,
    asked: Asked,
    /// The number of the request that waits for its reply.
    request: u64,
    pages: u32,
    unreadable: usize,
    /// The newest first, as they come.
    items: Vec<PastItem>,
}

impl Reading {
    pub(super) fn new(ask: PastAsk) -> Self {
        Self {
            ask,
            asked: Asked::Initialize,
            request: 0,
            pages: 0,
            unreadable: 0,
            items: Vec::new(),
        }
    }

    fn request(&mut self, method: &str, params: &Value, asked: Asked) -> String {
        self.request += 1;
        self.asked = asked;
        wire::request(self.request, method, params)
    }

    fn line(&mut self, line: &[u8]) -> PastStep {
        let reply = Envelope::parse(line).filter(|reply| {
            let id = reply.id.as_deref().and_then(wire::read::<u64>);
            // A request of Codex has a method, and may have a number of ours.
            reply.method.is_none() && id == Some(self.request)
        });
        let Some(reply) = reply else {
            return PastStep::Write(Vec::new());
        };
        let step = match reply.error {
            Some(error) => Err(self.refused(&error.message)),
            None => match reply.result {
                Some(result) => self.answered(&result),
                None => Err(PastRefusal::Failed),
            },
        };
        step.unwrap_or_else(|refusal| PastStep::Done(Err(refusal)))
    }

    fn refused(&self, message: &str) -> PastRefusal {
        let of_thread = matches!(self.asked, Asked::Thread | Asked::Items(_));
        if of_thread && UNKNOWN.iter().any(|words| message.contains(words)) {
            PastRefusal::NotFound
        } else {
            PastRefusal::Failed
        }
    }

    fn answered(&mut self, result: &RawValue) -> Result<PastStep, PastRefusal> {
        match std::mem::replace(&mut self.asked, Asked::Initialize) {
            Asked::Initialize => self.initialized(result),
            Asked::Threads => self.threads(result),
            Asked::Thread => self.thread(result),
            Asked::Items(talk) => self.page(talk, result),
        }
    }

    fn initialized(&mut self, result: &RawValue) -> Result<PastStep, PastRefusal> {
        let told: Initialized = wire::read(result).ok_or(PastRefusal::Failed)?;
        let version = codex_version(&told.user_agent);
        if version.is_some_and(|version| older(&version, CODEX_MIN_VERSION) == Some(true)) {
            return Err(PastRefusal::Failed);
        }
        let (method, params, asked) = match &self.ask {
            PastAsk::List { folder, cursor } => {
                let folder = folder.to_str().ok_or(PastRefusal::Failed)?;
                let mut params = json!({"cwd": folder, "limit": THREADS, "sortDirection": "desc"});
                if let Some(cursor) = cursor {
                    params["cursor"] = json!(cursor);
                }
                ("thread/list", params, Asked::Threads)
            }
            PastAsk::One { id, .. } => ("thread/read", json!({"threadId": id}), Asked::Thread),
        };
        Ok(PastStep::Write(vec![
            json!({"method": "initialized"}).to_string(),
            self.request(method, &params, asked),
        ]))
    }

    fn threads(&self, result: &RawValue) -> Result<PastStep, PastRefusal> {
        let page: Page = wire::read(result).ok_or(PastRefusal::Failed)?;
        let threads = page.data.iter().filter_map(|raw| wire::read::<Thread>(raw));
        let talks = threads.filter(|thread| is_id(&thread.id)).map(Thread::talk);
        Ok(PastStep::Check(talks.collect(), page.next_cursor))
    }

    fn thread(&mut self, result: &RawValue) -> Result<PastStep, PastRefusal> {
        let ThreadReply { thread } = wire::read(result).ok_or(PastRefusal::Failed)?;
        if !matches!(&self.ask, PastAsk::One{id,..} if *id == thread.id) {
            return Err(PastRefusal::NotFound);
        }
        Ok(PastStep::Check(vec![thread.talk()], None))
    }

    fn items(&mut self, talk: PastTalk, cursor: Option<String>) -> PastStep {
        let mut params = json!({
            "threadId": talk.id,
            "limit": ITEMS,
            "sortDirection": "desc",
            "deferImages": true,
        });
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        PastStep::Write(vec![self.request(
            "thread/items/list",
            &params,
            Asked::Items(talk),
        )])
    }

    fn page(&mut self, talk: PastTalk, result: &RawValue) -> Result<PastStep, PastRefusal> {
        let page: Page = wire::read(result).ok_or(PastRefusal::Failed)?;
        for raw in &page.data {
            match entry(raw) {
                Some(item) => self.items.push(item),
                None => self.unreadable += 1,
            }
        }
        self.pages += 1;
        if self.pages < MAX_PAGES && page.next_cursor.is_some() {
            return Ok(self.items(talk, page.next_cursor));
        }
        let mut items = std::mem::take(&mut self.items);
        items.reverse();
        omissions(&mut items, self.unreadable);
        Ok(PastStep::Done(Ok(PastFound::One {
            talk,
            items,
            cut: page.next_cursor.is_some(),
        })))
    }
}

impl PastReader for Reading {
    fn checked(&mut self, mut talks: Vec<PastTalk>, next: Option<String>) -> PastStep {
        match &self.ask {
            PastAsk::List { folder, .. } => {
                talks.retain(|talk| talk.folder == *folder);
                PastStep::Done(Ok(PastFound::List { talks, next }))
            }
            PastAsk::One { id, folder } => match talks.pop() {
                Some(talk) if talk.id == *id && talk.folder == *folder => self.items(talk, None),
                _ => PastStep::Done(Err(PastRefusal::OtherFolder)),
            },
        }
    }

    fn step(&mut self, input: ProbeInput<'_>) -> PastStep {
        match input {
            ProbeInput::Started => {
                let params = initialize_params(env!("CARGO_PKG_VERSION"));
                PastStep::Write(vec![self.request("initialize", &params, Asked::Initialize)])
            }
            ProbeInput::Line(line) => self.line(line),
            ProbeInput::Ended { .. } => PastStep::Done(Err(PastRefusal::Failed)),
            ProbeInput::Files(_) | ProbeInput::Ran { .. } => PastStep::Write(Vec::new()),
        }
    }
}
