//! A task's title: made from the instruction when a start gives none, and renamed later. A rename
//! changes only the title: the branch, folder and terminal keep their names.
use crate::{AgentTask, AgentsError, AgentsService, service::changed, store};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::{
    mask::{CUT, MASK},
    patterns::mask_known_tokens,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The title the user was looking at, so a rename does not overwrite one they have not seen.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TitleExpect {
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SetAgentTitle {
    pub id: String,
    pub title: String,
    pub expect: TitleExpect,
}

/// The longest title made from an instruction.
const AUTO_TITLE_CHARS: usize = 60;

/// The first line of `prompt` that says something once its known tokens are masked, or else the
/// tool's name and the local time.
pub(crate) fn auto_title(prompt: &str, tool_label: &str, now: chrono::NaiveDateTime) -> String {
    let masked = mask_known_tokens(prompt);
    let line = masked
        .lines()
        .find(|line| line.replace(MASK, "").chars().any(char::is_alphanumeric));
    let Some(line) = line else {
        return format!("{tool_label} {}", now.format("%Y-%m-%d %H:%M"));
    };
    let title = line
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if title.chars().count() <= AUTO_TITLE_CHARS {
        return title;
    }
    let mut cut: String = title.chars().take(AUTO_TITLE_CHARS - 1).collect();
    // The masking of stored values looks for one that was cut here.
    cut.push(CUT);
    cut
}

impl AgentsService {
    /// Closed tasks can be renamed too. `updated_ms` stays: a rename is not activity, so the lists
    /// keep their order.
    pub async fn set_title(&self, p: SetAgentTitle) -> Result<AgentTask, Fail<AgentsError>> {
        let title = crate::plan::checked_title(&p.title)?.to_owned();
        let SetAgentTitle { id, expect, .. } = p;
        let hub = self.hub.clone();
        let (task, _) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = store::get(tx, &id)? else {
                        return Ok(Err(AgentsError::NotFound { id }));
                    };
                    if task.title != expect.title {
                        return Ok(Err(AgentsError::TitleChanged { title: task.title }));
                    }
                    task.title = title;
                    store::put(tx, &task)?;
                    Ok(Ok(task))
                },
                move |task, rev| changed(&hub, task, rev, false),
            )
            .await
            .internal("rename agent")?
            .map_err(Fail::Domain)?;
        Ok(task)
    }
}
