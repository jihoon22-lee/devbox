//! The rows of conversations. Writing goes through `AgentsService::chat_write`.

mod first_send;
pub(crate) use first_send::before_first_send;

use super::apply::process_over;
use super::model::*;
use super::wire::TrustChoice;
use crate::{model::AgentTask, service::now_ms};
use devbox_harness::{
    adapter::{ChatContent, Saved},
    model::ChatItemBody,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, types::Type};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRow {
    pub id: String,
    pub generation: u32,
    pub applied_seq: u64,
    /// The number of the last written item.
    pub change: u64,
    pub record: ChatRecord,
    pub adapter: Option<Saved>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub change: u64,
    pub position: u64,
    pub key: String,
    pub open: bool,
    pub stored: StoredItem,
}

pub enum ReadChat {
    Absent,
    /// The record or the adapter's state cannot be read by this version.
    Unreadable {
        generation: u32,
    },
    Found(Box<ChatRow>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct InstructionRow {
    pub id: String,
    pub place: i64,
    pub state: InstructionState,
    pub version: u32,
    pub hash: String,
    /// `None` when this version cannot read the body, which then stays as it is. A later task
    /// shows such a row with its state and says that its text cannot be read.
    pub stored: Option<StoredInstruction>,
}

fn encode<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn number(row: &Row<'_>, column: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(column)?;
    Ok(value.max(0) as u64)
}

pub fn insert(tx: &Transaction<'_>, chat: &ChatRow) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO agents_chats(id,generation,applied_seq,change,body,adapter) VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            chat.id,
            chat.generation,
            chat.applied_seq as i64,
            chat.change as i64,
            encode(&chat.record)?,
            chat.adapter.as_ref().map(encode).transpose()?,
        ],
    )?;
    Ok(())
}

pub(super) fn update(tx: &Transaction<'_>, chat: &ChatRow) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE agents_chats SET generation=?2,applied_seq=?3,change=?4,body=?5,adapter=?6 WHERE id=?1",
        params![
            chat.id,
            chat.generation,
            chat.applied_seq as i64,
            chat.change as i64,
            encode(&chat.record)?,
            chat.adapter.as_ref().map(encode).transpose()?,
        ],
    )?;
    Ok(())
}

pub fn read(c: &Connection, id: &str) -> rusqlite::Result<ReadChat> {
    c.query_row(
        "SELECT generation,applied_seq,change,body,adapter FROM agents_chats WHERE id=?1",
        [id],
        |row| {
            let generation: u32 = row.get(0)?;
            // A column of another type is as unreadable as text of another shape.
            let record = row
                .get::<_, String>(3)
                .ok()
                .and_then(|body| serde_json::from_str::<ChatRecord>(&body).ok());
            let adapter = match row.get::<_, Option<String>>(4) {
                Ok(None) => Some(None),
                Ok(Some(text)) => serde_json::from_str::<Saved>(&text).ok().map(Some),
                Err(_) => None,
            };
            let (Some(record), Some(adapter)) = (record, adapter) else {
                return Ok(ReadChat::Unreadable { generation });
            };
            Ok(ReadChat::Found(Box::new(ChatRow {
                id: id.to_owned(),
                generation,
                applied_seq: number(row, 1)?,
                change: number(row, 2)?,
                record,
                adapter,
            })))
        },
    )
    .optional()
    .map(|found| found.unwrap_or(ReadChat::Absent))
}

/// The conversation row in generation 0 and its first instruction, `(request id, text)`, which an
/// empty text leaves out. An id that another conversation holds is
/// [`rusqlite::Error::StatementChangedRows`].
pub fn new_chat(
    tx: &Transaction<'_>,
    id: &str,
    record: &ChatRecord,
    first: Option<(&str, &str)>,
) -> rusqlite::Result<()> {
    let mut chat = ChatRow {
        id: id.to_owned(),
        generation: 0,
        applied_seq: 0,
        change: 0,
        record: record.clone(),
        adapter: None,
    };
    insert(tx, &chat)?;
    let Some((instruction, text)) = first.filter(|(_, text)| !text.is_empty()) else {
        return Ok(());
    };
    let content = ChatContent::Text {
        text: text.into(),
        images: vec![],
    };
    let row = InstructionRow {
        id: instruction.into(),
        place: 1,
        state: InstructionState::Queued,
        version: 1,
        hash: content_hash(&content, &SubmitHow::Send)?,
        stored: Some(StoredInstruction {
            by_parent: tx
                .prepare(
                    "SELECT 1 FROM agents_children WHERE task=?1 AND request=?2 AND state='bound'",
                )?
                .exists([id, instruction])?,
            content,
            reason: None,
            at_ms: now_ms(),
            in_tool: false,
            sent_with: None,
            sent_ms: None,
        }),
    };
    put_instruction(tx, &mut chat, &row)?;
    // It goes out ahead of anything sent or reserved while the tool opens.
    chat.record.admit_direct(row);
    update(tx, &chat)
}

impl ChatRecord {
    pub(super) fn admit_direct(&mut self, row: InstructionRow) {
        // Recovery can park it before mark_sending, even on the very first opening.
        if row.stored.is_some_and(|stored| stored.by_parent) {
            self.child_instruction = Some(row.id.clone());
            self.last_child_turn = None;
            self.child_not_sent = None;
        }
        self.direct = Some(row.id);
    }
}

/// What one request number stands for.
pub(super) fn content_hash(content: &ChatContent, how: &SubmitHow) -> rusqlite::Result<String> {
    Ok(format!("{:x}", Sha256::digest(encode(&(content, how))?)))
}

/// Replaces the item of `key`, or adds one at the end. Its position.
pub fn put_item(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    key: &str,
    open: bool,
    item: &StoredItem,
) -> rusqlite::Result<u64> {
    let change = chat.change + 1;
    let kind = item.item.kind();
    let body = encode(item)?;
    let values = params![chat.id, key, change as i64, kind, open, body];
    let replaced = tx
        .prepare_cached(
            "UPDATE agents_items SET change=?3,kind=?4,open=?5,body=?6 WHERE chat=?1 AND key=?2 RETURNING position",
        )?
        .query_row(values, |row| number(row, 0))
        .optional()?;
    let position = match replaced {
        Some(position) => position,
        None => tx
            .prepare_cached(
                "INSERT INTO agents_items(chat,position,key,change,kind,open,body) VALUES(?1,(SELECT ifnull(max(position),0)+1 FROM agents_items WHERE chat=?1),?2,?3,?4,?5,?6) RETURNING position",
            )?
            .query_row(values, |row| number(row, 0))?,
    };
    chat.change = change;
    Ok(position)
}

/// One row of `position,key,change,kind,open,body`, its change and the size of its body.
/// A body this version cannot read is a hidden item of its kind.
pub(crate) fn item_row(row: &Row<'_>) -> rusqlite::Result<(ItemRow, u64, usize)> {
    // Borrow the serialized body until parsing finishes. It can be a megabyte
    // even when a returning reader only needs a few new bytes.
    let body = row.get_ref(5).ok().and_then(|value| value.as_str().ok());
    let size = body.map_or(0, str::len);
    let stored = match body.and_then(|body| serde_json::from_str::<StoredItem>(body).ok()) {
        Some(stored) => stored,
        None => StoredItem {
            tail: None,
            own: false,
            by_parent: false,
            at_ms: 0,
            generation: 0,
            turn: None,
            part: 0,
            item: ChatItemBody::Hidden { name: row.get(3)? },
        },
    };
    let change = number(row, 2)?;
    let item = ItemRow {
        change,
        position: number(row, 0)?,
        key: row.get(1)?,
        open: row.get(4)?,
        stored,
    };
    Ok((item, change, size))
}

/// `open=1` is written out: a bound value cannot use the partial index.
pub(super) const OPEN_ITEMS: &str =
    "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND open=1";

/// In the order on the screen.
pub fn open_items(c: &Connection, id: &str) -> rusqlite::Result<Vec<ItemRow>> {
    let mut statement = c.prepare_cached(OPEN_ITEMS)?;
    let mut items = statement
        .query_map([id], |row| Ok(item_row(row)?.0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    items.sort_by_key(|item| item.position);
    Ok(items)
}

pub fn item(c: &Connection, chat: &str, key: &str) -> rusqlite::Result<Option<ItemRow>> {
    c.prepare_cached(
        "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND key=?2",
    )?
    .query_row([chat, key], |row| Ok(item_row(row)?.0))
    .optional()
}

/// The open requests, in the order on the screen.
pub fn open_requests(c: &Connection, chat: &str) -> rusqlite::Result<Vec<ItemRow>> {
    let mut statement = c.prepare_cached(&format!("{OPEN_ITEMS} AND kind='request'"))?;
    let mut items = statement
        .query_map([chat], |row| Ok(item_row(row)?.0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    items.sort_by_key(|item| item.position);
    Ok(items)
}

/// The text of the last answer of `turn`. Items of no turn, as a subagent's, are passed over.
pub fn last_answer(c: &Connection, chat: &str, turn: &str) -> rusqlite::Result<Option<String>> {
    last_answer_in(c, chat, turn, None)
}

pub(crate) fn last_answer_in(
    c: &Connection,
    chat: &str,
    turn: &str,
    generation: Option<u32>,
) -> rusqlite::Result<Option<String>> {
    let mut statement = c.prepare_cached(
        "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND kind='answer' ORDER BY position DESC",
    )?;
    let mut rows = statement.query([chat])?;
    while let Some(row) = rows.next()? {
        let stored = item_row(row)?.0.stored;
        if let Some(of) = stored.turn {
            return Ok(match stored.item {
                ChatItemBody::Answer { text, .. }
                    if of == turn && generation.is_none_or(|g| g == stored.generation) =>
                {
                    Some(text)
                }
                _ => None,
            });
        }
    }
    Ok(None)
}

/// Remembers the version of a tool that finished an answer. Written only when it is another one.
pub fn tool_worked(
    tx: &Transaction<'_>,
    tool: &str,
    version: &str,
    at_ms: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO agents_tool_worked(tool,version,at_ms) VALUES(?1,?2,?3) ON CONFLICT(tool) DO UPDATE SET version=excluded.version,at_ms=excluded.at_ms WHERE version<>excluded.version",
        params![tool, version, at_ms],
    )?;
    Ok(())
}

/// The last version of a tool that finished an answer on this PC.
pub fn worked(c: &Connection, tool: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT version FROM agents_tool_worked WHERE tool=?1",
        [tool],
        |row| row.get(0),
    )
    .optional()
}

/// Closes an open item and leaves the rest of it as stored. Whether there was one to close.
///
/// For a row whose body cannot be read: [`put_item`] would replace the body with its stand-in.
pub fn close_item(tx: &Transaction<'_>, chat: &mut ChatRow, key: &str) -> rusqlite::Result<bool> {
    let change = chat.change + 1;
    let closed = tx
        .prepare_cached(
            "UPDATE agents_items SET open=0,change=?3 WHERE chat=?1 AND key=?2 AND open=1",
        )?
        .execute(params![chat.id, key, change as i64])?;
    if closed > 0 {
        chat.change = change;
    }
    Ok(closed > 0)
}

/// Replaces the instruction of this id or adds it, and raises the head. A row without `stored`
/// is only changed, and keeps its body. An id of another conversation is an error.
pub fn put_instruction(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    row: &InstructionRow,
) -> rusqlite::Result<()> {
    let state = encode(&row.state)?;
    let state = state.trim_matches('"');
    let written = match &row.stored {
        Some(stored) => tx.execute(
            "INSERT INTO agents_instructions(id,chat,place,state,version,hash,body) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET place=excluded.place,state=excluded.state,version=excluded.version,hash=excluded.hash,body=excluded.body WHERE agents_instructions.chat=excluded.chat",
            params![row.id, chat.id, row.place, state, row.version, row.hash, encode(stored)?],
        )?,
        None => tx.execute(
            "UPDATE agents_instructions SET place=?3,state=?4,version=?5,hash=?6 WHERE id=?1 AND chat=?2",
            params![row.id, chat.id, row.place, state, row.version, row.hash],
        )?,
    };
    if written == 0 {
        return Err(rusqlite::Error::StatementChangedRows(0));
    }
    if chat.record.child_instruction.as_ref() == Some(&row.id)
        && (!row.stored.as_ref().is_some_and(|s| s.by_parent)
            || matches!(
                row.state,
                InstructionState::Accepted
                    | InstructionState::Withdrawn
                    | InstructionState::Refused
            ))
    {
        chat.record.child_instruction = None;
    }
    chat.record.head += 1;
    Ok(())
}

const INSTRUCTION: &str = "SELECT id,place,state,version,hash,body,chat FROM agents_instructions";

fn instruction_row(row: &Row<'_>) -> rusqlite::Result<InstructionRow> {
    let id: String = row.get(0)?;
    let state: String = row.get(2)?;
    // One unreadable body must not take the other instructions with it.
    let stored = row
        .get::<_, String>(5)
        .ok()
        .and_then(|body| serde_json::from_str(&body).ok());
    Ok(InstructionRow {
        place: row.get(1)?,
        state: serde_json::from_str(&format!("\"{state}\"")).map_err(|_| {
            let error = std::io::Error::other(format!("unreadable state of instruction {id}"));
            rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(error))
        })?,
        version: row.get(3)?,
        hash: row.get(4)?,
        stored,
        id,
    })
}

/// The instruction of this id, with its conversation.
pub fn instruction(c: &Connection, id: &str) -> rusqlite::Result<Option<(String, InstructionRow)>> {
    c.query_row(&format!("{INSTRUCTION} WHERE id=?1"), [id], |row| {
        Ok((row.get(6)?, instruction_row(row)?))
    })
    .optional()
}

/// The queued, sending, unconfirmed and refused instructions, by place.
pub fn unfinished(c: &Connection, chat: &str) -> rusqlite::Result<Vec<InstructionRow>> {
    let mut statement = c.prepare(&format!(
        "{INSTRUCTION} WHERE chat=?1 AND state IN ('queued','sending','unknown','refused') ORDER BY place"
    ))?;
    statement.query_map([chat], instruction_row)?.collect()
}

/// How many instructions wait, and whether one is unconfirmed. Reads no body.
pub(super) fn waiting(c: &Connection, chat: &str) -> rusqlite::Result<(u32, bool)> {
    c.query_row(
        "SELECT ifnull(sum(state='queued'),0),ifnull(max(state='unknown'),0) FROM agents_instructions WHERE chat=?1",
        [chat],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

/// Whether an instruction is on its way to the tool.
pub(crate) fn sending(c: &Connection, chat: &str) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_instructions WHERE chat=?1 AND state='sending')",
        [chat],
        |row| row.get(0),
    )
}

/// The conversation's part of the write that closes its task or moves it to a terminal: what waits
/// is taken back, and nothing runs any more, because the processes were ended before. Where that
/// end was not stored yet, nothing may stay open for good: no later write would close it. One that
/// cannot be read closes too: of what waits only the rows' state changes. A command-line task has
/// nothing of it.
pub(crate) fn withdraw(tx: &Transaction<'_>, task: &mut AgentTask) -> rusqlite::Result<bool> {
    let mut reported = false;
    if let Some(chat) = &mut task.chat {
        tx.execute(
            "UPDATE agents_instructions SET state='withdrawn' WHERE chat=?1 AND state='queued'",
            [&task.id],
        )?;
        chat.process = ChatProcess::Off;
        if let ReadChat::Found(mut row) = read(tx, &task.id)?
            && row.record.process != ChatProcess::Off
        {
            // An end that was asked for. The caller has settled the task's state and its alert.
            process_over(tx, &mut row, task.delegated_by.as_deref(), true, now_ms())?;
            reported = row.record.new_child_news;
            row.record.untold = None;
            row.record.head += 1;
            update(tx, &row)?;
        }
        (chat.waiting, chat.unknown) = waiting(tx, &task.id)?;
    }
    Ok(reported)
}

/// What the user answered about the settings files of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FolderAnswer {
    /// Which folder was at the path then (`FolderId`).
    pub inode: String,
    pub answer: TrustChoice,
    pub files: BTreeSet<String>,
}

/// An answer this version cannot read is none: the user is asked.
pub(super) fn folder_answer(
    c: &Connection,
    tool: &str,
    path: &str,
) -> rusqlite::Result<Option<FolderAnswer>> {
    let row = c
        .query_row(
            "SELECT inode,answer,files FROM agents_folder_trust WHERE tool=?1 AND path=?2",
            [tool, path],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(|(inode, answer, files)| {
        let answer = match answer.as_str() {
            "use" => TrustChoice::Use,
            "without" => TrustChoice::Without,
            _ => return None,
        };
        let files = serde_json::from_str(&files).ok()?;
        Some(FolderAnswer {
            inode,
            answer,
            files,
        })
    }))
}

/// Two windows answered the same question differently. Invalidate that
/// answer and ask afresh, so the next explicit choice can resolve the conflict.
pub(super) fn answer_folder(
    tx: &Transaction<'_>,
    tool: &str,
    path: &str,
    now: FolderAnswer,
    multiple: bool,
) -> rusqlite::Result<bool> {
    if multiple
        && let Some(saved) = folder_answer(tx, tool, path)?
        && saved.inode == now.inode
        && saved.files == now.files
        && saved.answer != now.answer
    {
        tx.execute(
            "DELETE FROM agents_folder_trust WHERE tool=?1 AND path=?2",
            [tool, path],
        )?;
        return Ok(false);
    }
    put_folder_answer(tx, tool, path, now)?;
    Ok(true)
}

/// Not a write of a conversation: at a start there is none yet, and the answer is for every task
/// in the folder. Files that were allowed before stay allowed: a project's folder and its work
/// folders would ask in turns otherwise.
pub(super) fn put_folder_answer(
    tx: &Transaction<'_>,
    tool: &str,
    path: &str,
    mut now: FolderAnswer,
) -> rusqlite::Result<()> {
    if let Some(before) = folder_answer(tx, tool, path)?
        && (&before.inode, before.answer, now.answer)
            == (&now.inode, TrustChoice::Use, TrustChoice::Use)
    {
        now.files.extend(before.files);
    }
    let answer = match now.answer {
        TrustChoice::Use => "use",
        TrustChoice::Without => "without",
    };
    tx.execute(
        "INSERT OR REPLACE INTO agents_folder_trust(tool,path,inode,answer,files,answered_ms) VALUES(?1,?2,?3,?4,?5,?6)",
        params![tool, path, now.inode, answer, encode(&now.files)?, now_ms()],
    )?;
    Ok(())
}

/// Compare the whole registered profile name, excluding only the colon and SHA-256 digest.
pub(super) fn drop_registered_answers(
    tx: &Transaction<'_>,
    profile: &str,
    path: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM agents_folder_trust
         WHERE path=?2 AND substr(tool, 1, length(tool) - 64) = ?1 || ':'",
        [profile, path],
    )?;
    Ok(())
}
