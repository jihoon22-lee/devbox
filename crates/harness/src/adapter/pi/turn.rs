//! Instructions and the turns they run in: the part of them that is Pi's own.

use super::{Session, items};
use crate::adapter::rpc::items::ToolLine;
use crate::adapter::rpc::pipe::Why;
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::rpc::{message, text};
use crate::adapter::{ChatContent, Event, Step, TurnBy, TurnEnd};
use serde::Deserialize;
use serde_json::json;

/// What Pi answers when a run it started by itself crossed our instruction. It is not the user's
/// mistake, so the instruction goes back to the queue instead of being refused.
const BUSY: [&str; 2] = [
    "Agent is already processing",
    "Cannot submit a prompt while compaction is in progress",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Accepting {
    #[serde(deserialize_with = "odd")]
    data: Disposition,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disposition {
    #[serde(deserialize_with = "odd")]
    disposition: String,
}

/// A message, as far as the opening needs it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Role,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Role {
    #[serde(deserialize_with = "odd")]
    role: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settled {
    #[serde(deserialize_with = "odd")]
    aborted: bool,
}

impl Session {
    pub(super) fn instruct(&mut self, step: &mut Step, instruction: String, content: &ChatContent) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        let command = match content {
            ChatContent::Command { name, .. } => Some(name.clone()),
            ChatContent::Text { .. } => None,
        };
        let why = Why::Prompt {
            instruction,
            command,
        };
        let fields = json!({"message": text(content)});
        self.0.pipe.ask(step, why, "prompt", fields);
    }

    /// The response of a `prompt`.
    pub(super) fn prompted(
        &mut self,
        step: &mut Step,
        instruction: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        if let Some(error) = error {
            step.events
                .push(if BUSY.iter().any(|busy| error.contains(busy)) {
                    Event::Returned { instruction }
                } else {
                    Event::Refused {
                        instruction,
                        message: message(error),
                    }
                });
        } else if line.read::<Accepting>().data.disposition == "started" {
            // Pi says this before the `agent_start` of the run.
            let talk = &mut self.0.talk;
            talk.start(step, TurnBy::User, false, Some(instruction));
        } else {
            // An extension has handled it: there is no turn.
            step.events.push(Event::Accepted {
                instruction: instruction.clone(),
            });
            step.events.push(Event::Finished { instruction });
        }
    }

    /// A line that is about turns and what is in them.
    pub(super) fn talked(&mut self, step: &mut Step, line: &Line<'_>, opening: bool) {
        let talk = &mut self.0.talk;
        if opening {
            // Only what is there to be seen: Pi has no turn of ours yet.
            let shown = match line.kind.as_str() {
                "extension_error" => true,
                "message_start" => line.read::<Messaged>().message.role == "custom",
                _ => false,
            };
            if shown {
                talk.read(step, line, items::fill);
            }
            return;
        }
        match line.kind.as_str() {
            "agent_start" => {
                if talk.turn.is_none() {
                    talk.start(step, TurnBy::Tool, false, None);
                }
            }
            "agent_settled" => self.settled(step, line),
            "tool_execution_start" => talk.begin(step, &line.read()),
            "tool_execution_update" => {
                let call: ToolLine = line.read();
                talk.grow(step, &call.tool_call_id, &call.partial_result.text);
            }
            "tool_execution_end" => {
                let call: ToolLine = line.read();
                let (id, failed) = (&call.tool_call_id, call.is_error);
                talk.done(step, id, &call.result, failed, items::fill);
            }
            "compaction_start" => talk.compaction(step, line, true),
            "compaction_end" => talk.compaction(step, line, false),
            _ => {
                talk.read(step, line, items::fill);
            }
        }
    }

    /// Pi has nothing more to do by itself: `agent_end` may be followed by a retry, a compaction
    /// or what is left in its queue.
    fn settled(&mut self, step: &mut Step, line: &Line<'_>) {
        let talk = &mut self.0.talk;
        // A quiet turn ends with the response of its command.
        if talk.turn.as_ref().is_none_or(|turn| turn.quiet) {
            return;
        }
        let how = if line.read::<Settled>().aborted {
            TurnEnd::Interrupted
        } else {
            talk.outcome()
        };
        talk.end(step, how);
        self.0
            .pipe
            .ask(step, Why::Stats, "get_session_stats", json!({}));
    }
}
