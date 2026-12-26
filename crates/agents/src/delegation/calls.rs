//! A call survives a lost connection. Only its first receipt may do work.
use super::{
    seats::{self, Caller},
    text,
};
use crate::chat::store::{self as chats, ChatRow, ReadChat};
use crate::service::now_ms;
use devbox_harness::delegate::Asked;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Reply {
    pub text: String,
    pub error: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gave: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<(u32, Option<String>, super::result::ChildState)>,
}

pub(crate) enum AskedAs {
    New(Caller),
    Again(Option<Reply>),
    Other(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    Off,
    Stopped,
    NoTurn,
    Restarted,
}

impl Why {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Off => text::OFF,
            Self::Stopped => text::STOPPED,
            Self::NoTurn => text::NO_TURN,
            Self::Restarted => {
                "Devbox was restarted before this was done. Nothing was done. You may ask once more."
            }
        }
    }
}

fn encode(value: &impl Serialize) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

pub(crate) fn pending(
    tx: &Transaction<'_>,
    parent: &str,
    generation: u32,
    call: &str,
) -> rusqlite::Result<Option<Reply>> {
    let sql = "SELECT body FROM agents_calls
               WHERE parent=?1 AND generation=?2 AND call=?3 AND state='answered'";
    let body = tx
        .query_row(sql, params![parent, generation, call], |row| {
            Ok(row
                .get_ref(0)?
                .as_bytes()
                .ok()
                .and_then(|b| serde_json::from_slice::<Reply>(b).ok()))
        })
        .optional()?;
    let Some(body) = body else { return Ok(None) };
    if body.is_some() {
        return Ok(body);
    }
    // Keep the key and digest. Neither a receipt nor a retry can now consume news.
    let reply = Reply {
        text: "The stored answer could not be read. The outcome is uncertain.".into(),
        error: true,
        gave: None,
        status: None,
    };
    tx.execute("UPDATE agents_calls SET body=?4 WHERE parent=?1 AND generation=?2 AND call=?3 AND state='answered'",params![parent,generation,call,encode(&reply)?])?;
    Ok(Some(reply))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Grant {
    Waiting(u32),
    From(u64),
}

pub(super) fn renew(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    version: u32,
) -> rusqlite::Result<()> {
    if chat
        .record
        .open
        .as_ref()
        .is_some_and(|o| o.delegate.is_some())
    {
        end_turn(tx, chat, Why::Off)?;
        chat.record.grant = Some(Grant::Waiting(version));
    }
    chat.record.announce = true;
    Ok(())
}

#[cfg(test)]
pub(crate) fn asked(
    tx: &Transaction<'_>,
    parent: &ChatRow,
    asked: &Asked,
) -> rusqlite::Result<AskedAs> {
    asked_at(tx, parent, asked, 0)
}

pub(crate) fn asked_at(
    tx: &Transaction<'_>,
    parent: &ChatRow,
    asked: &Asked,
    seq: u64,
) -> rusqlite::Result<AskedAs> {
    let id = &parent.id;
    let generation = parent.generation;
    let call = &asked.call;
    let hash = format!(
        "{:x}",
        Sha256::digest(encode(&(&asked.name, &asked.arguments))?)
    );
    let previous = tx
        .query_row(
            "SELECT hash FROM agents_calls WHERE parent=?1 AND generation=?2 AND call=?3",
            params![id, generation, call],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if let Some(previous) = previous {
        return if hash == previous {
            Ok(AskedAs::Again(pending(tx, id, generation, call)?))
        } else {
            tracing::warn!(%call,"a delegation call changed");
            Ok(AskedAs::Other(text::UNREADABLE))
        };
    }
    let turn = parent.record.turn.as_ref().map(|t| &t.id);
    // Host numbers need not sort in receipt order (in particular, omp's).
    tx.execute(
        "INSERT INTO agents_calls(parent,generation,call,turn,hash,state,body)
        SELECT ?1,?2,?3,?4,?5,'asked',json_object('name',?6,'arguments',?7,'turnUntil',?8,'serial',
          coalesce(max(json_extract(body,'$.serial')),0)+1)
        FROM agents_calls WHERE parent=?1 AND generation=?2 AND state='asked'",
        params![
            id,
            generation,
            call,
            turn,
            hash,
            asked.name,
            asked.arguments,
            turn.is_none()
                .then(|| now_ms() + super::CONNECT.as_millis() as i64)
        ],
    )?;
    let from = Caller {
        parent: id.clone(),
        generation,
        call: call.clone(),
        turn: turn.cloned().unwrap_or_default(),
    };
    let changes = matches!(
        asked.name.as_str(),
        "start_child" | "send_child" | "stop_child"
    );
    let why = if parent.record.stopping.is_some() {
        Why::Stopped
    } else if turn.is_none() && (parent.record.awaiting_turn.is_none() || parent.record.lost_turn) {
        Why::NoTurn
    } else if changes
        && !tx
            .prepare_cached("SELECT 1 FROM agents_delegation WHERE parent=?1 AND enabled=1")?
            .exists([id])?
    {
        // A call received while off cannot wait for the next grant.
        Why::Off
    } else if changes
        && parent.record.grant.is_some_and(|g| match g {
            Grant::Waiting(_) => true,
            Grant::From(first) => seq < first,
        })
    {
        refuse(
            tx,
            &from,
            "Delegation is not ready yet. Nothing was done. Try again.",
        )?;
        return Ok(AskedAs::Again(pending(tx, id, generation, call)?));
    } else {
        return Ok(AskedAs::New(from));
    };
    refuse(tx, &from, why.text())?;
    Ok(AskedAs::Again(pending(tx, id, generation, call)?))
}

pub(crate) fn opened_turn(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    turn: &str,
) -> rusqlite::Result<()> {
    let parent = &chat.id;
    let generation = chat.generation;
    let expired = tx
        .prepare(
            "SELECT call FROM agents_calls WHERE parent=?1 AND generation=?2
        AND turn IS NULL AND state='asked' AND coalesce(json_extract(body,'$.turnUntil'),0)<=?3",
        )?
        .query_map(params![parent, generation, now_ms()], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in expired {
        let from = Caller {
            parent: parent.clone(),
            generation,
            call,
            turn: String::new(),
        };
        refuse(tx, &from, text::NO_TURN)?;
        chat.record.tells.push(from.call);
    }
    tx.execute(
        "UPDATE agents_calls SET turn=?3 WHERE parent=?1 AND generation=?2
        AND turn IS NULL AND state='asked'",
        params![parent, generation, turn],
    )?;
    Ok(())
}

pub(crate) enum Claim {
    Wait,
    WaitTurn(std::time::Duration),
    Expired,
    Done,
    Ready(Asked),
}

pub(crate) fn claim(tx: &Transaction<'_>, from: &mut Caller) -> rusqlite::Result<Claim> {
    let sql="SELECT turn,json_extract(body,'$.name'),json_extract(body,'$.arguments'),
        json_extract(body,'$.serial'),coalesce(json_extract(body,'$.turnUntil'),0) FROM agents_calls WHERE parent=?1 AND generation=?2 AND call=?3
        AND state='asked' AND json_extract(body,'$.claimed') IS NULL
        AND json_extract(body,'$.deferred') IS NULL";
    let row = tx
        .query_row(sql, params![from.parent, from.generation, from.call], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .optional()?;
    let Some((turn, name, arguments, serial, until)) = row else {
        return Ok(Claim::Done);
    };
    let Some(turn) = turn else {
        let left = until.saturating_sub(now_ms());
        if left <= 0 {
            refuse(tx, from, text::NO_TURN)?;
            return Ok(Claim::Expired);
        }
        return Ok(Claim::WaitTurn(
            std::time::Duration::from_millis(left as u64).min(super::CONNECT),
        ));
    };
    let before = "SELECT 1 FROM agents_calls WHERE parent=?1 AND generation=?2 AND state='asked'
        AND json_extract(body,'$.name') IN ('start_child','send_child','stop_child')
        AND json_extract(body,'$.deferred') IS NULL AND json_extract(body,'$.serial')<?3";
    if matches!(name.as_str(), "start_child" | "stop_child" | "send_child")
        && tx
            .prepare(before)?
            .exists(params![from.parent, from.generation, serial])?
    {
        return Ok(Claim::Wait);
    }
    from.turn = turn;
    tx.execute("UPDATE agents_calls SET body=json_set(body,'$.claimed',1) WHERE parent=?1 AND generation=?2 AND call=?3",
        params![from.parent,from.generation,from.call])?;
    Ok(Claim::Ready(Asked {
        call: from.call.clone(),
        name,
        arguments,
    }))
}

pub(crate) fn waiting(tx: &Transaction<'_>, from: &Caller) -> rusqlite::Result<bool> {
    tx.prepare(
        "SELECT 1 FROM agents_calls WHERE parent=?1 AND generation=?2 AND call=?3 AND state='asked'
         AND json_extract(body,'$.deferred') IS NULL",
    )?
    .exists(params![from.parent, from.generation, from.call])
}

/// A failed claim has no effect to recover. A competing claimant, if any,
/// owns both the effect and the answer.
pub(super) fn fail_unclaimed(tx: &Transaction<'_>, from: &Caller) -> rusqlite::Result<bool> {
    let free = tx
        .prepare(
            "SELECT 1 FROM agents_calls WHERE parent=?1 AND generation=?2
        AND call=?3 AND state='asked' AND json_extract(body,'$.claimed') IS NULL
        AND json_extract(body,'$.deferred') IS NULL",
        )?
        .exists(params![from.parent, from.generation, from.call])?;
    if !free {
        return Ok(false);
    }
    refuse(tx, from, text::NOT_STARTED)
}

/// An answer the database kept refusing must not block later writes. Keep
/// the call key and arguments so startup can settle it from the effect.
pub(super) fn defer(tx: &Transaction<'_>, from: &Caller, claimed: bool) -> rusqlite::Result<()> {
    let changed = tx.execute(
        "UPDATE agents_calls SET body=json_set(body,'$.deferred',1)
         WHERE parent=?1 AND generation=?2 AND call=?3 AND state='asked'
         AND json_extract(body,'$.deferred') IS NULL
         AND (json_extract(body,'$.claimed') IS NOT NULL)=?4",
        params![from.parent, from.generation, from.call, claimed],
    )?;
    if changed != 0 {
        for number in held(tx, &from.parent, from.generation, Some(&from.call))? {
            seats::give_back(tx, &from.parent, Some(number))?;
        }
    }
    Ok(())
}

pub(crate) fn request_id(from: &Caller) -> String {
    format!(
        "delegate-{}-{}-{}",
        from.generation,
        from.call,
        from.parent.chars().take(8).collect::<String>()
    )
}

pub(crate) fn answered(
    tx: &Transaction<'_>,
    from: &Caller,
    mut reply: Reply,
) -> rusqlite::Result<bool> {
    if reply.error {
        reply
            .text
            .truncate(reply.text.floor_char_boundary(super::RESULT));
    }
    Ok(tx.execute(
        "UPDATE agents_calls SET state='answered',body=?4
        WHERE parent=?1 AND generation=?2 AND call=?3 AND state='asked'",
        params![from.parent, from.generation, from.call, encode(&reply)?],
    )? == 1)
}

pub(crate) fn answer(tx: &Transaction<'_>, from: &Caller, text: &str) -> rusqlite::Result<bool> {
    answered(
        tx,
        from,
        Reply {
            text: text.into(),
            error: false,
            gave: None,
            status: None,
        },
    )
}

fn refuse(tx: &Transaction<'_>, from: &Caller, text: &str) -> rusqlite::Result<bool> {
    answered(
        tx,
        from,
        Reply {
            text: text.into(),
            error: true,
            gave: None,
            status: None,
        },
    )
}

pub(crate) fn over(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    generation: u32,
    call: Option<&str>,
) -> rusqlite::Result<()> {
    let parent = &chat.id;
    tx.execute(
        "UPDATE agents_calls SET state='over',body='{}' WHERE parent=?1 AND generation=?2
        AND (?3 IS NULL OR call=?3) AND state IN ('asked','answered')",
        params![parent, generation, call],
    )?;
    for number in held(tx, parent, generation, call)? {
        chat.record.announce |= seats::give_back(tx, parent, Some(number))? != 0;
    }
    Ok(())
}

fn held(
    tx: &Transaction<'_>,
    parent: &str,
    generation: u32,
    call: Option<&str>,
) -> rusqlite::Result<Vec<u32>> {
    let sql="SELECT number FROM agents_children WHERE parent=?1 AND state='held'
        AND json_extract(body,'$.generation')=?2 AND (?3 IS NULL OR json_extract(body,'$.call')=?3)";
    tx.prepare(sql)?
        .query_map(params![parent, generation, call], |r| r.get(0))?
        .collect()
}

pub(crate) fn told(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    generation: u32,
    call: &str,
) -> rusqlite::Result<()> {
    let parent = &chat.id;
    let Some(reply) = pending(tx, parent, generation, call)? else {
        return Ok(());
    };
    if let Some(id) = reply.gave {
        chat.record.announce |= super::news::take(tx, parent, id)?;
    }
    if let Some((number, task, state)) = reply.status {
        tx.execute(
            "UPDATE agents_children SET body=json_set(body,'$.told',?3)
             WHERE parent=?1 AND number=?2 AND state<>'returned' AND task IS ?4",
            params![parent, number, state.label(), task],
        )?;
    }
    tx.execute(
        "UPDATE agents_calls SET state='told',body='{}'
        WHERE parent=?1 AND generation=?2 AND call=?3 AND state='answered'",
        params![parent, generation, call],
    )?;
    Ok(())
}

pub(super) fn effect(
    tx: &Transaction<'_>,
    from: &Caller,
    name: &str,
    arguments: &str,
) -> rusqlite::Result<Option<String>> {
    match name {
        "start_child" => {
            let sql="SELECT number,json_extract(body,'$.confirmed.pair.name'),json_extract(body,'$.agent')
                FROM agents_children WHERE parent=?1 AND state='bound'
                AND json_extract(body,'$.generation')=?2 AND json_extract(body,'$.call')=?3";
            tx.query_row(sql, params![from.parent, from.generation, from.call], |r| {
                let name: String = r.get(1)?;
                let agent: String = r.get(2)?;
                Ok(text::started(r.get(0)?, &name, &agent))
            })
            .optional()
        }
        "send_child" | "stop_child" => {
            let Ok(args) = text::parse(name, arguments) else {
                return Ok(None);
            };
            let Some(number) = text::number(&args.child) else {
                return Ok(None);
            };
            let Some(id) = super::result::child(tx, &from.parent, number)? else {
                return Ok(None);
            };
            if name == "stop_child" {
                return Ok(super::stop::pending(tx, &id)?.then(|| "Stopping.".into()));
            }
            let sent = chats::instruction(tx, &request_id(from))?
                .is_some_and(|(chat, row)| chat == id && row.stored.is_some_and(|s| s.by_parent));
            Ok(sent.then(|| "Sent.".into()))
        }
        _ => Ok(None),
    }
}

pub(crate) fn settle(
    tx: &Transaction<'_>,
    parent: &str,
    generation: u32,
    why: Why,
) -> rusqlite::Result<Vec<String>> {
    let mut tells = vec![];
    let sql = "SELECT call,turn,coalesce(json_extract(body,'$.name'),''),
        coalesce(json_extract(body,'$.arguments'),'') FROM agents_calls
        WHERE parent=?1 AND generation=?2 AND state='asked'
        AND (?3 OR json_extract(body,'$.deferred') IS NULL)";
    let rows = tx
        .prepare(sql)?
        .query_map(params![parent, generation, why == Why::Restarted], |r| {
            let from = Caller {
                parent: parent.into(),
                generation,
                call: r.get(0)?,
                turn: r.get::<_, Option<_>>(1)?.unwrap_or_default(),
            };
            Ok((from, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (from, name, arguments) in rows {
        if why == Why::Off && !matches!(name.as_str(), "start_child" | "send_child" | "stop_child")
        {
            continue;
        }
        if why == Why::Restarted && matches!(name.as_str(), "list_targets" | "child_status") {
            tx.execute("UPDATE agents_calls SET body=json_remove(body,'$.claimed','$.deferred') WHERE parent=?1 AND generation=?2 AND call=?3",
                params![parent,generation,from.call])?;
            continue;
        }
        if let Some(done) = effect(tx, &from, &name, &arguments)? {
            answer(tx, &from, &done)?;
        } else {
            refuse(tx, &from, why.text())?;
        }
        tells.push(from.call);
    }
    for number in held(tx, parent, generation, None)? {
        seats::give_back(tx, parent, Some(number))?;
    }
    Ok(tells)
}

pub(crate) fn end_turn(tx: &Transaction<'_>, chat: &mut ChatRow, why: Why) -> rusqlite::Result<()> {
    chat.record.announce |= !held(tx, &chat.id, chat.generation, None)?.is_empty();
    let tells = settle(tx, &chat.id, chat.generation, why)?;
    chat.record.tells.extend(tells);
    Ok(())
}

pub(crate) fn restore(tx: &Transaction<'_>) -> rusqlite::Result<Vec<Caller>> {
    let all = tx
        .prepare("SELECT DISTINCT parent,generation FROM agents_calls WHERE state='asked'")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (parent, generation) in all {
        settle(tx, &parent, generation, Why::Restarted)?;
        let open = match chats::read(tx, &parent)? {
            ReadChat::Found(chat) if chat.generation == generation => {
                chat.record.turn.is_some() || chat.record.awaiting_turn.is_some()
            }
            _ => false,
        };
        if !open {
            settle(tx, &parent, generation, Why::NoTurn)?;
        }
    }
    tx.prepare("SELECT parent,generation,call,turn FROM agents_calls WHERE state='asked'")?
        .query_map([], |r| {
            Ok(Caller {
                parent: r.get(0)?,
                generation: r.get(1)?,
                call: r.get(2)?,
                turn: r.get::<_, Option<_>>(3)?.unwrap_or_default(),
            })
        })?
        .collect()
}
