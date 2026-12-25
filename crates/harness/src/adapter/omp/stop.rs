//! Stopping a turn. omp takes back its own dialogs and runs nothing more of the turn, so one
//! command says it all: a dialog we cancelled first could be read by its extension as an answer.

use super::{Session, State};
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::{Event, Step, TurnEnd};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Returning {
    #[serde(deserialize_with = "odd")]
    data: GivenBack,
}

/// What `abort_and_restore_queue` took out of omp's queue: each `{"text": …}` or the text alone.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GivenBack {
    #[serde(deserialize_with = "odd")]
    steering: Vec<Value>,
    #[serde(deserialize_with = "odd")]
    follow_up: Vec<Value>,
}

fn texts(queued: Vec<Value>) -> Vec<String> {
    let text = |one: &Value| {
        one.as_str()
            .or_else(|| one["text"].as_str())
            .map(Into::into)
    };
    queued.iter().filter_map(text).collect()
}

fn stopping(talk: &Talk) -> bool {
    talk.turn.as_ref().is_some_and(|turn| turn.stopping)
}

/// How a turn without an instruction of its own ends at `agent_end`.
pub(super) fn yielded(talk: &Talk) -> TurnEnd {
    // A stop can cross the start of a run of omp's own and kill that one.
    if stopping(talk) || talk.cut {
        TurnEnd::Interrupted
    } else {
        talk.outcome()
    }
}

/// How a turn ends that its `prompt_result` says failed: a stop can show as a failure.
pub(super) fn unless_stopped(talk: &Talk, failed: TurnEnd) -> TurnEnd {
    if stopping(talk) {
        TurnEnd::Interrupted
    } else {
        failed
    }
}

impl Session {
    pub(super) fn interrupt(&mut self, step: &mut Step, turn: String) {
        let open = self.0.talk.turn.as_mut();
        // Nothing stops a compaction we asked for.
        let Some(open) = open.filter(|open| open.id == turn && !open.quiet) else {
            step.events.push(Event::InterruptFailed { turn });
            return;
        };
        open.stopping = true;
        let why = Why::Stop { turn };
        self.0
            .pipe
            .ask(step, why, "abort_and_restore_queue", json!({}));
    }

    /// The stop of `turn` has reached omp: a dialog that comes from now on is not asked.
    pub(super) fn abort_written(&mut self, turn: &str) {
        let open = self.0.talk.turn.as_mut().filter(|open| open.id == turn);
        if let Some(open) = open.filter(|open| open.stopping) {
            open.abort_written = true;
        }
    }

    /// The stop of `turn` did not happen.
    pub(super) fn go_on(&mut self, turn: &str) {
        if let Some(open) = self.0.talk.turn.as_mut().filter(|open| open.id == turn) {
            open.stopping = false;
            open.abort_written = false;
        }
    }

    /// The response of `abort_and_restore_queue`. What it gives back can come after the turn
    /// has ended.
    pub(super) fn stopped(
        &mut self,
        step: &mut Step,
        turn: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        let State {
            talk, runs, pipe, ..
        } = &mut self.0;
        if error.is_some() {
            if talk.turn.as_ref().is_some_and(|open| open.id == turn) {
                self.go_on(&turn);
                step.events.push(Event::InterruptFailed { turn });
            }
            return;
        }
        talk.unconfirmed(step, pipe.heard());
        let given = line.read::<Returning>().data;
        for queued in [given.steering, given.follow_up] {
            for instruction in talk.handed.given_back(&texts(queued)) {
                step.events.push(Event::Returned { instruction });
            }
        }
        // omp's queue is empty now. What it did not name went in unheard, or was cut off.
        let rest = talk.handed.rest_before(pipe.heard());
        talk.unsure(step, rest.clone());
        if talk.turn.is_none() {
            for instruction in rest {
                step.events.push(Event::Finished { instruction });
            }
        }
        // With lines lost, the end of the turn may be among them.
        if runs.lossy && talk.turn.as_ref().is_some_and(|open| open.id == turn) {
            self.ask_state(step, After::Lost);
        }
    }
}
