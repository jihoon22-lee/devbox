use crate::{RunOwner, ScheduleOutcome, schedule_model::ScheduleClaim};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, HashSet};

pub const MIGRATION_3: &str = "
CREATE TABLE runtime_schedule_state (
 project_id TEXT NOT NULL REFERENCES projects_projects(id) ON DELETE CASCADE,
 id TEXT NOT NULL, definition TEXT NOT NULL, cursor_ms INTEGER NOT NULL,
 trust_notified INTEGER NOT NULL DEFAULT 0, approval_stamp TEXT NOT NULL, PRIMARY KEY(project_id,id)
);
CREATE TABLE runtime_schedule_claims (
 project_id TEXT NOT NULL REFERENCES projects_projects(id) ON DELETE CASCADE,
 schedule_id TEXT NOT NULL, at_ms INTEGER NOT NULL, task TEXT NOT NULL,
 result TEXT NOT NULL, run_id TEXT, notified INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(project_id,schedule_id,at_ms)
);";
// Older rows recorded only a flag. Keep the range of possible first skips
// after the last different target or execution. An interrupted claim without
// a run and a missed-only skip both leave the notice open.
pub const MIGRATION_5: &str = r#"
ALTER TABLE runtime_schedule_state ADD COLUMN trust_notice_at_ms INTEGER;
ALTER TABLE runtime_schedule_state ADD COLUMN legacy_notice_until_ms INTEGER;
UPDATE runtime_schedule_state AS s SET (trust_notice_at_ms,legacy_notice_until_ms) = (
    SELECT min(c.at_ms),max(c.at_ms) FROM runtime_schedule_claims c
    WHERE c.project_id=s.project_id AND c.schedule_id=s.id
      AND c.result='"skippedTrust"' AND c.task=json_extract(s.definition,'$.def.task')
      AND c.at_ms > coalesce((
          SELECT max(p.at_ms) FROM runtime_schedule_claims p
          WHERE p.project_id=s.project_id AND p.schedule_id=s.id
            AND (p.task<>json_extract(s.definition,'$.def.task')
                 OR (p.result NOT IN ('"skippedTrust"','"skippedMissed"')
                     AND NOT (p.result='"claimed"' AND p.run_id IS NULL)))
      ), -9223372036854775808)
) WHERE s.trust_notified=1 AND json_valid(s.definition);
ALTER TABLE runtime_schedule_state DROP COLUMN trust_notified;
CREATE INDEX runtime_schedule_pending ON runtime_schedule_state(project_id,id)
 WHERE trust_notice_at_ms IS NOT NULL;
"#;

pub(crate) fn pending_projects(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare(
        "SELECT DISTINCT project_id FROM runtime_schedule_state
         WHERE trust_notice_at_ms IS NOT NULL AND project_id IS NOT NULL ORDER BY project_id",
    )?
    .query_map([], |r| r.get(0))?
    .collect()
}

pub(crate) struct Pending {
    pub definition: String,
    pub at: i64,
}

pub(crate) fn pending(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    stamp: &str,
    approved_ms: Option<i64>,
) -> rusqlite::Result<BTreeMap<String, Pending>> {
    // Only ambiguous pre-upgrade rows need an indexed seek. A RunOnce skip
    // can have an occurrence before approval, so keep the fallback if the
    // entire range predates it. Later skips must never change the recovered ID.
    tx.prepare(
        r#"SELECT s.id,s.definition,coalesce(
             CASE WHEN s.trust_notice_at_ms < ?3 AND ?3 <= s.legacy_notice_until_ms THEN (
                SELECT c.at_ms FROM runtime_schedule_claims c
                WHERE c.owner=s.owner AND c.schedule_id=s.id
                  AND c.at_ms BETWEEN ?3 AND s.legacy_notice_until_ms AND c.result='"skippedTrust"'
                ORDER BY c.at_ms LIMIT 1
             ) END, s.trust_notice_at_ms)
           FROM runtime_schedule_state s
           WHERE s.owner=?1 AND s.approval_stamp=?2 AND s.trust_notice_at_ms IS NOT NULL"#,
    )?
    .query_map(params![owner.key(), stamp, approved_ms], |r| {
        Ok((
            r.get(0)?,
            Pending {
                definition: r.get(1)?,
                at: r.get(2)?,
            },
        ))
    })?
    .collect()
}

#[derive(Clone)]
pub(crate) struct Rejection {
    pub stamp: String,
    pub expected: State,
}

#[derive(Clone)]
pub(crate) struct State {
    pub definition: String,
    pub cursor: i64,
    pub notice_at: Option<i64>,
    /// The digest of the notice for a personal schedule.
    pub approval_stamp: String,
    /// Only a personal schedule has one: what the user confirmed.
    pub confirmed: Option<String>,
}
pub(crate) fn state(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    id: &str,
) -> rusqlite::Result<Option<State>> {
    tx.query_row(
        "SELECT definition,cursor_ms,trust_notice_at_ms,approval_stamp,confirmed_digest
         FROM runtime_schedule_state WHERE owner=?1 AND id=?2",
        params![owner.key(), id],
        |r| {
            Ok(State {
                definition: r.get(0)?,
                cursor: r.get(1)?,
                notice_at: r.get(2)?,
                approval_stamp: r.get(3)?,
                confirmed: r.get(4)?,
            })
        },
    )
    .optional()
}
pub(crate) fn establish(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    id: &str,
    definition: &str,
    now: i64,
    approval_stamp: &str,
    keep_notice: bool,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO runtime_schedule_state(owner,project_id,id,definition,cursor_ms,approval_stamp)
         VALUES(?1,?7,?2,?3,?4,?5) ON CONFLICT(owner,id) DO UPDATE SET
           definition=excluded.definition,cursor_ms=excluded.cursor_ms,
           trust_notice_at_ms=CASE WHEN ?6 THEN runtime_schedule_state.trust_notice_at_ms END,
           legacy_notice_until_ms=CASE WHEN ?6 THEN runtime_schedule_state.legacy_notice_until_ms END,
           approval_stamp=excluded.approval_stamp",
        params![
            owner.key(),
            id,
            definition,
            now,
            approval_stamp,
            keep_notice,
            owner.project_id()
        ],
    )?;
    Ok(())
}
/// The user confirmed a personal schedule. Its times count from now on.
pub(crate) fn confirm(
    tx: &Transaction<'_>,
    id: &str,
    definition: &str,
    now: i64,
    digest: &str,
) -> rusqlite::Result<()> {
    let owner = RunOwner::Personal;
    establish(tx, &owner, id, definition, now, digest, false)?;
    tx.execute(
        "UPDATE runtime_schedule_state SET confirmed_digest=?3 WHERE owner=?1 AND id=?2",
        params![owner.key(), id, digest],
    )?;
    Ok(())
}
pub(crate) fn claim(
    tx: &Transaction<'_>,
    claim: &ScheduleClaim,
    definition: &str,
    cursor: i64,
    through: i64,
    outcome: ScheduleOutcome,
) -> rusqlite::Result<bool> {
    let owner = RunOwner::of(claim.project_id.as_deref());
    let changed=tx.execute("UPDATE runtime_schedule_state SET cursor_ms=?1 WHERE owner=?2 AND id=?3 AND definition=?4 AND cursor_ms=?5", params![through,owner.key(),claim.schedule_id,definition,cursor])?;
    if changed == 0 {
        return Ok(false);
    }
    tx.execute("INSERT OR IGNORE INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result) VALUES(?1,?2,?3,?4,?5,?6)",params![owner.key(),owner.project_id(),claim.schedule_id,claim.at,claim.task,encode(outcome)]) .map(|n| n != 0)
}
fn encode(outcome: ScheduleOutcome) -> String {
    serde_json::to_string(&outcome).expect("schedule result")
}
pub(crate) fn last(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    id: &str,
    task: &str,
) -> rusqlite::Result<Option<(i64, ScheduleOutcome, Option<String>)>> {
    tx.query_row("SELECT at_ms,result,run_id FROM runtime_schedule_claims WHERE owner=?1 AND schedule_id=?2 AND task=?3 ORDER BY at_ms DESC LIMIT 1",params![owner.key(),id,task],|r| {
        let text:String=r.get(1)?;
        let outcome=serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(1,rusqlite::types::Type::Text,Box::new(e)))?;
        Ok((r.get(0)?,outcome,r.get(2)?))
    }).optional()
}
/// Returns (changed, notify). The marker and result commit together.
/// Only claimed/running are mutable; success, failure, stopped, unknown and skips are terminal.
pub(crate) fn finish(
    tx: &Transaction<'_>,
    claim: &ScheduleClaim,
    outcome: ScheduleOutcome,
    run: Option<&str>,
) -> rusqlite::Result<(bool, bool)> {
    let owner = RunOwner::of(claim.project_id.as_deref());
    let changed=tx.execute("UPDATE runtime_schedule_claims SET result=?1,run_id=COALESCE(?2,run_id) WHERE owner=?3 AND schedule_id=?4 AND at_ms=?5 AND task=?6 AND (run_id IS NULL OR ?2 IS NULL OR run_id=?2) AND result IN ('\"claimed\"','\"running\"')",params![encode(outcome),run,owner.key(),claim.schedule_id,claim.at,claim.task])?;
    if changed == 0 {
        return Ok((false, false));
    }
    if outcome == ScheduleOutcome::Failed {
        return tx.execute("UPDATE runtime_schedule_claims SET notified=1 WHERE owner=?1 AND schedule_id=?2 AND at_ms=?3 AND notified=0",params![owner.key(),claim.schedule_id,claim.at]).map(|n|(true,n!=0));
    }
    Ok((true, false))
}

/// Capture only startup candidates, before scheduling resumes. A retry must
/// not settle a different occurrence, or one since attached to a real run.
pub(crate) struct Open {
    claim: ScheduleClaim,
    run: Option<String>,
    result: String,
}
pub(crate) fn open_claims(tx: &Transaction<'_>) -> rusqlite::Result<Vec<Open>> {
    tx.prepare(
        r#"SELECT project_id,schedule_id,task,at_ms,run_id,result FROM runtime_schedule_claims
           WHERE result IN ('"claimed"','"running"') AND NOT EXISTS (
             SELECT 1 FROM runtime_runs r WHERE r.id=runtime_schedule_claims.run_id
               AND r.live=1 AND r.owner=runtime_schedule_claims.owner
               AND json_extract(r.body,'$.schedule.schedule_id')=runtime_schedule_claims.schedule_id
               AND json_extract(r.body,'$.schedule.at')=runtime_schedule_claims.at_ms
               AND json_extract(r.body,'$.schedule.task')=runtime_schedule_claims.task)"#,
    )?
    .query_map([], |r| {
        Ok(Open {
            claim: ScheduleClaim {
                project_id: r.get(0)?,
                schedule_id: r.get(1)?,
                task: r.get(2)?,
                at: r.get(3)?,
            },
            run: r.get(4)?,
            result: r.get(5)?,
        })
    })?
    .collect()
}
pub(crate) fn settle_open(
    tx: &Transaction<'_>,
    candidates: &[Open],
) -> rusqlite::Result<HashSet<RunOwner>> {
    let mut owners = HashSet::new();
    let mut update=tx.prepare("UPDATE runtime_schedule_claims SET result=?1 WHERE owner=?2 AND schedule_id=?3 AND at_ms=?4 AND task=?5 AND run_id IS ?6 AND result=?7 AND NOT EXISTS (SELECT 1 FROM runtime_runs r WHERE r.id=?6 AND r.owner=?2 AND r.live=1 AND json_extract(r.body,'$.schedule.schedule_id')=?3 AND json_extract(r.body,'$.schedule.at')=?4 AND json_extract(r.body,'$.schedule.task')=?5)")?;
    for candidate in candidates {
        let c = &candidate.claim;
        let owner = RunOwner::of(c.project_id.as_deref());
        if update.execute(params![
            encode(ScheduleOutcome::Unknown),
            owner.key(),
            c.schedule_id,
            c.at,
            c.task,
            candidate.run,
            candidate.result
        ])? != 0
        {
            owners.insert(owner);
        }
    }
    Ok(owners)
}

/// The scan might predate a reapproval and subsequent edit. Publish once
/// for the consent record observed by the actual rejection, in the same
/// transaction that moved this occurrence to its terminal state. A personal
/// schedule confirmed since that rejection needs none.
pub(crate) fn mark_trust_notice(
    tx: &Transaction<'_>,
    claim: &ScheduleClaim,
    rejection: &Rejection,
) -> rusqlite::Result<bool> {
    let expected = &rejection.expected;
    tx.execute(
        "UPDATE runtime_schedule_state SET trust_notice_at_ms=?3,approval_stamp=?4,
            legacy_notice_until_ms=NULL
         WHERE owner=?1 AND id=?2 AND (trust_notice_at_ms IS NULL OR (trust_notice_at_ms<?3 AND approval_stamp<>?4))
           AND confirmed_digest IS NOT ?4 AND definition=?5 AND approval_stamp=?6
           AND confirmed_digest IS ?7 AND cursor_ms=?8 AND trust_notice_at_ms IS ?9",
        params![
            RunOwner::of(claim.project_id.as_deref()).key(),
            claim.schedule_id,
            claim.at,
            rejection.stamp,
            expected.definition,
            expected.approval_stamp,
            expected.confirmed,
            expected.cursor,
            expected.notice_at,
        ],
    )
    .map(|n| n != 0)
}

pub(crate) fn pending_personal(
    tx: &Transaction<'_>,
    claim: &ScheduleClaim,
) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM runtime_schedule_claims
         WHERE owner='personal' AND schedule_id=?1 AND task=?2 AND at_ms=?3
           AND result=?4 AND run_id IS NULL)",
        params![
            claim.schedule_id,
            claim.task,
            claim.at,
            encode(ScheduleOutcome::Claimed)
        ],
        |row| row.get(0),
    )
}

/// A successful comparison ends just the outage that preceded this occurrence.
pub(crate) fn clear_restored(
    tx: &Transaction<'_>,
    id: &str,
    stamp: &str,
    notice: i64,
    digest: &str,
) -> rusqlite::Result<bool> {
    tx.execute(
        "UPDATE runtime_schedule_state SET trust_notice_at_ms=NULL,legacy_notice_until_ms=NULL,approval_stamp=?4
         WHERE owner='personal' AND id=?1 AND approval_stamp=?2 AND trust_notice_at_ms=?3
           AND confirmed_digest=?4",
        params![id,stamp,notice,digest],
    ).map(|n| n != 0)
}

pub(crate) fn clear_notice(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    id: &str,
    approval_stamp: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE runtime_schedule_state SET trust_notice_at_ms=NULL,legacy_notice_until_ms=NULL,approval_stamp=?3 WHERE owner=?1 AND id=?2",
        params![owner.key(), id, approval_stamp],
    )?;
    Ok(())
}

pub(crate) fn remove(tx: &Transaction<'_>, owner: &RunOwner, id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM runtime_schedule_state WHERE owner=?1 AND id=?2",
        params![owner.key(), id],
    )?;
    Ok(())
}
pub(crate) fn ids(tx: &Transaction<'_>, owner: &RunOwner) -> rusqlite::Result<Vec<String>> {
    tx.prepare("SELECT id FROM runtime_schedule_state WHERE owner=?1")?
        .query_map([owner.key()], |r| r.get(0))?
        .collect()
}
