//! The items and instructions `apply` writes.

use crate::chat::model::*;
use crate::chat::send_images;
use crate::chat::store::{self as chats, ChatRow, InstructionRow, ItemRow};
use devbox_harness::{
    adapter::ChatContent,
    model::{
        ChatItemBody, ChatOutput, ItemStatus, NoticeCode, NoticeLevel, RequestState, text::clean,
    },
};
use rusqlite::Transaction;

const MAX_REASON: usize = 4 * 1024;

/// A tool's or the host's words as they are stored outside an item.
pub(super) fn bounded(text: &str) -> String {
    let mut text = clean(text);
    text.truncate(text.floor_char_boundary(MAX_REASON));
    text
}

pub(super) fn user_key(instruction: &str) -> String {
    format!("i:{instruction}")
}

/// The item of an instruction that is in the conversation.
pub(in crate::chat) fn user(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    instruction: &str,
    content: ChatContent,
    at_ms: i64,
    turn: Option<String>,
) -> rusqlite::Result<()> {
    let images = send_images::shown(tx, &chat.id, &content)?;
    let text = match content {
        ChatContent::Text { text, .. } => text,
        ChatContent::Command { name, args } => format!("/{name} {args}").trim_end().to_owned(),
    };
    let body = ChatItemBody::User {
        text,
        instruction: Some(instruction.to_owned()),
        images,
    };
    put(tx, chat, &user_key(instruction), false, at_ms, turn, body)
}

fn preparation_key(chat: &ChatRow) -> String {
    format!("g{}:prepare", chat.generation)
}

pub(super) fn is_request(body: &ChatItemBody) -> bool {
    matches!(body, ChatItemBody::Request(_))
}

/// Whether this is a request that waits for the user.
pub(super) fn is_asking(body: &ChatItemBody) -> bool {
    matches!(body, ChatItemBody::Request(request) if request.state == RequestState::Open)
}

pub(super) fn is_answering(body: &ChatItemBody) -> bool {
    matches!(body, ChatItemBody::Request(request) if matches!(request.state, RequestState::Answering { .. }))
}

/// Writes an item. One that replaces an earlier one keeps its time and the number of the last
/// piece of text, or a window would append late pieces a second time.
pub(super) fn put(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    key: &str,
    open: bool,
    at_ms: i64,
    turn: Option<String>,
    mut item: ChatItemBody,
) -> rusqlite::Result<()> {
    let own = if let ChatItemBody::Tool { server, name, .. } = &mut item
        && let Some(open) = &chat.record.open
        && open.generation == chat.generation
        && (server.is_some()
            || chat.record.delegate == crate::delegation::settings::DelegateLink::On)
        && let Some(known) = devbox_harness::delegate::own_tool(server.as_deref(), name, open)
    {
        *name = known.into();
        true
    } else {
        false
    };
    let earlier = chats::item(tx, &chat.id, key)?.map(|row| row.stored);
    let by_parent = match &item {
        ChatItemBody::User {
            instruction: Some(id),
            ..
        } if key == user_key(id) => chats::instruction(tx, id)?.is_some_and(|(owner, row)| {
            owner == chat.id && row.stored.is_some_and(|s| s.by_parent)
        }),
        _ => false,
    };
    let stored = StoredItem {
        tail: None,
        own,
        by_parent,
        at_ms: earlier
            .as_ref()
            .map(|earlier| earlier.at_ms)
            .filter(|&at| at > 0)
            .unwrap_or(at_ms),
        generation: chat.generation,
        turn,
        part: earlier.map_or(0, |earlier| earlier.part),
        item,
    };
    let position = chats::put_item(tx, chat, key, open, &stored)?;
    if !open
        && let ChatItemBody::Plan {
            steps: Some(steps), ..
        } = &stored.item
    {
        crate::plans::reported(tx, &chat.id, chat.generation, position, at_ms, steps)?;
    }
    Ok(())
}

pub(in crate::chat) fn notice(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    at_ms: i64,
    turn: Option<String>,
    level: NoticeLevel,
    code: NoticeCode,
    text: &str,
) -> rusqlite::Result<()> {
    let key = format!("g{}:n{}", chat.generation, chat.change);
    let mut body = ChatItemBody::Notice {
        level,
        code,
        text: clean(text),
    };
    body.bound();
    put(tx, chat, &key, false, at_ms, turn, body)
}

/// Closes an open item; a request not answered becomes void. A body that does not change, as one
/// this version cannot read, is left as stored.
pub(super) fn close(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    mut row: ItemRow,
    status: ItemStatus,
    answered: bool,
) -> rusqlite::Result<()> {
    let before = row.stored.item.clone();
    match &mut row.stored.item {
        ChatItemBody::Request(request) => match std::mem::take(&mut request.state) {
            RequestState::Answering { answer } if answered => {
                request.state = RequestState::Answered { answer };
            }
            state @ RequestState::Answered { .. } => request.state = state,
            // `take` left it `Gone`.
            _ => {}
        },
        body => body.end(status),
    }
    if row.stored.item == before {
        chats::close_item(tx, chat, &row.key)?;
    } else {
        chats::put_item(tx, chat, &row.key, false, &row.stored)?;
    }
    Ok(())
}

/// Appends the pieces the item does not have yet, in one write. Without the item they are lost.
pub(super) fn add_text(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    key: &str,
    pieces: Vec<(u32, String)>,
) -> rusqlite::Result<()> {
    let Some(mut row) = chats::item(tx, &chat.id, key)? else {
        return Ok(());
    };
    if crate::chat::text_resume::append(&mut row, pieces) {
        if matches!(row.stored.item, ChatItemBody::Answer { .. })
            && let Some(turn) = row.stored.turn.as_deref()
            && chat.record.turn.as_ref().is_none_or(|open| open.id != turn)
        {
            crate::delegation::news::recovered(tx, chat, row.stored.generation, turn, key)?;
        }
        chats::put_item(tx, chat, key, row.open, &row.stored)?;
    }
    Ok(())
}

pub(super) fn set_turn(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    key: &str,
    turn: String,
) -> rusqlite::Result<()> {
    let row = chats::item(tx, &chat.id, key)?;
    // Only a readable user item: writing the stand-in would replace the stored body.
    if let Some(mut row) = row.filter(|row| matches!(row.stored.item, ChatItemBody::User { .. })) {
        row.stored.turn = Some(turn);
        chats::put_item(tx, chat, key, row.open, &row.stored)?;
    }
    Ok(())
}

fn preparation(status: ItemStatus, text: String, exit_code: Option<i32>) -> ChatItemBody {
    ChatItemBody::Preparation {
        output: ChatOutput { text, left_out: 0 },
        exit_code,
        status,
    }
}

/// The first line of this generation's preparation; the later ones are added as text.
pub(super) fn open_preparation(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    at_ms: i64,
    line: &[u8],
) -> rusqlite::Result<()> {
    let key = preparation_key(chat);
    if chats::item(tx, &chat.id, &key)?.is_some() {
        return Ok(());
    }
    let text = clean(&String::from_utf8_lossy(line));
    let mut body = preparation(ItemStatus::Running, text, None);
    body.bound();
    put(tx, chat, &key, true, at_ms, None, body)
}

pub(super) fn end_preparation(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    at_ms: i64,
    code: i32,
) -> rusqlite::Result<()> {
    let key = preparation_key(chat);
    let status = if code == 0 {
        ItemStatus::Done
    } else {
        ItemStatus::Failed
    };
    let Some(mut row) = chats::item(tx, &chat.id, &key)? else {
        let body = preparation(status, String::new(), Some(code));
        return put(tx, chat, &key, false, at_ms, None, body);
    };
    if let ChatItemBody::Preparation { exit_code, .. } = &mut row.stored.item {
        *exit_code = Some(code);
        row.stored.item.end(status);
        chats::put_item(tx, chat, &key, false, &row.stored)?;
    } else {
        chats::close_item(tx, chat, &key)?;
    }
    Ok(())
}

/// Puts an instruction of this conversation into `state`. Its earlier state and stored body, or
/// `None` when there is none or it is there already.
pub(super) fn move_instruction(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    id: &str,
    state: InstructionState,
    reason: Option<String>,
    at_ms: i64,
) -> rusqlite::Result<Option<(InstructionState, Option<StoredInstruction>)>> {
    let Some((of, mut row)) = chats::instruction(tx, id)? else {
        return Ok(None);
    };
    if of != chat.id || row.state == state {
        return Ok(None);
    }
    let before = row.state;
    let state = crate::chat::workflow::delivery_state(tx, id, state)?;
    row.state = state;
    if let Some(stored) = &mut row.stored {
        // One given back is in no line of the tool any more.
        stored.in_tool &= !matches!(state, InstructionState::Queued | InstructionState::Refused);
        stored.reason = reason;
        stored.at_ms = at_ms;
    }
    chats::put_instruction(tx, chat, &row)?;
    Ok(Some((before, row.stored)))
}

/// An instruction still being sent can no longer be confirmed. Whether there was one. One in the
/// tool's own line outlives a turn, and is lost only with the process (`gone`).
pub(super) fn unconfirm_sending(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    at_ms: i64,
    gone: bool,
) -> rusqlite::Result<bool> {
    let sending: Vec<InstructionRow> = chats::unfinished(tx, &chat.id)?
        .into_iter()
        .filter(|row| row.state == InstructionState::Sending)
        .filter(|row| gone || !row.stored.as_ref().is_some_and(|stored| stored.in_tool))
        .collect();
    for row in &sending {
        move_instruction(tx, chat, &row.id, InstructionState::Unknown, None, at_ms)?;
    }
    Ok(!sending.is_empty())
}
