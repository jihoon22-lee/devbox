//! Only new, confirmed turns create unread results. The task row remains authoritative for questions.
use crate::{
    AgentTask, AgentsError, AgentsService, ListAgents,
    chat::store as chats,
    service::{Result, now_ms},
    state::AgentState,
    store,
    task_info::*,
};
use devbox_core::current_rev;
use devbox_harness::model::{ChatAsk, ChatItemBody, RequestState};
use devbox_protocol::{Done, Internal};
use rusqlite::{OptionalExtension, Transaction, params};

const PAGE: usize = 200;

#[derive(Default)]
struct Saved {
    seen: Option<String>,
    failure_seen: Option<String>,
    snooze: Option<String>,
    until: Option<i64>,
    result: Option<String>,
    at: Option<i64>,
    outcome: Option<String>,
}

fn saved(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Saved> {
    let mut query = tx.prepare_cached(
        "SELECT seen, snooze_mark, until_ms, result_mark, result_ms, outcome, failure_seen
         FROM agents_attention WHERE task=?1",
    )?;
    query
        .query_row([id], |row| {
            Ok(Saved {
                seen: row.get(0)?,
                snooze: row.get(1)?,
                until: row.get(2)?,
                result: row.get(3)?,
                at: row.get(4)?,
                outcome: row.get(5)?,
                failure_seen: row.get(6)?,
            })
        })
        .optional()
        .map(Option::unwrap_or_default)
}

pub(crate) fn remember_result(
    tx: &Transaction<'_>,
    id: &str,
    mark: &str,
    at: i64,
    outcome: &str,
) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO agents_attention(task,result_mark,result_ms,outcome) VALUES(?1,?2,?3,?4)
    ON CONFLICT(task) DO UPDATE SET result_mark=excluded.result_mark,result_ms=excluded.result_ms,outcome=excluded.outcome
    WHERE result_mark IS NOT excluded.result_mark OR (outcome='pending' AND excluded.outcome='result')",params![id,mark,at,outcome])?;
    Ok(())
}

pub(crate) fn finish(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &mut crate::chat::store::ChatRow,
    turn: &str,
    end: &devbox_harness::adapter::TurnEnd,
    at: i64,
) -> rusqlite::Result<()> {
    if task.delegated_by.is_some() {
        crate::delegation::news::ended(tx, task, chat, turn, end, at)?;
    }
    if !matches!(end, devbox_harness::adapter::TurnEnd::Completed)
        || chats::last_answer_in(tx, &chat.id, turn, Some(chat.generation))?
            .is_none_or(|text| text.trim().is_empty())
    {
        return Ok(());
    }
    let receipt = if let Some(parent) = &task.delegated_by {
        tx.prepare_cached("SELECT id FROM agents_news WHERE parent=?1 AND task=?2 AND generation=?3 AND turn=?4 AND what='finished' ORDER BY id DESC LIMIT 1")?
            .query_row(params![parent,chat.id,chat.generation,turn],|r| r.get::<_,i64>(0)).optional()?
    } else {
        None
    };
    let mark = receipt.map_or_else(
        || format!("answer:{}:{}", chat.generation, chat.change),
        |n| format!("news:{n}"),
    );
    remember_result(tx, &chat.id, &mark, at, "result")
}

/// A dialog that covered a completed terminal turn may restore its original notice.
pub(crate) fn terminal_result(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    if task.mode == crate::AgentMode::Cli
        && task.state == AgentState::Idle
        && let Some(note) = task
            .attention
            .as_ref()
            .filter(|a| a.kind == "idle" && a.seq == Some(task.activity_seq))
    {
        let mark = format!("cli:{}:{}", task.activity_seq, note.at_ms);
        remember_result(tx, &task.id, &mark, note.at_ms, "result")?;
    }
    Ok(())
}

/// Older notices used the task's activity sequence until their first refinement.
pub(crate) fn notice_seq(task: &AgentTask) -> u64 {
    task.attention
        .as_ref()
        .and_then(|n| n.seq)
        .unwrap_or(task.activity_seq)
}

/// Identity never depends on the changing preview of a question.
fn urgent(
    task: &AgentTask,
    legacy_trust: bool,
) -> Option<(AttentionKind, String, i64, Option<u64>)> {
    let notice = task.attention.as_ref();
    let kind = match notice.map(|n| n.kind.as_str()) {
        Some("input") => AttentionKind::Request,
        Some("idle") if legacy_trust => AttentionKind::Request,
        Some("output") => AttentionKind::Estimated,
        Some("failed") => AttentionKind::Failed,
        _ if task.state == AgentState::Waiting => AttentionKind::Request,
        _ if task.state == AgentState::Failed => AttentionKind::Failed,
        _ => return None,
    };
    let seq = notice_seq(task);
    let at = notice.map_or(task.updated_ms, |n| n.at_ms);
    let request = notice.and_then(|n| n.request);
    let generation = task.chat.as_ref().map_or(0, |c| c.generation);
    let mark = format!(
        "{kind:?}:{generation}:{seq}:{at}:{}",
        request.unwrap_or_default()
    );
    Some((kind, mark, at, request))
}

pub(crate) fn wake(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    if let Some((AttentionKind::Request | AttentionKind::Failed, mark, _, _)) = urgent(task, false)
    {
        tx.prepare_cached(
            "UPDATE agents_attention SET until_ms=NULL,snooze_mark=NULL
           WHERE task=?1 AND until_ms IS NOT NULL AND snooze_mark IS NOT ?2",
        )?
        .execute(params![task.id, mark])?;
    }
    Ok(())
}

pub(crate) fn item(
    tx: &Transaction<'_>,
    task: &AgentTask,
    now: i64,
) -> rusqlite::Result<Option<AttentionItem>> {
    if task.state == AgentState::Closed {
        return Ok(None);
    }
    let s = saved(tx, &task.id)?;
    let legacy_trust = task.attention.as_ref().is_some_and(|a| {
        a.kind == "idle"
            && matches!(
                a.message.as_str(),
                crate::chat::trust::QUESTION | crate::chat::trust::WHETHER
            )
    }) && matches!(chats::read(tx,&task.id)?,chats::ReadChat::Found(row)
            if row.record.paused==Some(crate::chat::model::PauseReason::Trust)
            || row.record.child_trust || crate::chat::settings::asks_trust(&row.record));
    let receipt = s
        .result
        .as_deref()
        .and_then(|m| m.strip_prefix("news:"))
        .and_then(|n| n.parse::<i64>().ok());
    let (kind, mark, at_ms, request) = if let Some(urgent) = urgent(task, legacy_trust) {
        urgent
    } else if let (Some(mark), Some(at)) = (s.result, s.at) {
        if s.outcome.as_deref() == Some("pending") {
            return Ok(None);
        }
        let kind = if s.outcome.as_deref() == Some("failed") {
            AttentionKind::Failed
        } else {
            AttentionKind::Result
        };
        if kind == AttentionKind::Failed && task.state == AgentState::Running {
            return Ok(None);
        }
        (kind, mark, at, None)
    } else {
        return Ok(None);
    };
    let requester = if let Some(position) = request {
        tx.prepare_cached("SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND open=1 AND position=?2 AND kind='request'")?
            .query_row(params![task.id,position],|r|Ok(chats::item_row(r)?.0)).optional()?
            .and_then(|row| {
                let ChatItemBody::Request(req) = row.stored.item else {
                    return None;
                };
                if !matches!(req.state, RequestState::Open) {
                    return None;
                }
                req.requester.or(match req.ask {
                    ChatAsk::Question { asker, .. } => asker,
                    _ => None,
                })
            })
            .map(|s| s.chars().take(128).collect())
    } else {
        None
    };
    let parent_id = task.delegated_by.clone();
    let news = if let Some(parent) = &parent_id
        && matches!(kind, AttentionKind::Result | AttentionKind::Failed)
    {
        tx.prepare_cached(
            "SELECT id,taken FROM agents_news WHERE task=?1 AND parent=?2 AND id=?3 AND what=?4",
        )?
        .query_row(
            params![
                task.id,
                parent,
                receipt,
                if kind == AttentionKind::Failed {
                    "failed"
                } else {
                    "finished"
                }
            ],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
        )
        .optional()?
    } else {
        None
    };
    let seen = if kind == AttentionKind::Failed {
        &s.failure_seen
    } else {
        &s.seen
    };
    let unread = seen.as_ref() != Some(&mark) && !matches!(news, Some((_, true)));
    let until_ms = s.until.filter(|&t| {
        t > now
            && (s.snooze.as_ref() == Some(&mark)
                || matches!(kind, AttentionKind::Result | AttentionKind::Estimated))
    });
    Ok(Some(AttentionItem {
        id: task.id.clone(),
        parent_id,
        mark,
        kind,
        at_ms,
        seq: task.attention.as_ref().and_then(|a| a.seq),
        request,
        requester,
        until_ms,
        unread,
        news_id: news.map(|(n, _)| n.to_string()),
    }))
}

fn page(tx: &Transaction<'_>, after: String) -> rusqlite::Result<TaskInbox> {
    let mut q = tx.prepare(
        "SELECT body,id FROM agents_tasks WHERE id>?1 AND state!='closed' ORDER BY id LIMIT ?2",
    )?;
    let mut rows = q.query(params![after, PAGE + 1])?;
    let mut items = Vec::new();
    let mut previous = None;
    let now = now_ms();
    let mut next_after_id = None;
    for index in 0..=PAGE {
        let Some(row) = rows.next()? else { break };
        if index == PAGE {
            next_after_id = previous;
            break;
        }
        previous = Some(row.get::<_, String>(1)?);
        if let Ok(task) = store::decode(row)
            && let Some(current) = item(tx, &task, now)?
        {
            items.push(current)
        }
    }
    Ok(TaskInbox {
        rev: current_rev(tx)?.to_string(),
        items,
        next_after_id,
    })
}

enum Action {
    Read,
    Snooze(Option<i64>),
}

type SavedChange = std::result::Result<(String, Option<String>), Option<AgentsError>>;

fn change(
    tx: &Transaction<'_>,
    id: String,
    mark: String,
    action: Action,
) -> rusqlite::Result<SavedChange> {
    let Some(task) = store::get(tx, &id)? else {
        return Ok(Err(Some(AgentsError::NotFound { id })));
    };
    let Some(current) = item(tx, &task, now_ms())?.filter(|item| item.mark == mark) else {
        return Ok(Err(Some(AgentsError::ListChanged)));
    };
    match action {
        Action::Snooze(until) => {
            if until.is_some_and(|t| t <= now_ms() || t > 8_640_000_000_000_000) {
                return Ok(Err(Some(AgentsError::InvalidInput)));
            }
            if current.until_ms == until {
                return Ok(Err(None));
            }
            tx.execute(
                "INSERT INTO agents_attention(task,snooze_mark,until_ms) VALUES(?1,?2,?3)
                 ON CONFLICT(task) DO UPDATE SET snooze_mark=excluded.snooze_mark,until_ms=excluded.until_ms",
                params![id,until.map(|_|mark),until],
            )?;
        }
        Action::Read => {
            if matches!(
                current.kind,
                AttentionKind::Request | AttentionKind::Estimated
            ) {
                return Ok(Err(Some(AgentsError::InvalidInput)));
            }
            if !current.unread {
                return Ok(Err(None));
            }
            tx.execute(
                if current.kind == AttentionKind::Failed {
                    "INSERT INTO agents_attention(task,failure_seen) VALUES(?1,?2)
                 ON CONFLICT(task) DO UPDATE SET failure_seen=excluded.failure_seen"
                } else {
                    "INSERT INTO agents_attention(task,seen) VALUES(?1,?2)
                 ON CONFLICT(task) DO UPDATE SET seen=excluded.seen"
                },
                params![id, mark],
            )?;
            if let (Some(parent), Some(news)) = (&current.parent_id, &current.news_id) {
                tx.execute(
                    "UPDATE agents_news SET taken=1 WHERE parent=?1 AND task=?2 AND id=?3 AND taken=0",
                    params![parent,id,news],
                )?;
            }
        }
    }
    Ok(Ok((id, current.parent_id)))
}

impl AgentsService {
    pub async fn attention(&self, p: ListAgents) -> Result<TaskInbox> {
        if p.after_id
            .as_ref()
            .is_some_and(|s| s.len() > 64 || s.is_empty())
        {
            return Err(AgentsError::InvalidInput.into());
        }
        self.db
            .read(move |tx| page(tx, p.after_id.unwrap_or_default()))
            .await
            .internal("read current task requests")
    }

    pub async fn mark_read(&self, p: MarkRead) -> Result<Done> {
        self.change_attention(p.id, p.mark, Action::Read).await
    }

    pub async fn snooze(&self, p: SnoozeTask) -> Result<Done> {
        self.change_attention(p.id, p.mark, Action::Snooze(p.until_ms))
            .await
    }

    async fn change_attention(&self, id: String, mark: String, action: Action) -> Result<Done> {
        let hub = self.hub.clone();
        let result = self
            .db
            .write_checked_with_commit(
                move |tx| change(tx, id, mark, action),
                move |(id, parent), rev| {
                    crate::events::changed_id(&hub, id, rev);
                    if let Some(parent) = parent {
                        crate::events::changed_id(&hub, parent, rev)
                    }
                },
            )
            .await
            .internal("update task attention")?;
        let rev = match result {
            Ok((_, rev)) => rev,
            Err(None) => self.db.rev(),
            Err(Some(e)) => return Err(e.into()),
        };
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
