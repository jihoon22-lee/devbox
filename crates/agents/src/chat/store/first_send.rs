use super::{ChatProcess, INSTRUCTION, InstructionState, ReadChat, instruction_row, read};
use rusqlite::Connection;

/// Positive evidence that the initial launch can be cancelled. An unreadable
/// instruction, even one still marked queued, cannot attest to delivery.
pub(crate) fn before_first_send(c: &Connection, id: &str) -> rusqlite::Result<bool> {
    let ReadChat::Found(chat) = read(c, id)? else {
        return Ok(false);
    };
    let record = chat.record;
    if chat.generation > 1
        || !matches!(record.process, ChatProcess::Starting | ChatProcess::On)
        || record.sends != 0
        || record.turn.is_some()
        || record.awaiting_turn.is_some()
    {
        return Ok(false);
    }
    let mut statement = c.prepare(&format!("{INSTRUCTION} WHERE chat=?1"))?;
    let mut rows = statement.query([id])?;
    while let Some(row) = rows.next()? {
        let row = instruction_row(row)?;
        if !matches!(
            row.state,
            InstructionState::Queued | InstructionState::Withdrawn
        ) || !row
            .stored
            .is_some_and(|s| !s.in_tool && s.sent_ms.is_none() && s.sent_with.is_none())
        {
            return Ok(false);
        }
    }
    Ok(true)
}
