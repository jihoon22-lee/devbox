//! The rows of conversations. Writing goes through `AgentsService::chat_write`.

use super::model::*;
use devbox_harness::{adapter::Saved, model::ChatItemBody};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, types::Type};
use serde::{Serialize, de::DeserializeOwned};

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
    pub stored: StoredInstruction,
}

fn encode<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// The parser's own message can quote the conversation and errors are logged, so it is left out.
fn decode<T: DeserializeOwned>(column: usize, text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|_| {
        let error = std::io::Error::other("unreadable stored instruction");
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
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
pub(super) fn item_row(row: &Row<'_>) -> rusqlite::Result<(ItemRow, u64, usize)> {
    let body = row.get::<_, String>(5).ok();
    let size = body.as_ref().map_or(0, String::len);
    let stored = match body.and_then(|body| serde_json::from_str::<StoredItem>(&body).ok()) {
        Some(stored) => stored,
        None => StoredItem {
            at_ms: 0,
            generation: 0,
            turn: None,
            part: 0,
            item: ChatItemBody::Hidden { name: row.get(3)? },
        },
    };
    let item = ItemRow {
        position: number(row, 0)?,
        key: row.get(1)?,
        open: row.get(4)?,
        stored,
    };
    Ok((item, number(row, 2)?, size))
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

/// Replaces the instruction of this id or adds it, and raises the head.
pub fn put_instruction(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    row: &InstructionRow,
) -> rusqlite::Result<()> {
    let state = encode(&row.state)?;
    tx.execute(
        "INSERT INTO agents_instructions(id,chat,place,state,version,hash,body) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET place=excluded.place,state=excluded.state,version=excluded.version,hash=excluded.hash,body=excluded.body",
        params![
            row.id,
            chat.id,
            row.place,
            state.trim_matches('"'),
            row.version,
            row.hash,
            encode(&row.stored)?,
        ],
    )?;
    chat.record.head += 1;
    Ok(())
}

const INSTRUCTION: &str = "SELECT id,place,state,version,hash,body,chat FROM agents_instructions";

fn instruction_row(row: &Row<'_>) -> rusqlite::Result<InstructionRow> {
    let state: String = row.get(2)?;
    let body: String = row.get(5)?;
    Ok(InstructionRow {
        id: row.get(0)?,
        place: row.get(1)?,
        state: decode(2, &format!("\"{state}\""))?,
        version: row.get(3)?,
        hash: row.get(4)?,
        stored: decode(5, &body)?,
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
