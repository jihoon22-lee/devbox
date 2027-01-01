//! A pin is a saved observation. Re-reading one never acknowledges events or runs anything.
mod notes;
pub(crate) use notes::PinIndex;
mod snapshot;
#[cfg(test)]
mod tests;

use crate::{
    AgentsError, AgentsService,
    service::{Result, now_ms},
};
use devbox_core::current_rev;
use devbox_protocol::{Done, Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use snapshot::{Observation, Snapshot};
use ts_rs::TS;

const MAX_PINS: u32 = 32;
const MAX_CHANGES: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PinKind {
    Project,
    Task,
    Run,
    Note,
}
impl PinKind {
    fn key(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Task => "task",
            Self::Run => "run",
            Self::Note => "note",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinTarget {
    pub kind: PinKind,
    pub id: String,
}
impl PinTarget {
    fn check(&self) -> Result<()> {
        let note = self.kind == PinKind::Note;
        if self.id.is_empty()
            || self.id.len() > if note { 2048 } else { 256 }
            || self.id.chars().any(char::is_control)
            || note
                && (!self.id.to_ascii_lowercase().ends_with(".md")
                    || self.id.contains('\\')
                    || self.id.split('/').any(|s| matches!(s, "" | "." | "..")))
        {
            return Err(AgentsError::InvalidInput.into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChangePin {
    Add {
        target: PinTarget,
    },
    Seen {
        target: PinTarget,
        version: String,
        expect: String,
    },
    Remove {
        target: PinTarget,
        version: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PinFactKind {
    Question,
    Result,
    Failure,
    Check,
    File,
    Progress,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PinFact {
    pub kind: PinFactKind,
    pub label: String,
    pub source: Option<PinTarget>,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PinRow {
    pub target: PinTarget,
    pub version: String,
    pub label: String,
    pub seen_ms: i64,
    pub missing: bool,
    pub incomplete: bool,
    pub files_pending: bool,
    pub changes: Vec<PinFact>,
    /// Only a detailed, fresh observation can advance the baseline.
    pub expect: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PinsPage {
    pub rev: String,
    pub at_ms: i64,
    pub items: Vec<PinRow>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    target: PinTarget,
    version: String,
    seen_ms: i64,
    state: Snapshot,
    #[serde(skip)]
    damaged: bool,
}

fn stored(tx: &Transaction<'_>, target: &PinTarget) -> rusqlite::Result<Option<Saved>> {
    tx.prepare_cached(
        "SELECT body,kind,target,seen_ms FROM agents_pins WHERE kind=?1 AND target=?2",
    )?
    .query_row(params![target.kind.key(), target.id], decode)
    .optional()
}

fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<Saved> {
    use sha2::{Digest, Sha256};
    let raw = row.get::<_, String>(0)?;
    let kind = match row.get::<_, String>(1)?.as_str() {
        "project" => PinKind::Project,
        "task" => PinKind::Task,
        "run" => PinKind::Run,
        "note" => PinKind::Note,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let target = PinTarget {
        kind,
        id: row.get(2)?,
    };
    let seen_ms = row.get(3)?;
    if let Ok(saved) = serde_json::from_str::<Saved>(&raw)
        && saved.target == target
        && saved.seen_ms == seen_ms
        && saved.target.check().is_ok()
    {
        return Ok(saved);
    }
    Ok(Saved {
        target,
        seen_ms,
        version: format!("bad:{:x}", Sha256::digest(raw)),
        state: Snapshot::unreadable(),
        damaged: true,
    })
}

fn row(saved: Saved, current: Option<Observation>, detail: bool) -> PinRow {
    let current = current.filter(|item| !saved.damaged && saved.state.vault == item.state.vault);
    let mut view = PinRow {
        target: saved.target,
        label: saved.state.label.clone(),
        version: saved.version,
        seen_ms: saved.seen_ms,
        missing: current.is_none(),
        incomplete: false,
        files_pending: false,
        changes: Vec::new(),
        expect: None,
    };
    if let Some(current) = current {
        if detail {
            view.expect = Some(current.stamp());
        }
        view.files_pending = !detail && current.folder.is_some();
        let state = current.state;
        view.incomplete = state.incomplete || saved.state.incomplete;
        view.label = state.label.clone();
        view.changes = state.delta(&saved.state, detail);
        if !detail && view.changes.len() > MAX_CHANGES {
            view.changes.truncate(MAX_CHANGES);
            view.incomplete = true;
        }
    }
    view
}

impl AgentsService {
    pub async fn pins(&self) -> Result<PinsPage> {
        let (rev,observations)=self.db.read(move|tx|{
            let mut stmt=tx.prepare("SELECT body,kind,target,seen_ms FROM agents_pins ORDER BY seen_ms DESC,kind,target LIMIT ?1")?;
            let mut items=Vec::new();
            for entry in stmt.query_map([MAX_PINS],decode)?{
                let saved=entry?;
                let current=if saved.damaged{None}else{snapshot::observe(tx,&saved.target)?};
                items.push((saved,current));
            }
            Ok((current_rev(tx)?.to_string(),items))
        }).await.internal("read watched items")?;
        let paths = observations
            .iter()
            .filter(|(saved, _)| saved.target.kind == PinKind::Note)
            .map(|(saved, _)| saved.target.id.clone())
            .collect();
        let mut notes = self.observe_notes(paths).await;
        let items = observations
            .into_iter()
            .map(|(saved, now)| {
                let current = if saved.target.kind == PinKind::Note {
                    notes.remove(&saved.target.id)
                } else {
                    now
                };
                row(saved, current, false)
            })
            .collect();
        Ok(PinsPage {
            rev,
            at_ms: now_ms(),
            items,
        })
    }

    pub async fn pin_detail(&self, target: PinTarget) -> Result<PinRow> {
        target.check()?;
        let (saved, mut current) = self
            .db
            .read(move |tx| Ok((stored(tx, &target)?, snapshot::observe(tx, &target)?)))
            .await
            .internal("read watched item")?;
        let saved = saved.ok_or(AgentsError::ListChanged)?;
        if saved.target.kind == PinKind::Note {
            current = self
                .observe_notes(vec![saved.target.id.clone()])
                .await
                .remove(&saved.target.id);
        }
        if let Some(current) = &mut current {
            if !saved.damaged {
                current.files().await;
            }
        }
        Ok(row(saved, current, true))
    }

    pub async fn change_pin(&self, p: ChangePin) -> Result<Done> {
        let target = match &p {
            ChangePin::Add { target }
            | ChangePin::Seen { target, .. }
            | ChangePin::Remove { target, .. } => target.clone(),
        };
        target.check()?;
        let current = if matches!(&p, ChangePin::Remove { .. }) {
            None
        } else {
            let requested = target.clone();
            let mut observed = if target.kind == PinKind::Note {
                self.observe_notes(vec![target.id.clone()])
                    .await
                    .remove(&target.id)
            } else {
                self.db
                    .read(move |tx| snapshot::observe(tx, &requested))
                    .await
                    .internal("read pin target")?
            }
            .ok_or(AgentsError::ListChanged)?;
            let before = observed.stamp();
            observed.files().await;
            if let ChangePin::Seen { expect, .. } = &p
                && *expect != observed.stamp()
            {
                return Err(AgentsError::ListChanged.into());
            }
            Some((before, observed.state))
        };
        let hub = self.hub.clone();
        let (_,rev)=self.db.write_checked_with_commit(move|tx|{
            let old=stored(tx,&target)?;
            match &p{
                ChangePin::Add{..}=>{
                   if old.is_some(){return Ok(Err(AgentsError::ListChanged));}
                   let count:u32=tx.query_row("SELECT count(*) FROM agents_pins",[],|r|r.get(0))?;
                   if count>=MAX_PINS {return Ok(Err(AgentsError::PinLimit{limit:MAX_PINS}));}
                }
                ChangePin::Seen{version,..}|ChangePin::Remove{version,..}=>{
                    if old.as_ref().is_none_or(|s| s.version!=*version){return Ok(Err(AgentsError::ListChanged));}
                }
            }
            if let Some((before,state))=current {
                if old.as_ref().is_some_and(|s|s.damaged){return Ok(Err(AgentsError::ListChanged));}
                if target.kind==PinKind::Note {
                    if old.as_ref().is_some_and(|item|item.state.vault!=state.vault){return Ok(Err(AgentsError::ListChanged));}
                }else if snapshot::observe(tx,&target)?.is_none_or(|now|now.stamp()!=before){
                    return Ok(Err(AgentsError::ListChanged));
                }
                let saved=Saved{target:target.clone(),version:uuid::Uuid::new_v4().to_string(),seen_ms:now_ms(),state,damaged:false};
                let body=serde_json::to_string(&saved).map_err(|e|rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                tx.execute("INSERT INTO agents_pins(kind,target,seen_ms,body) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(kind,target) DO UPDATE SET seen_ms=excluded.seen_ms,body=excluded.body",
                    params![target.kind.key(),target.id,saved.seen_ms,body])?;
            } else {
                tx.execute("DELETE FROM agents_pins WHERE kind=?1 AND target=?2",params![target.kind.key(),target.id])?;
            }
            Ok(Ok(()))
        },move|_,rev|{
            hub.publish::<crate::PinsChangedTopic>(rev,&Done{rev:rev.to_string()});
        }).await.internal("save watched item")?.map_err(Fail::Domain)?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
