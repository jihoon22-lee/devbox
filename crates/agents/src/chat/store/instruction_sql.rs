//! The partial index in migration 8 excludes settled instructions. Each
//! query must spell out its condition so SQLite can use the index even
//! when the caller wants only one state. The migration tests check the plans.
macro_rules! pending {
    ($before:literal, $after:literal) => {
        concat!(
            $before,
            " WHERE chat=?1 AND (state='queued' OR state='sending' OR state='unknown' OR state='refused')",
            $after
        )
    };
}

// Both aggregates are zero for settled rows, even if the body cannot be read.
pub(crate) const QUEUE_COUNTS: &str = pending!(
    "SELECT ifnull(sum(state='queued'),0),ifnull(max(state='unknown'),0) FROM agents_instructions",
    ""
);
pub(crate) const UNFINISHED: &str = pending!(
    "SELECT id,place,state,version,hash,body,chat FROM agents_instructions",
    " ORDER BY place"
);
pub(crate) const SENDING: &str = pending!(
    "SELECT EXISTS(SELECT 1 FROM agents_instructions",
    " AND state='sending')"
);
pub(crate) const WITHDRAW: &str = pending!(
    "UPDATE agents_instructions SET state='withdrawn'",
    " AND state='queued'"
);
pub(crate) const PARENT_QUEUED: &str = pending!(
    "SELECT 1 FROM agents_instructions",
    " AND state='queued' AND json_valid(body) AND json_extract(body,'$.byParent')=1"
);
pub(crate) const FIRST_SENDING: &str = pending!(
    "SELECT id FROM agents_instructions",
    " AND state='sending' ORDER BY place LIMIT 1"
);

pub(super) const REPLACE_BODY: &str =
    "INSERT INTO agents_instructions(id,chat,place,state,version,hash,body)
     VALUES(?1,?2,?3,?4,?5,?6,?7)
     ON CONFLICT(id) DO UPDATE SET place=excluded.place,state=excluded.state,
         version=excluded.version,hash=excluded.hash,body=excluded.body
     WHERE agents_instructions.chat=excluded.chat";

pub(super) const UPDATE_STATE: &str =
    "UPDATE agents_instructions SET place=?3,state=?4,version=?5,hash=?6
     WHERE id=?1 AND chat=?2";
