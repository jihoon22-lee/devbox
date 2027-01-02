//! Opaque delivery authority, usable only by a domain inside its own write.
//! Recheck this in the SAME transaction which admits a task or starts a node.
//! An edited recipe cannot grant authority; pausing invalidates all unspent claims.
use crate::{StepState, WorkflowError, WorkflowRun, WorkflowState};
use rusqlite::{Transaction, params};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationCondition {
    pub child: String,
    pub point: i64,
    pub accepted_ms: i64,
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeliveryCondition {
    pub delegation: Option<DelegationCondition>,
    pub reset_ms: Option<i64>,
    pub prerequisite: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryPermit {
    run: String,
    step: String,
    request: Uuid,
    cause: String,
}

impl DeliveryPermit {
    pub fn for_claim(snapshot: &WorkflowRun, index: usize) -> Result<Self, WorkflowError> {
        let row = snapshot
            .steps
            .get(index)
            .ok_or(WorkflowError::InvalidInput)?;
        if snapshot.state != WorkflowState::Active || row.state != StepState::Dispatching {
            return Err(WorkflowError::Changed);
        }
        let request = Uuid::parse_str(row.request_id.as_deref().ok_or(WorkflowError::Changed)?)
            .map_err(|_| WorkflowError::Changed)?;
        Ok(Self {
            run: snapshot.id.clone(),
            step: row.step.clone(),
            request,
            cause: row.cause.clone().ok_or(WorkflowError::Changed)?,
        })
    }

    pub fn request(&self) -> Uuid {
        self.request
    }

    pub fn automatic(&self) -> bool {
        self.cause.starts_with("auto-")
    }

    pub fn permits(&self, tx: &Transaction<'_>) -> rusqlite::Result<bool> {
        Ok(self.condition(tx)?.is_some())
    }

    /// Read the authority and the exact condition in one receiving transaction.
    pub fn condition(&self, tx: &Transaction<'_>) -> rusqlite::Result<Option<DeliveryCondition>> {
        let request = self.request.to_string();
        let active = tx
            .prepare_cached(
                "SELECT 1 FROM workflow_deliveries d JOIN workflow_runs r ON d.run_id=r.id
             JOIN workflow_steps s ON s.run_id=d.run_id AND d.step=s.step
             WHERE r.id=?1 AND d.step=?2 AND d.request=?3 AND d.cause=?4
             AND r.state='active' AND s.state='dispatching' AND d.state='dispatching'
             AND ((d.grant_id IS NULL AND r.synthetic=0 AND d.cause IN ('user','manual'))
                 OR (d.grant_id IS NOT NULL AND d.cause GLOB 'auto-*'))
             AND d.epoch=r.epoch AND d.body=s.body",
            )?
            .exists(params![self.run, self.step, request, self.cause])?;
        if !active {
            return Ok(None);
        }
        if !self.automatic() {
            return Ok(Some(DeliveryCondition::default()));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|t| i64::try_from(t.as_millis()).ok())
            .ok_or(rusqlite::Error::InvalidQuery)?;
        crate::store::approved_condition(tx, &self.run, &self.step, &request, &self.cause, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    #[test]
    fn pausing_after_review_invalidates_the_original_claim_even_after_resume() {
        let mut conn = rusqlite::Connection::open_in_memory().expect("temporary");
        let tx = conn.transaction().expect("write boundary");
        tx.execute_batch(MIGRATIONS[0].sql).expect("workflows v1");
        let request = Uuid::new_v4();
        let permit = DeliveryPermit {
            run: "r".into(),
            step: "s".into(),
            request,
            cause: "user".into(),
        };
        tx.execute_batch(
            "INSERT INTO workflow_runs(id,definition,version,updated_ms,state,body) VALUES('r','definition',1,1,'active','{}');
             INSERT INTO workflow_steps(run_id,step,state,body) VALUES('r','s','dispatching','{}');"
        ).expect("claim");
        assert!(!permit.permits(&tx).expect("not claimed"));
        tx.execute("INSERT INTO workflow_deliveries(run_id,step,cause,request,state,body) VALUES('r','s','user',?1,'dispatching','{}')",
            [request.to_string()]).expect("journal");
        assert!(permit.permits(&tx).expect("current"));
        tx.execute("UPDATE workflow_runs SET state='paused'", [])
            .expect("pause");
        assert!(!permit.permits(&tx).expect("paused"));
        tx.execute("UPDATE workflow_runs SET state='active'", [])
            .expect("resume");
        assert!(!permit.permits(&tx).expect("old claim"));
        tx.execute(
            "INSERT INTO workflow_steps(run_id,step,state,body) VALUES('r','t','dispatching','{}')",
            [],
        )
        .expect("new step");
        let next = DeliveryPermit {
            step: "t".into(),
            request: Uuid::new_v4(),
            ..permit.clone()
        };
        tx.execute("INSERT INTO workflow_deliveries(run_id,step,cause,request,state,body) VALUES('r','t','user',?1,'dispatching','{}')",
            [next.request.to_string()]).expect("new claim");
        assert!(next.permits(&tx).expect("new"));
        tx.execute("UPDATE workflow_runs SET state='cancelled'", [])
            .expect("cancel");
        assert!(!next.permits(&tx).expect("cancelled"));
    }
}
