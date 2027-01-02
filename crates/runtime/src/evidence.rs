//! A check is bound to its registered definition, run and observed invocation. No
//! command lines or secret values are copied into evidence or follow-up requests.
mod inputs;
mod relations;
mod retry;
#[cfg(test)]
mod tests;

use crate::{
    evidence_model::*,
    run_store::{self, StoredRun},
    *,
};
use devbox_protocol::{Fail, Internal};
pub use inputs::CriterionScope;
pub(crate) use inputs::sources;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) fn digest(value: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(value).expect("serializable check inputs"))
    )
}
fn encode(value: &impl Serialize) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}
pub(crate) fn success(run: &Run) -> bool {
    run.state == RunState::Exited
        && run.exit.as_ref().is_some_and(|exit| {
            exit.code == Some(0)
                && exit.signal.is_none()
                && Some(&exit.attempt_id) == run.attempt_id.as_ref()
        })
}
fn binding(row: &StoredRun) -> String {
    let run = &row.run;
    digest(&(
        &run.id,
        run.started_ms,
        &run.project_id,
        &run.def_id,
        run.kind,
        &run.agent_id,
        &row.worktree,
        &row.source_cwd,
        &run.windows,
    ))
}

#[derive(Clone, Serialize, Deserialize)]
struct Proof {
    session: String,
    nonce: String,
    original: Option<RecheckRun>,
    folders: Option<String>,
    dependency_current: bool,
    binding: String,
    source: Option<String>,
    before: Option<CodeSnapshot>,
    after: Option<CodeSnapshot>,
    ended: bool,
    attempt: Option<String>,
}
fn read_proof(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Proof>> {
    let raw = tx
        .prepare_cached("SELECT body FROM runtime_evidence WHERE run_id=?1")?
        .query_row([id], |row| row.get::<_, String>(0))
        .optional()?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
}

pub(crate) struct Observation {
    pub(crate) delivery: Option<crate::execution::workflow::Admission>,
    first: Option<RunLineage>,
    proof: Option<Proof>,
}
impl Observation {
    pub(crate) fn store(self, tx: &Transaction<'_>, value: &StoredRun) -> rusqlite::Result<()> {
        let id = &value.run.id;
        if let Some(lineage) = self.first {
            relations::save(tx, &lineage)?;
            tx.execute("DELETE FROM runtime_evidence WHERE run_id=?1", [id])?;
        }
        if let Some(proof) = self.proof {
            tx.execute(
                "INSERT INTO runtime_evidence(run_id,body) VALUES(?1,?2)
                ON CONFLICT(run_id) DO UPDATE SET body=excluded.body",
                params![id, encode(&proof)?],
            )?;
        }
        Ok(())
    }
}

impl RuntimeService {
    pub(crate) async fn begin_proof(
        &self,
        value: &StoredRun,
        graph: &PreparedGraph,
        folders: &crate::folder_identity::FolderIds,
        first: RunLineage,
    ) -> Observation {
        let proof = if value.run.kind == RunKind::Service {
            None
        } else {
            let source = graph.sources.get(&value.run.def_id).cloned();
            let before = inputs::capture(value, source.as_deref()).await;
            Some(Proof {
                session: self.evidence_session.clone(),
                nonce: uuid::Uuid::new_v4().simple().to_string(),
                original: first.previous.as_ref().and(graph.previous.clone()),
                folders: retry::folder_binding(graph, &value.run.def_id, folders),
                dependency_current: first
                    .dependencies
                    .iter()
                    .all(|dep| dep.changed_definition == Some(false)),
                binding: binding(value),
                source,
                before,
                after: None,
                ended: false,
                attempt: None,
            })
        };
        Observation {
            delivery: graph.workflow_request.clone(),
            first: Some(first),
            proof,
        }
    }

    pub(crate) async fn finish_proof(&self, value: &StoredRun) -> Option<Observation> {
        let run = &value.run;
        if run.state.is_live() || run.kind == RunKind::Service {
            return None;
        }
        let id = run.id.clone();
        let mut proof = self.db.read(move |tx| read_proof(tx, &id)).await.ok()??;
        if proof.ended || proof.binding != binding(value) {
            return None;
        }
        proof.ended = true;
        proof.attempt = run.attempt_id.clone();
        if proof.before.is_some()
            && self.evidence_session == proof.session
            && run
                .exit
                .as_ref()
                .is_some_and(|exit| Some(&exit.attempt_id) == run.attempt_id.as_ref())
        {
            let source = inputs::definition(self, value).await;
            proof.after = inputs::capture(value, source.as_deref()).await;
        }
        Some(Observation {
            delivery: None,
            first: None,
            proof: Some(proof),
        })
    }

    /// Only requested by an open detail or when explicitly evaluating a criterion.
    pub async fn evidence(&self, p: RunId) -> R<VerificationEvidence> {
        self.evidence_in(p, &CriterionScope::default()).await
    }
    async fn evidence_in(&self, p: RunId, scope: &CriterionScope) -> R<VerificationEvidence> {
        let (stored, proof, lineage, history) = self
            .db
            .read(move |tx| {
                let Some(stored) = run_store::get(tx, &p.run_id)? else {
                    return Ok(Err(RuntimeError::RunNotFound { id: p.run_id }));
                };
                let proof = read_proof(tx, &p.run_id)?.filter(|proof| {
                    proof.binding == binding(&stored)
                        && (!proof.ended || proof.attempt == stored.run.attempt_id)
                });
                let lineage = relations::lineage(tx, &stored.run)?;
                let history = relations::history(tx, &stored)?;
                Ok(Ok((stored, proof, lineage, history)))
            })
            .await
            .internal("read check evidence")??;
        let mut before = None;
        let mut after = None;
        let mut current = None;
        let mut recheck = None;
        let mut dependency_current = true;
        if let Some(proof) = proof {
            let source = inputs::definition(self, &stored).await;
            dependency_current = proof.dependency_current;
            if proof.before.is_some() && proof.after.is_some() {
                current = inputs::observe(&stored, source.as_deref(), scope).await;
            }
            if proof.ended
                && proof.folders.is_some()
                && !stored.run.state.is_live()
                && source.is_some()
                && source == proof.source
            {
                recheck = Some(retry::review(&stored, &proof, current.as_ref().map(digest)));
            }
            before = proof.before;
            after = proof.after;
        }
        let mut validity = validity(before.as_ref(), after.as_ref(), current.as_ref());
        if validity == EvidenceValidity::Current && !dependency_current {
            validity = EvidenceValidity::Unknown;
        }
        Ok(VerificationEvidence {
            run: stored.run,
            before,
            after,
            current,
            validity,
            previous: lineage.previous,
            rechecks: history.rechecks,
            unresolved: history.failures,
            history_limited: history.limited,
            recheck,
        })
    }
}

impl RuntimeService {
    /// Match the latest check in the agent's actual folder. A newer pending,
    /// failed or unreadable invocation must never reveal an older green one.
    pub async fn criterion_run(
        &self,
        scope: &CriterionScope,
        agent: &str,
        project: &str,
        cwd: &str,
        definition: &str,
    ) -> R<Option<VerificationEvidence>> {
        let owner = RunOwner::Project { id: project.into() };
        if scope.base.get_or_init(|| cwd.to_owned()) != cwd {
            return Ok(None);
        }
        let agent = agent.to_owned();
        let cwd = cwd.to_owned();
        let definition = definition.to_owned();
        let latest = move |tx: &Transaction<'_>| -> rusqlite::Result<Option<Run>> {
            let mut stmt = tx.prepare_cached(
                "SELECT id,body,owner,project_id FROM runtime_runs
              WHERE owner=?1 AND def_id=?2 ORDER BY started_ms DESC,id LIMIT 128",
            )?;
            let mut rows = stmt.query(params![owner.key(), definition])?;
            let mut best: Option<Run> = None;
            while let Some(row) = rows.next()? {
                let Some(stored) = run_store::decode(tx, row)? else {
                    return Ok(None);
                };
                let run = stored.run;
                if best
                    .as_ref()
                    .is_some_and(|latest| latest.started_ms > run.started_ms)
                {
                    break;
                }
                if run.kind == RunKind::Service
                    || stored
                        .source_cwd
                        .as_deref()
                        .is_none_or(|dir| !std::path::Path::new(dir).starts_with(&cwd))
                {
                    continue;
                }
                if run.kind == RunKind::AgentTest {
                    if run.agent_id.as_deref() != Some(agent.as_str()) {
                        continue;
                    }
                } else if stored.worktree.as_ref().is_some_and(|name| name != &agent) {
                    continue;
                }
                let blocked: bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM runtime_blocked WHERE scope=?1 AND requested=?2 AND at_ms>=?3)",
                        params![relations::scope(&owner,stored.source_cwd.as_deref().unwrap_or_default()),definition,run.started_ms],|row|row.get(0))?;
                // Millisecond ties do not establish order, UUIDs are random.
                if best.is_some() || blocked {
                    return Ok(None);
                }
                best = Some(run);
            }
            Ok(best)
        };
        let Some(run) = self
            .db
            .read(latest.clone())
            .await
            .internal("select latest check")?
        else {
            return Ok(None);
        };
        let proof = self
            .evidence_in(
                RunId {
                    run_id: run.id.clone(),
                },
                scope,
            )
            .await?;
        if proof.run != run
            || self
                .db
                .read(latest)
                .await
                .internal("revalidate latest check")?
                .as_ref()
                != Some(&run)
        {
            return Ok(None);
        }
        Ok(Some(proof))
    }
}
