//! What comes back: the lines of Codex, the replies to our requests and the writes that did not
//! arrive.

use super::settings::Asked;
use super::wire::{self, Envelope};
use super::{Pending, Phase, Session, message, open};
use crate::adapter::{Event, OpenFailure, Step};

impl Session {
    pub(super) fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.0.phase == Phase::Failed {
            return;
        }
        let Some(line) = Envelope::parse(bytes) else {
            // It may have been a change that nobody saw.
            let said = bytes.iter().any(|byte| !byte.is_ascii_whitespace());
            if said && self.0.phase == Phase::Opened && !self.0.closing {
                step.quota = Some(crate::adapter::QuotaSignal::Clear);
                self.distrust(step);
            }
            return;
        };
        match line.method.as_deref() {
            Some("account/rateLimits/updated") => {
                let window = if line.id.is_none() && line.result.is_none() && line.error.is_none() {
                    self.quota(line.params.as_deref())
                } else {
                    None
                };
                step.quota = Some(window.unwrap_or(crate::adapter::QuotaSignal::Clear));
            }
            Some("account/updated" | "account/login/completed") => {
                step.quota = Some(crate::adapter::QuotaSignal::Clear);
            }
            _ => {}
        }
        match (line.method, line.id) {
            (Some(method), Some(id)) => {
                self.server_request(step, &id, &method, line.params.as_deref());
            }
            (Some(method), None) => {
                if let Some(params) = line.params {
                    self.notification(step, &method, &params);
                }
            }
            (None, Some(id)) => {
                let id = wire::read(&id);
                let pending = id.and_then(|id| self.0.pending.remove(&id));
                if let (None, Some(id)) = (&pending, id) {
                    self.unasked_reply(step, id);
                }
                if let Some(pending) = pending {
                    let reply = match (line.error, line.result) {
                        (Some(error), _) => Err(error.message),
                        (None, Some(result)) => Ok(result),
                        // A turn or steer is settled by its `userMessage` instead, and an
                        // interrupt or compaction says nothing that is waited for.
                        (None, None)
                            if matches!(
                                pending,
                                Pending::Turn { .. }
                                    | Pending::Steer { .. }
                                    | Pending::Interrupt { .. }
                                    | Pending::Compact
                            ) =>
                        {
                            // What it was to change may or may not hold.
                            if matches!(pending, Pending::Turn { .. }) {
                                self.forget_settings();
                            }
                            return;
                        }
                        (None, None) => Err(open::UNREADABLE.to_owned()),
                    };
                    self.reply(step, pending, reply);
                }
            }
            (None, None) => {}
        }
    }

    fn reply(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Box<serde_json::value::RawValue>, String>,
    ) {
        match pending {
            Pending::Turn {
                instruction,
                model,
                effort,
                rights,
                disowned,
            } => match reply {
                Ok(result) if wire::read::<wire::TurnNotice>(&result).is_some() => {
                    let asked = Asked {
                        model,
                        effort,
                        rights,
                    };
                    self.taken(asked, disowned);
                }
                Ok(_) => self.forget_settings(),
                Err(error) => {
                    if rights.is_some() {
                        self.0.rights = None;
                    }
                    self.refused(step, instruction, &error);
                }
            },
            Pending::Steer { instruction } => {
                if let Err(error) = reply {
                    self.refused(step, instruction, &error);
                }
            }
            Pending::Skills => {
                if let Ok(result) = reply {
                    self.skills(step, &result);
                }
            }
            Pending::Interrupt { turn } => {
                if reply.is_err() {
                    step.events.push(Event::InterruptFailed { turn });
                }
            }
            Pending::Compact => {
                if let Err(error) = reply {
                    self.compact_failed(step, &error);
                }
            }
            Pending::Terminals(listing) => self.work_listed(step, listing, reply),
            Pending::Terminate { item, work } => self.terminated(step, item, work, reply),
            Pending::History { page, small, .. } => {
                if let Ok(result) = reply {
                    self.history(step, page, small, &result);
                }
            }
            Pending::Read => {
                if let Ok(result) = reply {
                    self.read_back(step, &result);
                }
            }
            Pending::Newest => {
                if let Ok(result) = reply {
                    self.newest(&result);
                }
            }
            Pending::LastTurn(gap) => {
                if let Ok(result) = reply {
                    self.last_turn(step, gap, &result);
                }
            }
            Pending::Items(reading) => self.turn_read(step, reading, reply.ok().as_deref()),
            Pending::Thread if reply.is_err() && self.0.open.conversation.is_some() => {
                self.resume_failed(step, &reply.err().unwrap_or_default());
            }
            opening => match reply {
                Ok(result) => self.opening(step, opening, &result),
                Err(error) => self.fail(
                    step,
                    OpenFailure::Tool {
                        message: message(&error),
                    },
                ),
            },
        }
    }

    pub(super) fn not_written(&mut self, step: &mut Step, id: u64) {
        let before = step.events.len();
        self.0.writes.not_written(id, step);
        let failed: Vec<String> = step.events[before..]
            .iter()
            .filter_map(|event| match event {
                Event::AnswerFailed { request } => Some(request.clone()),
                _ => None,
            })
            .collect();
        for event in &step.events[before..] {
            if let Event::Returned { instruction } = event {
                self.0.awaiting.remove(instruction);
                self.0.unechoed.remove(instruction);
                self.0.pending.retain(|_, pending| {
                    !matches!(pending, Pending::Turn { instruction: id, .. }
                        | Pending::Steer { instruction: id } if id == instruction)
                });
            }
        }
        let lost: Vec<Event> = step.events[before..].to_vec();
        for event in lost {
            match event {
                Event::InterruptFailed { turn } => self.0.pending.retain(|_, pending| {
                    !matches!(pending, Pending::Interrupt { turn: asked } if *asked == turn)
                }),
                Event::CompactFailed { .. } => self.0.compacts = self.0.compacts.saturating_sub(1),
                _ => {}
            }
        }
        for request in failed {
            self.answer_failed(step, &request);
        }
    }
}
