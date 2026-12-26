//! A turn or an extension command may have switched sessions. Its completion
//! releases the actor's queue, so keep it until our subsequent query answers.

use super::pipe::{After, Pipe, Why};
use crate::adapter::{Event, FailReason, Step, TurnEnd};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

const LIMIT: Duration = Duration::from_secs(10);
pub const UNKNOWN: &str = "같은 대화인지 확인할 수 없어 멈췄습니다. 대화를 다시 여세요.";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Check {
    number: u64,
    deadline: SystemTime,
    events: Vec<Event>,
    confirmed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Checks(VecDeque<Check>);

impl Pipe {
    /// The statistics include the session id in both protocols. A query from
    /// opening or a previous turn cannot acknowledge this end.
    pub fn verify_end(&mut self, step: &mut Step) {
        let number = self.ask(step, Why::Stats, "get_session_stats", serde_json::json!({}));
        if let Some(at) = step
            .events
            .iter()
            .position(|e| matches!(e, Event::TurnEnded { .. }))
        {
            self.checks.push(number, step.events.split_off(at));
        }
    }

    pub fn verify_command(&mut self, step: &mut Step, instruction: String) {
        let number = self.ask(
            step,
            Why::State {
                after: After::Change,
            },
            "get_state",
            serde_json::json!({}),
        );
        self.checks
            .push(number, vec![Event::Finished { instruction }]);
    }
}

impl Checks {
    fn push(&mut self, number: u64, events: Vec<Event>) {
        self.0.push_back(Check {
            number,
            events,
            deadline: SystemTime::now() + LIMIT,
            confirmed: false,
        });
    }

    pub fn wait(&self) -> Option<Duration> {
        Some(
            self.0
                .front()?
                .deadline
                .duration_since(SystemTime::now())
                .unwrap_or_default(),
        )
    }

    pub fn waits(&self, number: u64) -> bool {
        self.0.iter().any(|check| check.number == number)
    }

    pub fn confirm(&mut self, step: &mut Step, number: u64) {
        if let Some(check) = self.0.iter_mut().find(|check| check.number == number) {
            check.confirmed = true;
        }
        while let Some(mut ready) = self.0.pop_front_if(|c| c.confirmed) {
            step.events.append(&mut ready.events);
        }
    }

    /// A step may end A then start B, or start and end A. Only the
    /// former start follows A's check. Never capture a released start.
    pub fn follow(&mut self, step: &mut Step) {
        let Some((at, turn)) = step.events.iter().enumerate().find_map(|(at, e)| match e {
            Event::TurnStarted { turn, .. } => Some((at, turn)),
            _ => None,
        }) else {
            return;
        };
        let mut previous = None;
        for check in &mut self.0 {
            if let Some(end) = check.events.iter().find_map(|e| match e {
                Event::TurnEnded { turn, .. } => Some(turn),
                _ => None,
            }) {
                if end == turn {
                    break;
                }
                previous = Some(check);
            }
        }
        if let Some(check) = previous {
            check.events.push(step.events.remove(at));
        }
    }

    /// A failed end pauses the queue in the same transaction. If there is no
    /// turn, the caller opens a tool turn to carry the reason.
    pub fn fail(&mut self, step: &mut Step, message: &str) -> bool {
        let mut ended = false;
        for check in self.0.drain(..) {
            for event in check.events {
                match event {
                    Event::TurnEnded { turn, .. } => {
                        let end = TurnEnd::Failed {
                            reason: FailReason::Other,
                            message: message.into(),
                        };
                        step.events.push(Event::TurnEnded { turn, end });
                        ended = true;
                    }
                    Event::Finished { .. } => {}
                    other => step.events.push(other),
                }
            }
        }
        ended
    }
}
