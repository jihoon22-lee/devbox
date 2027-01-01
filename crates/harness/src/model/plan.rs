//! Structured progress is optional. The original rendered text remains authoritative.

use super::{ChatItemBody, text::clean};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

const MAX_STEPS: usize = 64;
const MAX_STEP_BYTES: usize = 1024;
const MAX_TOTAL_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChatPlanProgress {
    Pending,
    InProgress,
    Completed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatPlanStep {
    pub text: String,
    pub status: ChatPlanProgress,
}

/// Preserve the existing three markers, even for an unrecognized status.
fn marker(progress: Option<ChatPlanProgress>) -> &'static str {
    match progress {
        Some(ChatPlanProgress::Completed) => "[x] ",
        Some(ChatPlanProgress::InProgress) => "[~] ",
        _ => "[ ] ",
    }
}

fn valid(steps: &[ChatPlanStep]) -> bool {
    steps.len() <= MAX_STEPS
        && steps.iter().all(|step| {
            step.text.len() <= MAX_STEP_BYTES
                && !step.text.trim().is_empty()
                && !step
                    .text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
        })
        && steps.iter().map(|step| step.text.len()).sum::<usize>() <= MAX_TOTAL_BYTES
}

/// Metadata from a newer tool must not make the readable part of a saved item disappear.
pub(super) fn read_steps<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<ChatPlanStep>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Known(Vec<ChatPlanStep>),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Known(steps) if valid(&steps) => Some(steps),
        _ => None,
    })
}

/// A truncated or cleaned line must not reappear through a second copy of its raw text.
pub(super) fn matches(text: &str, steps: &[ChatPlanStep]) -> bool {
    if !valid(steps) {
        return false;
    }
    let remainder = steps
        .iter()
        .enumerate()
        .try_fold(text, |rest, (index, step)| {
            rest.strip_prefix(if index == 0 { "" } else { "\n" })?
                .strip_prefix(marker(Some(step.status)))?
                .strip_prefix(&step.text)
        });
    remainder == Some("")
}

impl ChatItemBody {
    /// Build both views from the tool's fields. Never reverse-parse a line of model prose.
    pub(crate) fn from_plan<'a>(
        entries: impl Iterator<Item = (&'a str, Option<ChatPlanProgress>)>,
        mut intact: bool,
    ) -> Self {
        let mut lines = String::new();
        let mut steps = Vec::new();
        for (text, progress) in entries {
            if !lines.is_empty() {
                lines.push('\n');
            }
            lines.push_str(marker(progress));
            lines.push_str(text);
            if intact
                && let Some(status) = progress
                && steps.len() < MAX_STEPS
                && text.len() <= MAX_STEP_BYTES
            {
                steps.push(ChatPlanStep {
                    text: text.to_owned(),
                    status,
                });
            } else {
                intact = false;
            }
        }
        let mut item = Self::Plan {
            text: clean(&lines),
            steps: intact.then_some(steps),
        };
        item.bound();
        item
    }
}
