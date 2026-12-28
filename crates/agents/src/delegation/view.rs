//! One snapshot of this conversation's children and its line's shared budget.
use super::{
    RESULT, RUNNING, RefusedStart, STARTS,
    news::{self, ChildNews},
    result::{self, ChildState, state_of},
    seats,
    settings::DelegateLink,
    stop,
    store::delegation,
};
use crate::{
    AgentMode, AgentsError, AgentsService, GetAgent, TaskLocation,
    chat::store::{self as chats, ReadChat},
    service::Result,
    store,
};
use devbox_harness::model::text::middle;
use devbox_protocol::Internal;
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunningSeat {
    pub id: String,
    pub title: String,
    pub closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub generation: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stop: Option<crate::InterruptWhat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentChildren {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub budget_uncertain: bool,
    pub link: DelegateLink,
    pub used: u32,
    pub limit: u32,
    pub running: u32,
    pub running_limit: u32,
    pub children: Vec<AgentChild>,
    pub news: Vec<ChildNews>,
    pub refused: Option<RefusedStart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentChild {
    pub number: u32,
    pub name: String,
    pub profile: String,
    pub task: Option<String>,
    pub generation: Option<u32>,
    pub title: Option<String>,
    pub state: ChildState,
    pub request: Option<u64>,
    pub since_ms: i64,
    pub answer: Option<String>,
    pub location: Option<TaskLocation>,
    pub folder: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetChild {
    pub id: String,
    pub number: u32,
    // Select the precise outcome even when its seat has moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub news: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChildResult {
    pub text: Option<String>,
    pub shortened_from: Option<u64>,
}

fn entry(tx: &Transaction<'_>, parent: &str, n: u32) -> rusqlite::Result<Option<AgentChild>> {
    let Some(state) = state_of(tx, parent, n)? else {
        return Ok(None);
    };
    let sql = "SELECT task,json_extract(body,'$.confirmed.pair.name'),
        json_extract(body,'$.confirmed.pair.profile'),json_extract(body,'$.sinceMs')
        FROM agents_children WHERE parent=?1 AND number=?2";
    let (id, name, profile, since) = tx.query_row(sql, params![parent, n], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
        ))
    })?;
    let mut row = AgentChild {
        number: n,
        name: name.unwrap_or_default(),
        profile: profile.unwrap_or_default(),
        task: None,
        generation: None,
        title: None,
        state,
        request: None,
        since_ms: since.unwrap_or_default(),
        answer: None,
        location: None,
        folder: None,
        branch: None,
    };
    if let Some(id) = id
        && let Some(task) = store::get(tx, &id)?
    {
        if task.delegated_by.as_deref() != Some(parent) {
            return Ok(None);
        }
        if row.profile.is_empty() {
            row.profile = task.profile;
        }
        row.location = Some(task.location);
        row.folder = Some(task.workdir);
        row.branch = task.branch;
        row.title = Some(task.title);
        row.since_ms = if state == ChildState::Stopping {
            stop::marked_at(tx, &id)?.unwrap_or(row.since_ms)
        } else {
            task.created_ms
        };
        if let ReadChat::Found(chat) = chats::read(tx, &id)? {
            row.generation = Some(chat.generation);
            if let Some(at) = chat.record.stopping {
                row.since_ms = at;
            } else if state == ChildState::Running
                && let Some(turn) = &chat.record.turn
            {
                row.since_ms = turn.started_ms;
            }
            row.request = crate::chat::conversation::open_requests(tx, &id)?
                .first()
                .copied();
            row.answer = result::last(tx, parent, n, &chat)?
                .text()
                .map(|text| text.chars().take(200).collect());
        }
        row.task = Some(id);
    }
    Ok(Some(row))
}

fn read(
    tx: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<std::result::Result<AgentChildren, AgentsError>> {
    let Some(task) = store::get(tx, id)? else {
        return Ok(Err(AgentsError::NotFound { id: id.into() }));
    };
    if task.mode != AgentMode::Chat {
        return Ok(Err(AgentsError::NotChat {}));
    }
    let ReadChat::Found(chat) = chats::read(tx, id)? else {
        return Ok(Err(AgentsError::ChatUnreadable {}));
    };
    let row = delegation(tx, id)?;
    let budget = super::ends::budget(tx, &task, row.as_ref())?;
    let mut list = AgentChildren {
        enabled: false,
        budget_uncertain: budget.uncertain,
        link: chat.record.delegate,
        used: budget.used,
        limit: STARTS,
        running: 0,
        running_limit: RUNNING,
        children: vec![],
        news: vec![],
        refused: None,
    };
    if let Some(row) = row {
        list.enabled = row.enabled;
        list.refused = row.stored.refused;
        list.running = seats::running(tx, &row.line, None)?.len() as u32;
    }
    let mut children = tx.prepare(
        "SELECT number FROM agents_children WHERE parent=?1 AND state<>'returned' ORDER BY number",
    )?;
    for n in children.query_map([id], |r| r.get(0))? {
        if let Some(row) = entry(tx, id, n?)? {
            list.children.push(row);
        }
    }
    if chat.record.turn.is_none() {
        list.news = news::visible(tx, id)?;
    }
    Ok(Ok(list))
}

impl AgentsService {
    pub async fn children(&self, p: GetAgent) -> Result<AgentChildren> {
        let list = self
            .db
            .read(move |tx| read(tx, &p.id))
            .await
            .internal("list delegated tasks")??;
        Ok(list)
    }

    pub async fn child_result(&self, p: GetChild) -> Result<ChildResult> {
        let raw = self
            .db
            .read(move |tx| {
                if let Some(news) = p.news {
                    return Ok(match result::original(tx, &p.id, p.number, news)? {
                        Some(result::Answer::Unreadable) => Err(AgentsError::ChatUnreadable {}),
                        Some(answer) => Ok(answer.text()),
                        None => Err(AgentsError::InvalidInput),
                    });
                }
                let Some(state) = state_of(tx, &p.id, p.number)? else {
                    return Ok(Err(AgentsError::InvalidInput));
                };
                if matches!(state, ChildState::Deleted | ChildState::Preparing) {
                    return Ok(Ok(None));
                }
                let Some(id) = result::child(tx, &p.id, p.number)? else {
                    return Ok(Err(AgentsError::InvalidInput));
                };
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(Err(AgentsError::ChatUnreadable {}));
                };
                Ok(match result::last(tx, &p.id, p.number, &chat)? {
                    result::Answer::Unreadable => Err(AgentsError::ChatUnreadable {}),
                    answer => Ok(answer.text()),
                })
            })
            .await
            .internal("read child answer")??;
        let shortened_from = raw
            .as_ref()
            .filter(|s| s.len() > RESULT)
            .map(|s| s.len() as u64);
        Ok(ChildResult {
            text: raw.map(|text| middle(text, RESULT).0),
            shortened_from,
        })
    }
}
