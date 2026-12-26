//! Reading the conversations of a tool: `session/list`, and `session/load` for the one that was
//! picked, after the list has said that it is of the folder. Nothing is resumed or prompted.

use super::Part;
use super::open::{handshake, judge};
use super::retold::Retold;
use super::wire::{self, ErrorReply, Fields, Initialized, Message, SIGN_IN, SessionReply};
use crate::adapter::importing::{is_id, one_line};
use crate::adapter::{PastAsk, PastFound, PastReader, PastRefusal, PastStep, PastTalk, ProbeInput};
use crate::model::text::mend_surrogates;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::path::Path;

/// How many conversations one answer has.
const PAGE: usize = 20;
/// How many are taken of a tool that gives all at once.
const NEWEST: usize = 100;
/// The protocol's word for something that is not there.
const NOT_FOUND: i64 = -32002;

/// What `session/list` is asked for.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::adapter) enum Lists {
    /// The conversations of the folder, in the pages of the tool.
    Folder,
    /// All there are at once, of which the newest of the folder are taken.
    All,
}

/// An entry of `session/list`.
fn entry(raw: &RawValue) -> Option<PastTalk> {
    let entry: Fields = wire::read(raw)?;
    let updated: Option<String> = wire::field(&entry, "updatedAt");
    Some(PastTalk {
        id: wire::field(&entry, "sessionId")?,
        title: one_line(&wire::field::<String>(&entry, "title").unwrap_or_default()),
        folder: wire::field(&entry, "cwd").unwrap_or_default(),
        updated_ms: updated.and_then(|updated| millis(&updated)),
    })
}

/// A page of the tool. `next` is the cursor of the one after it.
fn page(result: &RawValue) -> Option<(Vec<PastTalk>, Option<String>)> {
    let fields: Fields = wire::read(result)?;
    let entries: Vec<Box<RawValue>> = wire::field(&fields, "sessions")?;
    // A tool may name one behind every page that has something, also the last.
    let next = wire::field(&fields, "nextCursor").filter(|_| !entries.is_empty());
    let entries = entries.iter().filter_map(|raw| entry(raw));
    Some((entries.collect(), next))
}

/// Where a page of ours begins: so many conversations into the page of the tool with this cursor.
#[derive(Clone, Default)]
struct Place {
    skip: usize,
    cursor: Option<String>,
}

impl Place {
    fn read(text: &str) -> Option<Self> {
        let (skip, cursor) = match text.split_once(':') {
            Some((skip, cursor)) => (skip, Some(cursor.to_owned())),
            None => (text, None),
        };
        Some(Self {
            skip: skip.parse().ok()?,
            cursor,
        })
    }

    fn text(&self) -> String {
        match &self.cursor {
            Some(cursor) => format!("{}:{cursor}", self.skip),
            None => self.skip.to_string(),
        }
    }
}

enum Asked {
    Initialize,
    List,
    Load(PastTalk, Box<Retold>),
}

pub(in crate::adapter) struct Reading {
    part: &'static dyn Part,
    ask: PastAsk,
    lists: Lists,
    asked: Asked,
    /// The number of the request that waits for its reply.
    request: u64,
    /// Of the page of the tool that is read now.
    place: Place,
    talks: Vec<PastTalk>,
}

impl Reading {
    pub fn new(part: &'static dyn Part, ask: PastAsk, lists: Lists) -> Self {
        Self {
            part,
            ask,
            lists,
            asked: Asked::Initialize,
            request: 0,
            place: Place::default(),
            talks: Vec::new(),
        }
    }

    fn started(&mut self) -> Result<PastStep, PastRefusal> {
        if let PastAsk::List {
            cursor: Some(cursor),
            ..
        } = &self.ask
        {
            self.place = Place::read(cursor).ok_or(PastRefusal::Failed)?;
        }
        let params = handshake(self.part, env!("CARGO_PKG_VERSION"));
        Ok(self.request("initialize", &params, Asked::Initialize))
    }

    fn request(&mut self, method: &str, params: &Value, asked: Asked) -> PastStep {
        self.request += 1;
        self.asked = asked;
        let lines = vec![wire::request(self.request, method, params)];
        if params.get("cwd").is_some() {
            PastStep::WriteFolder(lines)
        } else {
            PastStep::Write(lines)
        }
    }

    fn line(&mut self, line: &[u8]) -> Result<PastStep, PastRefusal> {
        let line = mend_surrogates(line);
        let result = match wire::parse(&line) {
            Some(Message::Reply { id, result }) if id == self.request => result,
            message => {
                if let Asked::Load(_, retold) = &mut self.asked {
                    retold.told(message, &line);
                }
                return Ok(PastStep::Write(Vec::new()));
            }
        };
        match (
            std::mem::replace(&mut self.asked, Asked::Initialize),
            result,
        ) {
            (Asked::Initialize, Ok(result)) => self.initialized(&result),
            (Asked::List, Ok(result)) => {
                let (mut talks, next) = page(&result).ok_or(PastRefusal::Failed)?;
                talks.retain(|talk| match &self.ask {
                    PastAsk::List { .. } => is_id(&talk.id),
                    PastAsk::One { id, .. } => talk.id == *id,
                });
                Ok(PastStep::Check(talks, next))
            }
            (Asked::Load(talk, retold), result) => self.loaded(talk, *retold, result),
            (_, Err(error)) if error.code == SIGN_IN => Err(PastRefusal::SignIn),
            (_, Err(_)) => Err(PastRefusal::Failed),
        }
    }

    fn initialized(&mut self, result: &RawValue) -> Result<PastStep, PastRefusal> {
        let told = Initialized::read(result);
        judge(self.part, &told).map_err(|_| PastRefusal::Failed)?;
        if matches!(self.ask, PastAsk::One { .. }) && !told.loads {
            return Err(PastRefusal::Failed);
        }
        self.list()
    }

    /// Asks for the page of `place`. The look for one conversation is through all folders: only
    /// so is one of another folder told from one that is not there.
    fn list(&mut self) -> Result<PastStep, PastRefusal> {
        let mut params = json!({});
        if let PastAsk::List { folder, .. } = &self.ask
            && self.lists == Lists::Folder
        {
            params["cwd"] = json!(folder.to_str().ok_or(PastRefusal::Failed)?);
        }
        if let Some(cursor) = &self.place.cursor {
            params["cursor"] = json!(cursor);
        }
        Ok(self.request("session/list", &params, Asked::List))
    }

    fn next_page(&mut self, cursor: String) -> Result<PastStep, PastRefusal> {
        self.place = Place {
            skip: 0,
            cursor: Some(cursor),
        };
        self.list()
    }

    fn listed(
        &mut self,
        entries: Vec<PastTalk>,
        next: Option<String>,
        folder: &Path,
    ) -> Result<PastStep, PastRefusal> {
        let mut talks = entries;
        talks.retain(|talk| talk.folder == folder);
        talks.sort_by_key(|talk| Reverse(talk.updated_ms));
        let next = next.filter(|_| self.lists == Lists::Folder);
        if self.lists == Lists::All {
            talks.truncate(NEWEST);
        }
        let left = talks.len().saturating_sub(self.place.skip);
        let room = PAGE - self.talks.len();
        let taken = talks.into_iter().skip(self.place.skip).take(room);
        self.talks.extend(taken);
        if left > room {
            self.place.skip += room;
            return Ok(self.told(Some(self.place.text())));
        }
        // Also with a full page: whether anything comes after it is not known otherwise.
        match next {
            Some(next) => self.next_page(next),
            None => Ok(self.told(None)),
        }
    }

    fn told(&mut self, next: Option<String>) -> PastStep {
        PastStep::Done(Ok(PastFound::List {
            talks: std::mem::take(&mut self.talks),
            next,
        }))
    }

    fn looked_up(
        &mut self,
        entries: Vec<PastTalk>,
        next: Option<String>,
        id: &str,
        folder: &Path,
    ) -> Result<PastStep, PastRefusal> {
        let Some(entry) = entries.into_iter().find(|entry| entry.id == id) else {
            return match next {
                Some(next) => self.next_page(next),
                None => Err(PastRefusal::NotFound),
            };
        };
        if entry.folder != folder {
            return Err(PastRefusal::OtherFolder);
        }
        let talk = entry;
        let folder_text = folder.to_str().ok_or(PastRefusal::Failed)?;
        let params = json!({"sessionId": id, "cwd": folder_text, "mcpServers": []});
        let retold = Box::new(Retold::new(self.part, id, folder));
        Ok(self.request("session/load", &params, Asked::Load(talk, retold)))
    }

    fn loaded(
        &self,
        talk: PastTalk,
        retold: Retold,
        result: Result<Box<RawValue>, ErrorReply>,
    ) -> Result<PastStep, PastRefusal> {
        match result {
            Ok(result) => {
                let told = SessionReply::read(&result).session_id;
                if told.is_some_and(|told| told != talk.id) {
                    return Err(PastRefusal::NotFound);
                }
            }
            // It does not have to say anything.
            Err(error) if error.empty => {}
            Err(error) if error.code == SIGN_IN => return Err(PastRefusal::SignIn),
            Err(error) if error.code == NOT_FOUND || self.part.gone(&error) => {
                return Err(PastRefusal::NotFound);
            }
            Err(_) => return Err(PastRefusal::Failed),
        }
        Ok(PastStep::Done(Ok(PastFound::One {
            talk,
            items: retold.end(),
            cut: false,
        })))
    }
}

impl PastReader for Reading {
    fn checked(&mut self, talks: Vec<PastTalk>, next: Option<String>) -> PastStep {
        let step = match self.ask.clone() {
            PastAsk::List { folder, .. } => self.listed(talks, next, &folder),
            PastAsk::One { id, folder } => self.looked_up(talks, next, &id, &folder),
        };
        step.unwrap_or_else(|refusal| PastStep::Done(Err(refusal)))
    }

    fn step(&mut self, input: ProbeInput<'_>) -> PastStep {
        let step = match input {
            ProbeInput::Started => self.started(),
            ProbeInput::Line(line) => self.line(line),
            ProbeInput::Ended { .. } => Err(PastRefusal::Failed),
            ProbeInput::Files(_) | ProbeInput::Ran { .. } => Ok(PastStep::Write(Vec::new())),
        };
        step.unwrap_or_else(|refusal| PastStep::Done(Err(refusal)))
    }
}

/// A time such as `2026-12-24T06:46:56.925Z`, or with `+09:00` for the `Z`.
fn millis(text: &str) -> Option<i64> {
    let number = |text: &str| -> Option<i64> {
        let digits = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse().ok())?
    };
    let (date, time) = text.split_once('T')?;
    let (time, east) = match time.strip_suffix('Z') {
        Some(time) => (time, 0),
        None => {
            let sign = time.rfind(['+', '-'])?;
            let (hours, minutes) = time[sign + 1..].split_once(':')?;
            let (hours, minutes) = (number(hours)?, number(minutes)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let minutes = hours * 60 + minutes;
            let west = time[sign..].starts_with('-');
            (&time[..sign], if west { -minutes } else { minutes })
        }
    };
    let mut date = date.splitn(3, '-').map(number);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut time = time.splitn(3, ':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    if fraction.is_empty() || !fraction.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let fraction = number(format!("{fraction:0<3}").get(..3)?)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1970..=9999).contains(&year)
        || !(1..=last).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    // The days since 1970, by years that begin in March: the leap day is then the last one.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days =
        year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 719_469;
    let minutes = (days * 24 + hour) * 60 + minute - east;
    Some((minutes * 60 + second) * 1000 + fraction)
}
