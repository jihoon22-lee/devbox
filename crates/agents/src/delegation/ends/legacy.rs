//! Repair only the verifiable continuations around a v1.1.0 gap. Before the
//! first grant that version saved the history edges but no counter links.
use super::{AgentMode, AgentState, AgentTask, ReadChat, chats, link_budget, store};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::BTreeSet;

struct Entry {
    task: AgentTask,
    tool: String,
    initial: String,
    current: Option<String>,
}

impl Entry {
    fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Self>> {
        let task = match store::get(tx, id) {
            Ok(Some(task)) => task,
            Ok(None) | Err(rusqlite::Error::FromSqlConversionFailure(..)) => return Ok(None),
            Err(error) => return Err(error),
        };
        if task.imported
            || super::super::is_child(tx, &task)?
            || task.was_chat != (task.mode == AgentMode::Cli)
        {
            return Ok(None);
        }
        let ReadChat::Found(chat) = chats::read(tx, id)? else {
            return Ok(None);
        };
        let current = crate::past::present(&task, &chat.record).map(|talk| talk.id);
        let Some(talk) = chat.record.conversation.filter(|talk| !talk.id.is_empty()) else {
            return Ok(None);
        };
        Ok(Some(Self {
            task,
            tool: chat.record.tool,
            initial: talk.id,
            current,
        }))
    }

    // Worktrees can become directory tasks. The actual folder and the owner
    // must stay the same. Compare the adapter's complete ID even for Pi/omp.
    fn follows(&self, prior: &Self) -> bool {
        prior.task.state == AgentState::Closed
            && self.task.continues.as_deref() == Some(&prior.task.id)
            && self.task.workdir == prior.task.workdir
            && self.task.project_id == prior.task.project_id
            && self.task.profile == prior.task.profile
            && self.tool == prior.tool
            && prior.current.as_deref() == Some(&self.initial)
    }
}

type Counter = (String, u32);

fn counter(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Counter>> {
    tx.prepare_cached(
        "SELECT d.line,d.version>0 OR l.used>0 FROM agents_delegation d
         JOIN agents_lines l ON l.line=d.line WHERE d.parent=?1",
    )?
    .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
    .optional()
}

#[derive(Default)]
pub(super) struct Family {
    missing: BTreeSet<String>,
    line: Option<Counter>,
}

impl Family {
    fn include(&mut self, (line, version): Counter) -> rusqlite::Result<()> {
        match &mut self.line {
            // Never choose between two sets of spent starts, or add a third.
            Some((known, _)) if *known != line => return Err(rusqlite::Error::QueryReturnedNoRows),
            Some((_, seen)) => *seen = (*seen).max(version),
            None => self.line = Some((line, version)),
        }
        Ok(())
    }

    fn read(tx: &Transaction<'_>, id: &str, new: Option<&str>) -> rusqlite::Result<Self> {
        let mut family = Self::default();
        if let Some(link) = counter(tx, id)? {
            // Linked continuations normally need only primary-key lookups.
            // An old first grant may still point to an unlinked predecessor.
            let gap = tx.prepare_cached(
                "SELECT 1 FROM agents_tasks t JOIN agents_tasks p ON p.id=json_extract(t.body,'$.continues')
                 WHERE t.id=?1 AND NOT EXISTS (
                   SELECT 1 FROM agents_delegation WHERE parent=p.id AND line=?2)",
            )?.exists(params![id, link.0])?;
            if !gap {
                family.include(link)?;
                return Ok(family);
            }
        } else if !tx
            .prepare_cached(
                "SELECT 1 FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
             WHERE t.id=?1 AND (instr(t.body,'\"continues\"')>0 OR EXISTS (
               SELECT 1 FROM agents_tasks WHERE id IS NOT ?2 AND instr(body,?1)>0
               AND json_valid(body) AND json_extract(body,'$.continues')=?1))",
            )?
            .exists(params![id, new])?
        {
            // No older edge. Avoid decoding the task or the entire chat record.
            family.missing.insert(id.to_owned());
            return Ok(family);
        }
        let Some(root) = Entry::read(tx, id)? else {
            return Ok(family);
        };
        let mut pending = vec![root];
        let mut seen = BTreeSet::from([id.to_owned()]);
        // Match the literal task ID before parsing any unrelated history JSON.
        let mut after = tx.prepare_cached(
            "SELECT id FROM agents_tasks WHERE id IS NOT ?2 AND instr(body,?1)>0
             AND json_valid(body) AND json_extract(body,'$.continues')=?1",
        )?;
        while let Some(entry) = pending.pop() {
            let parent = &entry.task.id;
            if let Some(link) = counter(tx, parent)? {
                family.include(link)?;
            } else {
                family.missing.insert(parent.clone());
                for child in after.query_map(params![parent, new], |row| row.get::<_, String>(0))? {
                    let child = child?;
                    if seen.insert(child.clone())
                        && let Some(next) = Entry::read(tx, &child)?
                        && next.follows(&entry)
                    {
                        pending.push(next);
                    }
                }
            }
            if let Some(prior) = &entry.task.continues
                && seen.insert(prior.clone())
                && let Some(previous) = Entry::read(tx, prior)?
                && entry.follows(&previous)
            {
                pending.push(previous);
            }
        }
        Ok(family)
    }

    fn save(self, tx: &Transaction<'_>) -> rusqlite::Result<BTreeSet<String>> {
        if self.missing.is_empty() || self.line.is_none() && self.missing.len() < 2 {
            return Ok(BTreeSet::new());
        }
        let (line, version) = match self.line {
            Some(counter) => counter,
            None => {
                let line = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO agents_lines(line,used) VALUES (?1,0)", [&line])?;
                (line, 0)
            }
        };
        for id in &self.missing {
            link_budget(tx, id, &line, version)?;
        }
        Ok(self.missing)
    }

    pub(super) fn continue_from(
        tx: &Transaction<'_>,
        before: &str,
        now: &str,
        matches: Vec<Counter>,
    ) -> rusqlite::Result<()> {
        let mut family = Self::read(tx, before, Some(now))?;
        for link in matches {
            family.include(link)?;
        }
        // Even before the first grant, keep siblings linked. Deleting the
        // common predecessor later must not split a new branch's counter.
        family.missing.insert(now.to_owned());
        family.save(tx)?;
        Ok(())
    }

    pub(super) fn preserve(
        tx: &Transaction<'_>,
        removing: &str,
    ) -> rusqlite::Result<BTreeSet<String>> {
        let mut family = Self::read(tx, removing, None)?;
        family.missing.remove(removing);
        family.save(tx)
    }
}
