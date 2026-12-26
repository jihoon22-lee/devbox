//! Only a verified offset or a distinct instruction can prove ownership.
//! A clock that appears to rule out a turn may have moved backwards.
use super::{AgentTask, Binding, Held, Ready};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    After,
    Unknown,
}

pub(crate) fn sent_since(task: &AgentTask, instruction: &str, text: Option<&str>) -> bool {
    let Some(text) = text.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    let index = if instruction.is_empty() {
        // Rows from 1.0.5 had no instruction ID on the boundary.
        task.follow_ups.len().checked_sub(1)
    } else {
        task.follow_ups
            .iter()
            .position(|f| f.instruction_id.as_deref() == Some(instruction))
    };
    let Some(index) = index else { return false };
    let (earlier, since) = task.follow_ups.split_at(index);
    let same = |sent: &str| text.split_whitespace().eq(sent.split_whitespace());
    since.iter().any(|f| same(&f.text))
        && !same(&task.prompt)
        && !earlier.iter().any(|f| same(&f.text))
}

impl Ready {
    fn position(&self, seen: &Binding) -> Option<bool> {
        let stamp = seen.rollout_stamp.as_deref()?;
        let offset = seen.turn_offset?;
        if let Some(end) = self.bound(seen).and_then(|b| b.end) {
            return Some(stamp.len >= end && offset < end);
        }
        self.samples.includes_start(stamp, offset)
    }

    fn bound(&self, seen: &Binding) -> Option<&super::BoundFile> {
        let stamp = seen.rollout_stamp.as_deref()?;
        self.file
            .as_ref()
            .filter(|b| seen.thread_id.as_ref() == Some(&b.thread) && stamp.file.matches(&b.file))
    }

    fn clock_before(&self, seen: &Binding, now: i64) -> bool {
        let (Some(stamp), Some(_)) = (seen.rollout_stamp.as_deref(), seen.turn_offset) else {
            return false;
        };
        let Some(modified) = stamp.modified_ms else {
            return false;
        };
        if now < self.checked_ms || modified > now {
            return false;
        }
        if modified < self.checked_ms {
            // Restoring an mtime on an unfamiliar file still changes ctime.
            // Renaming a previously known file back also changes ctime.
            #[cfg(unix)]
            if self.bound(seen).is_none() && stamp.changed_ms >= self.checked_ms {
                return false;
            }
            return true;
        }
        // Outside the sample, the CLI time alone cannot retire a turn. Require
        // an older file, its verified earlier start and a later usage record
        // that can account for the new write. Ties stay eligible.
        stamp.usage_after_start
            && stamp.file.existed_before(self.checked_ms)
            && seen.turn_started_ms.is_some_and(|at| at < self.checked_ms)
    }

    #[cfg(test)]
    pub(super) fn precedes_send(&self, seen: &Binding) -> bool {
        self.precedes_at(seen, super::now_ms())
    }

    pub(super) fn precedes_at(&self, seen: &Binding, now_ms: i64) -> bool {
        self.position(seen)
            .unwrap_or_else(|| self.clock_before(seen, now_ms))
    }

    /// `own` is the result of comparing the report's last input with sent_since.
    pub(crate) fn side(&self, seen: &Binding, own: bool, now_ms: i64) -> Side {
        match self.position(seen) {
            Some(true) => Side::Before,
            Some(false) => Side::After,
            None if own && !self.clock_before(seen, now_ms) => Side::After,
            None => Side::Unknown,
        }
    }

    pub(super) fn keep_end(&mut self, mut report: Held, now_ms: i64) -> bool {
        let written = |time: Option<i64>| time.filter(|&at| at <= now_ms);
        report.written_ms = written(report.written_ms);
        if self
            .ended
            .as_ref()
            .is_some_and(|old| written(old.written_ms) >= report.written_ms)
        {
            return false;
        }
        report.message = None;
        self.ended = Some(Box::new(report));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_must_be_unique_to_this_boundary_or_later() {
        let task: AgentTask = serde_json::from_value(serde_json::json!({
            "id":"a","title":"owned","profile":"codex","location":"project","workdir":"/owned",
            "state":"running","port":20000,"prompt":"first text","createdMs":1,"updatedMs":1,
            "followUps":[
                {"atMs":1,"instructionId":"old","text":"repeat"},
                {"atMs":2,"instructionId":"sent","text":"first text"},
                {"atMs":3,"instructionId":"follow","text":"repeat"},
                {"atMs":4,"instructionId":"one","text":"this one"},
                {"atMs":5,"instructionId":"two","text":"this two"}
            ]
        }))
        .expect("task");
        assert!(!sent_since(&task, "sent", Some("first  text")));
        assert!(!sent_since(&task, "sent", Some("repeat")));
        assert!(sent_since(&task, "sent", Some(" this\none ")));
        assert!(!sent_since(&task, "missing", Some("this two")));
        assert!(!sent_since(&task, "", Some("this one")));
        assert!(sent_since(&task, "", Some("this two")));
    }
}
