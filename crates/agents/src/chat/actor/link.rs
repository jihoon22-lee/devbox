//! What the actor holds for one connection to a host, and what goes into its next write.

use super::{NOTICE_BYTES, OPEN_WAITING, PUBLISH, Panicked, SAVE, end_host::Connection};
use crate::{
    AgentsTimelineChangedTopic,
    chat::{
        apply::{Change, Reached},
        fault::Fault,
        model::*,
        store::ChatRow,
    },
    service::AgentsService,
};
use devbox_core::log::place_only;
use devbox_harness::{
    adapter::{Adapter, Command, Event, Input, Open, OpenFailure, ProcessStep, Step, Tool, Write},
    client::{HostClient, Received},
    wire::Entry,
};
use std::{
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};
use tokio::time::{Duration, Instant};

/// The item that added text goes to.
#[derive(Default)]
pub(super) struct TextOf {
    /// Unknown until the item is stored.
    pub(super) position: Option<u64>,
    pub(super) origin: Option<u64>,
    pub(super) part: u32,
}

/// The records of before this connection are still coming.
pub(super) struct Replay {
    /// The first number the host had not given when it greeted.
    pub(super) next_seq: u64,
    /// The last write the host had then.
    pub(super) last_write: u64,
    /// The last write stored as to be sent when the connection was made.
    pub(super) sent: u64,
    /// Writes made meanwhile: stored, and sent after those that did not arrive are told.
    pub(super) held: Vec<Write>,
}

pub(super) struct Link {
    pub(super) client: HostClient,
    /// The host's pid with its start time, as read right after its `hello`.
    pub(super) host: Option<(i32, u64)>,
    pub(super) generation: u32,
    pub(super) child: bool,
    pub(super) tool: &'static dyn Tool,
    /// The tool's name in the record.
    pub(super) named: String,
    pub(super) open: Open,
    pub(super) adapter: Option<Box<dyn Adapter>>,
    pub(super) reached: Reached,
    pub(super) replay: Option<Replay>,
    /// What the next write stores, sends and does.
    pub(super) changes: Vec<Change>,
    pub(super) writes: Vec<Write>,
    pub(super) steps: Vec<ProcessStep>,
    /// The next write must not wait.
    pub(super) urgent: bool,
    pub(super) save_at: Option<Instant>,
    pub(super) wake_at: Option<Instant>,
    pub(super) open_until: Option<Instant>,
    /// The durable marker and its corresponding deadline on this connection.
    pub(super) halt: Option<(i64, Instant)>,
    pub(super) delegate_until: Option<Instant>,
    /// The tool could not open.
    pub(super) open_failed: bool,
    /// We told the tool to end.
    pub(super) ending: bool,
    /// We do that because nobody uses the conversation.
    pub(super) rests: bool,
    /// The end of the process is among the changes.
    pub(super) over: bool,
    /// This generation's preparation has its item.
    pub(super) preparing: bool,
    /// This generation was given an instruction, and what ran before it is stored.
    pub(super) instructed: bool,
    /// The writes that carry an instruction, and whether one was just confirmed.
    pub(super) instructions: HashSet<u64>,
    pub(super) parent_instruction: Option<(String, Arc<crate::delegation::send::Check>)>,
    pub(super) telling: bool,
    pub(super) instruction_written: bool,
    /// One of them was not sent for the files of the folder, which is among the changes.
    pub(super) held_back: bool,
    /// Added text that has no number yet, by item.
    pub(super) unsent: Vec<(String, String)>,
    pub(super) texts: HashMap<String, TextOf>,
    /// Numbered pieces that `LiveTexts` holds until the next write.
    pub(super) held: Vec<(u64, u32)>,
    pub(super) published: Instant,
    /// The conversation's numbers as last stored, for the notices of added text.
    pub(super) change: u64,
    pub(super) head: u64,
}

impl Link {
    pub(super) fn stored_text(&mut self, item: crate::chat::store::ItemRow) {
        let origin = crate::chat::text_resume::origin(&item);
        let text = self.texts.entry(item.key).or_default();
        text.origin = origin;
        text.position = Some(item.position);
        text.part = text.part.max(item.stored.part);
    }

    // Keep the stdout record's sequence number for the grant boundary.
    fn delegation_entry(&self, at_ms: i64, entry: Entry, body: Vec<u8>) -> Change {
        Change::Entry(Received {
            seq: self.reached.seq,
            at_ms,
            entry,
            body,
        })
    }

    /// An instruction written now reaches a tool that takes it.
    pub(super) fn takes_instructions(&self) -> bool {
        self.adapter.is_some() && !self.ending && !self.over && !self.open_failed
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        let publish = (!self.unsent.is_empty()).then(|| self.published + PUBLISH);
        let connect = self.delegate_until.filter(|_| self.replay.is_none());
        [
            self.save_at,
            self.wake_at,
            self.open_until,
            publish,
            self.halt_at(),
            connect,
        ]
        .into_iter()
        .flatten()
        .min()
    }
    /// A connection that has taken nothing yet; `chat` is as stored.
    pub(super) fn new(
        (client, host): Connection,
        chat: &ChatRow,
        generation: u32,
        child: bool,
        tool: &'static dyn Tool,
        open: Open,
    ) -> Self {
        let now = Instant::now();
        Self {
            client,
            host,
            generation,
            child,
            tool,
            named: chat.record.tool.clone(),
            open,
            adapter: None,
            reached: Reached::of(chat),
            replay: None,
            changes: Vec::new(),
            writes: Vec::new(),
            steps: Vec::new(),
            urgent: false,
            save_at: None,
            wake_at: None,
            open_until: None,
            halt: None,
            delegate_until: None,
            open_failed: false,
            ending: false,
            rests: false,
            over: false,
            preparing: false,
            instructed: chat.record.baseline.is_some(),
            instructions: HashSet::new(),
            parent_instruction: None,
            telling: false,
            instruction_written: false,
            held_back: false,
            unsent: Vec::new(),
            texts: HashMap::new(),
            held: Vec::new(),
            published: now.checked_sub(PUBLISH).unwrap_or(now),
            change: chat.change,
            head: chat.record.head,
        }
    }
}

/// The pid and the start time of `/proc/<pid>/stat`, which tells the process from a later one.
pub(super) fn process_of(pid: u32) -> Option<(i32, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let started = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
    Some((i32::try_from(pid).ok()?, started.parse().ok()?))
}

pub(super) fn add_unsent(link: &mut Link, key: String, more: String) {
    match link.unsent.iter_mut().find(|(of, _)| *of == key) {
        Some((_, text)) => text.push_str(&more),
        None => link.unsent.push((key, more)),
    }
}

impl AgentsService {
    /// Gives the adapter one input and sorts what it answers into the next write.
    pub(super) fn step(
        &self,
        id: &str,
        link: &mut Link,
        input: Input<'_>,
        at_ms: i64,
    ) -> std::result::Result<(), Panicked> {
        let Some(adapter) = &mut link.adapter else {
            return Ok(());
        };
        let unwritten = matches!(input, Input::NotWritten(_));
        let (step, wake): (Step, Option<Duration>) = {
            let _place = place_only();
            catch_unwind(AssertUnwindSafe(|| {
                self.reached(Fault::StepPanic);
                let step = adapter.step(input);
                (step, adapter.wake())
            }))
            .map_err(|_| Panicked)?
        };
        // Other adapters ask for an idle interval. Codex waits on a held thread
        // regardless of unrelated input. The actor clears wake_at before Wake.
        link.wake_at = wake_deadline(link.wake_at.filter(|_| link.named == "codex"), wake);
        // The typed terminal reason belongs to the still-open turn. Store
        // it immediately before the matching TurnEnded in this very batch.
        if let Some(signal) = step.quota {
            link.changes.push(Change::Quota { at_ms, signal });
            link.urgent = true;
        }
        let recovering = unwritten && link.replay.is_some();
        for mut event in step.events {
            if matches!(
                event,
                Event::Asked(_) | Event::AskOver { .. } | Event::Told { .. }
            ) && link.tool.delegates() != devbox_harness::delegate::DelegateWay::OwnLine
            {
                continue;
            }
            if let Event::Append { key, text } = event {
                add_unsent(link, key, text);
                continue;
            }
            if let Event::Opened { version, .. } = &mut event
                && version.is_none()
            {
                *version = self.unnamed_version(id, link.generation);
            }
            match &event {
                Event::Opened { .. } => link.open_until = None,
                Event::OpenWaits => link.open_until = Some(Instant::now() + OPEN_WAITING),
                Event::OpenFailed(why) => {
                    if matches!(
                        why,
                        OpenFailure::SignIn
                            | OpenFailure::NotReopened
                            | OpenFailure::TooOld { .. }
                            | OpenFailure::Tool { .. }
                    ) {
                        self.forget_tool(&link.named);
                    }
                    link.open_failed = true;
                    link.open_until = None;
                }
                _ => {}
            }
            // Text added before this event is written before it, or a whole body would get it
            // a second time.
            self.seal(id, link, false);
            link.changes.push(match event {
                // The adapter says the same for one the tool turned down.
                Event::SettingRefused { key, .. } if unwritten => Change::NotSet { at_ms, key },
                Event::InterruptFailed { turn } if recovering => {
                    Change::UnwrittenInterrupt { at_ms, turn }
                }
                Event::AnswerFailed { request } if recovering => {
                    Change::UnwrittenAnswer { at_ms, request }
                }
                Event::Asked(ask) => link.delegation_entry(
                    at_ms,
                    Entry::Asked {
                        call: ask.call,
                        name: ask.name,
                    },
                    ask.arguments.into_bytes(),
                ),
                Event::AskOver { call } => {
                    link.delegation_entry(at_ms, Entry::AskOver { call }, vec![])
                }
                Event::Told { call } => link.delegation_entry(at_ms, Entry::Told { call }, vec![]),
                event => Change::Event { at_ms, event },
            });
            link.urgent = true;
        }
        if !step.writes.is_empty() {
            link.writes.extend(step.writes);
            link.urgent = true;
        }
        if let Some(process) = step.process {
            link.steps.push(process);
            link.urgent = true;
        }
        Ok(())
    }

    /// Numbers the added text, holds it for readers and puts it into the next write. With
    /// `announce`, the pieces that fit into one notice.
    pub(super) fn seal(&self, id: &str, link: &mut Link, announce: bool) -> Vec<LiveText> {
        let mut notice = Vec::new();
        let mut bytes = 0;
        for (key, text) in std::mem::take(&mut link.unsent) {
            let of = link.texts.entry(key.clone()).or_default();
            of.part += 1;
            let part = of.part;
            if let Some(position) = of.position {
                let epoch = self.live.push(id, position, part, &text);
                link.held.push((position, part));
                // One left out leaves a gap in the numbers: the window reads the row again.
                if announce && bytes + text.len() <= NOTICE_BYTES {
                    bytes += text.len();
                    let stream = crate::chat::text_resume::Stream {
                        id,
                        epoch,
                        generation: link.generation,
                    };
                    notice.push(LiveText {
                        position,
                        part,
                        continuation: of
                            .origin
                            .map(|origin| stream.continuation(position, origin)),
                        text: text.clone(),
                    });
                }
            }
            link.changes.push(Change::Text { key, part, text });
        }
        notice
    }

    pub(super) fn publish(&self, id: &str, link: &mut Link) {
        let live = self.seal(id, link, true);
        link.published = Instant::now();
        // The pieces wait in the next write like all added text.
        link.save_at.get_or_insert_with(|| Instant::now() + SAVE);
        if !live.is_empty() {
            let changed = TimelineChanged {
                id: id.to_owned(),
                change: link.change,
                head: link.head,
                live,
            };
            self.hub
                .publish::<AgentsTimelineChangedTopic>(self.db.rev(), &changed);
        }
    }
}

impl AgentsService {
    /// An adapter drops an answer to a card it has already closed. Do not wait for
    /// a confirmation that cannot follow that refusal.
    pub(super) fn give_stop(&self, id: &str, link: &mut Link, command: Command) {
        let Command::Answer { request, .. } = &command else {
            return self.give(id, link, command);
        };
        let request = request.clone();
        let before = (link.writes.len(), link.changes.len());
        self.give(id, link, command);
        if before == (link.writes.len(), link.changes.len()) {
            link.changes.push(Change::Event {
                at_ms: crate::service::now_ms(),
                event: Event::AnswerFailed { request },
            });
        }
    }

    /// Gives the adapter a command within the write that stores what it answers.
    pub(super) fn give(&self, id: &str, link: &mut Link, command: Command) {
        if self
            .step(id, link, Input::Do(command), crate::service::now_ms())
            .is_err()
        {
            // The write of the conversation catches it, and nothing of it is stored.
            std::panic::resume_unwind(Box::new("an adapter step panicked"));
        }
    }
}

fn wake_deadline(first: Option<Instant>, wake: Option<Duration>) -> Option<Instant> {
    wake.map(|after| first.unwrap_or_else(|| Instant::now() + after))
}

#[test]
fn diagnostics_do_not_restart_a_held_threads_wait() {
    let first = Instant::now();
    assert_eq!(
        wake_deadline(Some(first), Some(Duration::from_secs(1))),
        Some(first)
    );
    assert_eq!(wake_deadline(Some(first), None), None);
}
