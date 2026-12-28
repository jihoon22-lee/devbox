//! Repair only the verifiable continuations around a v1.1.0 gap. Before the
//! first grant that version saved the history edges but no counter links.
use super::{AgentMode, AgentState, forget_unused_line, link_budget, store, terminal_id};
use crate::chat::model::ChatRecord;
use devbox_harness::adapter::Conversation;
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};

// Only retain identity and edge information in the walk. A task's prompt and
// follow-ups and a chat's saved adapter can be much larger than the IDs.
#[derive(Clone)]
struct Entry {
    id: String,
    continues: Option<String>,
    closed: bool,
    workdir: String,
    project_id: Option<String>,
    profile: String,
    tool: String,
    initial: String,
    current: Option<String>,
}

impl Entry {
    fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Self>> {
        // An unreadable adapter prevents opening that chat, but cannot erase
        // starts spent in the exact conversation named by the chat body.
        let mut statement = tx.prepare_cached(
            "SELECT t.body,t.id,json_extract(c.body,'$.tool'),json_extract(c.body,'$.conversation.id'),
                    json_extract(c.body,'$.conversation.used') IS 1
             FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
             WHERE t.id=?1 AND json_valid(c.body) AND json_type(c.body,'$.tool')='text'
               AND json_type(c.body,'$.conversation.id')='text'",
        )?;
        let Some((task, tool, talk)) = statement
            .query_row([id], |row| {
                let talk = Conversation {
                    id: row.get(3)?,
                    used: row.get(4)?,
                };
                Ok((store::decode(row)?, row.get::<_, String>(2)?, talk))
            })
            .optional()?
        else {
            return Ok(None);
        };
        if talk.id.is_empty()
            || task.imported
            || super::super::is_child(tx, &task)?
            || task.was_chat != (task.mode == AgentMode::Cli)
        {
            return Ok(None);
        }
        let record = ChatRecord {
            tool,
            conversation: Some(talk.clone()),
            ..Default::default()
        };
        let current = crate::past::present(&task, &record)
            .map(|c| c.id)
            .filter(|id| {
                *id == talk.id
                    || (!id.is_empty()
                        && terminal_id(&record.tool, id).is_some()
                        && task.session_id.as_ref() == Some(id))
            });
        Ok(Some(Self {
            id: task.id,
            continues: task.continues,
            closed: task.state == AgentState::Closed,
            workdir: task.workdir,
            project_id: task.project_id,
            profile: task.profile,
            tool: record.tool,
            initial: talk.id,
            current,
        }))
    }

    fn same_origin(&self, other: &Self) -> bool {
        self.workdir == other.workdir
            && self.project_id == other.project_id
            && self.profile == other.profile
            && self.tool == other.tool
    }

    // A Pi/omp CLI name is only a candidate. The adapter must identify the
    // complete stored record before a terminal can bridge conversations.
    fn identities(&self) -> impl Iterator<Item = &str> {
        let current = self.current.as_deref().filter(|id| *id != self.initial);
        std::iter::once(self.initial.as_str()).chain(current)
    }

    fn follows(&self, prior: &Self) -> bool {
        prior.closed && prior.current.as_ref() == Some(&self.initial)
    }

    // An explicit but invalid edge cannot be repaired by a stale initial ID.
    fn matches(&self, other: &Self, talk: &str) -> bool {
        self.same_origin(other)
            && self.identities().any(|id| id == talk)
            && (self.continues.as_ref() != Some(&other.id) || self.follows(other))
            && (other.continues.as_ref() != Some(&self.id) || other.follows(self))
    }

    // A short CLI spelling is only a substring filter. Always check the
    // complete stored identity, including the file and folder for Pi/omp.
    fn mark(&self, talk: &str) -> Option<String> {
        crate::past::users::cli_id(&self.tool, talk).filter(|id| {
            !id.is_empty()
                && talk.contains(id.as_str())
                && id.bytes().all(|b| b >= b' ' && b != b'"' && b != b'\\')
        })
    }

    // The usual single conversation needs no index of unrelated terminal
    // moves or counters. Keep the literal-ID lookup until another name appears.
    fn direct(
        &self,
        tx: &Transaction<'_>,
        excluded: Option<&str>,
    ) -> rusqlite::Result<Vec<String>> {
        let mut matches = tx.prepare_cached(
            "SELECT t.id FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
             WHERE t.project_id IS ?1 AND t.id IS NOT ?2
               AND (?6 IS NULL OR instr(c.body,?6)>0 OR (?5 IS NOT NULL AND instr(t.body,?5)>0))
               AND json_valid(c.body) AND json_extract(c.body,'$.tool')=?3
               AND (json_extract(c.body,'$.conversation.id')=?4 OR (
                 ?5 IS NOT NULL AND json_valid(t.body) AND json_extract(t.body,'$.wasChat')=1
                 AND json_extract(t.body,'$.mode')='cli' AND json_extract(t.body,'$.sessionId')=?5))",
        )?;
        matches
            .query_map(
                params![
                    self.project_id,
                    excluded,
                    self.tool,
                    self.initial,
                    terminal_id(&self.tool, &self.initial),
                    self.mark(&self.initial)
                ],
                |row| row.get(0),
            )?
            .collect()
    }

    // In one project scan, find this conversation and index possible
    // terminal switches. Only durable lines can introduce further names
    // without a switch. Look up their members by primary key.
    fn candidates(
        &self,
        tx: &Transaction<'_>,
        excluded: Option<&str>,
        talk: &str,
    ) -> rusqlite::Result<BTreeMap<String, Vec<String>>> {
        let mut bridges = BTreeMap::<String, Vec<String>>::new();
        let mut candidates = tx.prepare_cached(
            r#"SELECT t.id,json_extract(c.body,'$.conversation.id'),
                   CASE WHEN json_valid(t.body) AND json_extract(t.body,'$.wasChat')=1
                         AND json_type(t.body,'$.sessionId')='text'
                        THEN json_extract(t.body,'$.sessionId') END
               FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
               WHERE t.project_id IS ?1 AND t.id IS NOT ?2 AND t.id<>?3
                 AND (?5 IS NULL OR instr(c.body,?5)>0 OR instr(t.body,'wasChat')>0)
                 AND json_valid(c.body) AND json_extract(c.body,'$.tool')=?4
                 AND json_type(c.body,'$.conversation.id')='text'
                 AND (json_extract(c.body,'$.conversation.id')=?6
                      OR (json_valid(t.body) AND json_extract(t.body,'$.wasChat')=1))
               UNION ALL
               SELECT d.parent,json_extract(c.body,'$.conversation.id'),NULL
               FROM agents_delegation d CROSS JOIN agents_tasks t ON t.id=d.parent
               CROSS JOIN agents_chats c ON c.id=d.parent
               WHERE t.project_id IS ?1 AND d.parent IS NOT ?2 AND d.parent<>?3
                 AND json_valid(c.body) AND json_extract(c.body,'$.tool')=?4
                 AND json_type(c.body,'$.conversation.id')='text'
                 AND json_extract(c.body,'$.conversation.id')<>?6"#,
        )?;
        let mut rows = candidates.query(params![
            self.project_id,
            excluded,
            self.id,
            self.tool,
            self.mark(talk),
            talk
        ])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let initial: String = row.get(1)?;
            let session: Option<String> = row.get(2)?;
            if let Some(session) = session.filter(|name| *name != initial) {
                bridges.entry(session).or_default().push(id.clone());
            }
            bridges.entry(initial).or_default().push(id);
        }
        Ok(bridges)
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
    lines: BTreeMap<String, u32>,
}

// Separate grants may prevent merging counters. We can still count the
// seats of verified siblings without transferring any of their permissions.
pub(in crate::delegation) fn sibling_lines(
    tx: &Transaction<'_>,
    parent: &str,
    line: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut family = Family::for_grant(tx, parent, Some(line))?;
    family.lines.remove(line);
    Ok(family.lines.into_keys().collect())
}

impl Family {
    fn include(&mut self, (line, version): Counter) {
        let seen = self.lines.entry(line).or_default();
        *seen = (*seen).max(version);
    }

    fn another_line(tx: &Transaction<'_>, id: &str, line: Option<&str>) -> rusqlite::Result<bool> {
        tx.prepare_cached(
            "SELECT 1 FROM agents_lines l WHERE l.line IS NOT ?1 AND EXISTS (
                SELECT 1 FROM agents_delegation d JOIN agents_tasks t ON t.id=d.parent
                WHERE d.line=l.line AND t.project_id IS
                  (SELECT project_id FROM agents_tasks WHERE id=?2))",
        )?
        .exists(params![line, id])
    }

    fn for_grant(tx: &Transaction<'_>, id: &str, line: Option<&str>) -> rusqlite::Result<Self> {
        let mut family = Self::default();
        if Self::another_line(tx, id, line)?
            && let Some(root) = Entry::read(tx, id)?
        {
            family.walk(tx, root, None)?;
        }
        Ok(family)
    }

    // Report only the charge. Looking at the settings must not link a task,
    // merge a dormant counter, or approve a target.
    pub(super) fn preview(
        tx: &Transaction<'_>,
        id: &str,
        line: Option<&str>,
    ) -> rusqlite::Result<Option<u32>> {
        let family = Self::for_grant(tx, id, line)?;
        let effective = match family.lines.len() {
            0 => return Ok(None),
            1 => family
                .lines
                .into_keys()
                .next()
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?,
            _ => family.spent_line(tx)?,
        };
        tx.query_row(
            "SELECT used FROM agents_lines WHERE line=?1",
            [&effective],
            |r| r.get(0),
        )
        .map(Some)
    }

    pub(super) fn before_grant(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
        let link = counter(tx, id)?;
        Self::for_grant(tx, id, link.as_ref().map(|(line, _)| line.as_str()))?.save(tx)?;
        Ok(())
    }

    fn read(tx: &Transaction<'_>, id: &str, new: Option<&str>) -> rusqlite::Result<Self> {
        let mut family = Self::default();
        let link = counter(tx, id)?;
        if let Some((line, version)) = &link {
            // Another project cannot supply a conflicting counter. Check
            // existing lines through the membership index before reading chats.
            if new.is_some() && !Self::another_line(tx, id, Some(line))? {
                family.include((line.clone(), *version));
                return Ok(family);
            }
        } else if new.is_none()
            && !tx
                .prepare_cached(
                    r#"SELECT 1 FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
               WHERE t.id=?1 AND (instr(t.body,'"wasChat"')>0
                 OR instr(t.body,'"continues"')>0 OR EXISTS (
                   SELECT 1 FROM agents_tasks p WHERE p.project_id IS t.project_id
                   AND instr(p.body,?1)>0 AND json_valid(p.body)
                   AND json_extract(p.body,'$.continues')=?1))"#,
                )?
                .exists([id])?
        {
            // A solitary, unlinked chat cannot bridge different identities.
            return Ok(family);
        }
        let Some(root) = Entry::read(tx, id)? else {
            if new.is_some() {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            return Ok(family);
        };
        family.walk(tx, root, new)?;
        Ok(family)
    }

    fn walk(
        &mut self,
        tx: &Transaction<'_>,
        root: Entry,
        excluded: Option<&str>,
    ) -> rusqlite::Result<()> {
        let mut members =
            tx.prepare_cached("SELECT parent FROM agents_delegation WHERE line=?1")?;
        let mut bridges = BTreeMap::new();
        let mut indexed = None;
        let mut seen = BTreeSet::from([root.id.clone()]);
        if let Some(id) = excluded {
            seen.insert(id.to_owned());
        }
        let mut names = BTreeMap::new();
        let mut pending = vec![root.clone()];
        while let Some(entry) = pending.pop() {
            if let Some(link) = counter(tx, &entry.id)? {
                if !self.lines.contains_key(&link.0) {
                    for member in members.query_map([&link.0], |row| row.get::<_, String>(0))? {
                        let member = member?;
                        if !seen.contains(&member)
                            && let Some(peer) = Entry::read(tx, &member)?
                            && peer.same_origin(&entry)
                        {
                            seen.insert(member);
                            pending.push(peer);
                        }
                    }
                }
                self.include(link);
            } else {
                self.missing.insert(entry.id.clone());
            }
            for talk in entry.identities() {
                if names.contains_key(talk) {
                    continue;
                }
                let peers = if names.is_empty() && root.identities().count() == 1 {
                    root.direct(tx, excluded)?
                } else {
                    if indexed.is_none() {
                        bridges = root.candidates(tx, excluded, talk)?;
                        indexed = Some(talk.to_owned());
                    }
                    bridges.remove(talk).unwrap_or_default()
                };
                names.insert(talk.to_owned(), entry.clone());
                for peer in peers {
                    if !seen.contains(&peer)
                        && let Some(other) = Entry::read(tx, &peer)?
                        && other.matches(&entry, talk)
                    {
                        seen.insert(peer);
                        pending.push(other);
                    }
                }
            }
        }
        // A chat can be open after v1.1.0 removed its predecessor. Only the
        // reservation inserted by this same transaction is excluded above.
        names.remove(&root.initial);
        if let Some(indexed) = indexed {
            names.remove(&indexed);
        }
        if !names.is_empty() {
            self.attach_chats(tx, &root, &names, &seen)?;
        }
        Ok(())
    }

    // Unlinked ordinary chats cannot introduce another name. Look them up
    // together after discovering the reachable identities. For a single
    // literal ID skip JSON parsing on unrelated histories.
    fn attach_chats(
        &mut self,
        tx: &Transaction<'_>,
        root: &Entry,
        names: &BTreeMap<String, Entry>,
        seen: &BTreeSet<String>,
    ) -> rusqlite::Result<()> {
        let mark = names
            .keys()
            .next()
            .filter(|_| names.len() == 1)
            .and_then(|name| root.mark(name));
        let identities = serde_json::to_string(&names.keys().collect::<Vec<_>>())
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let mut chats = tx.prepare_cached(
            "SELECT t.id,json_extract(c.body,'$.conversation.id')
             FROM agents_tasks t JOIN agents_chats c ON c.id=t.id
             WHERE t.project_id IS ?1 AND (?2 IS NULL OR instr(c.body,?2)>0)
               AND json_valid(c.body) AND json_extract(c.body,'$.tool')=?3
               AND json_extract(c.body,'$.conversation.id') IN (SELECT value FROM json_each(?4))
               AND NOT EXISTS (SELECT 1 FROM agents_delegation WHERE parent=c.id)",
        )?;
        let mut rows = chats.query(params![root.project_id, mark, root.tool, identities])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let talk: String = row.get(1)?;
            if !seen.contains(&id)
                && let Some(witness) = names.get(&talk)
                && let Some(other) = Entry::read(tx, &id)?
                && other.matches(witness, &talk)
            {
                self.missing.insert(id);
            }
        }
        Ok(())
    }

    // A pre-grant repair can temporarily hold the family on a zero line.
    // Only replace whole, unused lines with no grants or child reservations.
    // Check all lines before writing so two spent lines always abort together.
    fn spent_line(&self, tx: &Transaction<'_>) -> rusqlite::Result<String> {
        let mut inspect = tx.prepare_cached(
            "SELECT used>0,
               EXISTS (SELECT 1 FROM agents_delegation WHERE line=?1 AND (version<>0 OR enabled<>0))
               OR EXISTS (SELECT 1 FROM agents_children WHERE line=?1)
             FROM agents_lines WHERE line=?1",
        )?;
        let mut spent = None;
        for line in self.lines.keys() {
            let (used, granted) = inspect.query_row([line], |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?))
            })?;
            if used && spent.is_none() {
                spent = Some(line.clone());
            } else if used || granted {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        spent.ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    fn save(mut self, tx: &Transaction<'_>) -> rusqlite::Result<BTreeSet<String>> {
        let mut changed = BTreeSet::new();
        let (line, version) = match self.lines.len() {
            0 if self.missing.len() < 2 => return Ok(changed),
            0 => {
                let line = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO agents_lines(line,used) VALUES (?1,0)", [&line])?;
                (line, 0)
            }
            1 => self
                .lines
                .pop_first()
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?,
            _ => {
                let spent = self.spent_line(tx)?;
                for dormant in self.lines.keys().filter(|line| **line != spent) {
                    let mut relink = tx.prepare_cached(
                        "UPDATE agents_delegation SET line=?1,version=1 WHERE line=?2 RETURNING parent",
                    )?;
                    for id in relink.query_map(params![spent, dormant], |row| row.get(0))? {
                        changed.insert(id?);
                    }
                    forget_unused_line(tx, dormant)?;
                }
                (spent, 1)
            }
        };
        for id in &self.missing {
            link_budget(tx, id, &line, version)?;
        }
        changed.extend(self.missing);
        Ok(changed)
    }

    pub(super) fn continue_from(
        tx: &Transaction<'_>,
        before: &str,
        now: &str,
    ) -> rusqlite::Result<()> {
        let mut family = Self::read(tx, before, Some(now))?;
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
