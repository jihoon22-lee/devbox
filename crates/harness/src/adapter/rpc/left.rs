//! The tool has gone to another conversation, as a command of an extension can make it. What
//! would be said to it now would be kept in a conversation we do not know, so it is ended.

use super::dialogs::Dialogs;
use super::talk::Talk;
use crate::adapter::{Command, Event, FailReason, ProcessStep, Step, TurnBy, TurnEnd};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const MOVED: &str = "도구가 다른 대화로 넘어가서 멈췄습니다.";
/// How long the tool has to end by itself.
const ENDING: Duration = Duration::from_secs(10);

/// The tool went to another conversation and was asked to end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Left {
    #[default]
    Ending,
    /// It was asked to be killed too.
    Stopped,
}

impl Left {
    /// Closes everything that is open and asks for the end of the tool. No `Close` comes, so
    /// whatever stayed open would be taken for a sudden end.
    pub fn leave(
        step: &mut Step,
        talk: &mut Talk,
        dialogs: &mut Dialogs,
        checks: &mut super::check::Checks,
        message: &str,
    ) -> Left {
        if checks.fail(step, message) && talk.turn.is_none() {
            dialogs.close_all(step);
            step.process = Some(ProcessStep::Terminate);
            return Left::Ending;
        }
        if talk.turn.is_none() {
            // Only a turn has a place to say why.
            talk.start(step, TurnBy::Tool, false, None);
        }
        dialogs.close_all(step);
        talk.unconfirmed(step, u64::MAX);
        // What left the queue before is in a conversation, as at the end of any turn.
        for instruction in talk.handed.gone() {
            step.events.push(Event::Accepted { instruction });
        }
        let rest = if talk.handed.stale() {
            talk.handed.rest()
        } else {
            talk.handed.gone_unheard()
        };
        talk.unsure(step, rest);
        let end = TurnEnd::Failed {
            reason: FailReason::Other,
            message: message.into(),
        };
        // One that stood in its queue may still run, so it stays unconfirmed.
        talk.end(step, end);
        step.process = Some(ProcessStep::Terminate);
        Left::Ending
    }

    pub fn wait(self) -> Option<Duration> {
        (self == Left::Ending).then_some(ENDING)
    }

    pub fn woke(&mut self, step: &mut Step) {
        if std::mem::replace(self, Left::Stopped) == Left::Ending {
            step.process = Some(ProcessStep::Kill);
        }
    }

    /// The answer to a command that is not taken any more. Nothing is written.
    pub fn refuse(step: &mut Step, command: Command) {
        let event = match command {
            Command::Instruct { id, .. } | Command::Steer { id, .. } => {
                Event::Returned { instruction: id }
            }
            Command::Set { key, .. } => Event::SettingRefused {
                key,
                message: String::new(),
            },
            Command::Compact => Event::CompactFailed {
                message: String::new(),
            },
            Command::Interrupt { turn } => Event::InterruptFailed { turn },
            Command::Tell { .. } | Command::Answer { .. } | Command::EndWork { .. } => return,
        };
        step.events.push(event);
    }
}
