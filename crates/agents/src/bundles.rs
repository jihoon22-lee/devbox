//! Saved selections contain the picked text and references, never a fresh read of a source.
//! The only effects of a write are changes to local records and their notifications.
mod links;
mod safety;
#[cfg(test)]
mod tests;

pub use links::{TaskLink, TaskLinkKind, TaskLinks};

use crate::{
    AgentsError, AgentsService, GetAgent, limits,
    service::{Result, now_ms},
    task_info::ContextBundle,
};
use devbox_core::current_rev;
use devbox_protocol::{Done, Fail, Internal};
use devbox_secrets::{MaskedText, SecretsService, mask::Known};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Use the app's existing mask for selected text, with one fresh secret snapshot per request.
pub type BundleMask = fn(&Known, &str) -> MaskedText;
const MAX_BUNDLES: u32 = 256;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BundleHeader {
    pub id: String,
    pub project_id: Option<String>,
    pub name: String,
    pub version: u32,
    pub count: u32,
    pub has_recipe: bool,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BundleList {
    pub items: Vec<BundleHeader>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteBundle {
    pub id: String,
    pub version: u32,
}

fn list(tx: &Transaction<'_>) -> rusqlite::Result<Vec<BundleHeader>> {
    let mut rows = tx.prepare_cached(
        "SELECT id,project_id,name,version,updated_ms,
           CASE WHEN length(CAST(body AS BLOB)) <= ?1 AND json_valid(body)
                THEN coalesce(json_array_length(body,'$.sources'),0) ELSE 0 END,
           CASE WHEN length(CAST(body AS BLOB)) <= ?1 AND json_valid(body)
                THEN json_type(body,'$.recipe') IS 'object' ELSE 0 END
         FROM agents_bundles ORDER BY updated_ms DESC,id LIMIT ?2",
    )?;
    rows.query_map(params![limits::PAGE_BYTES, MAX_BUNDLES], |r| {
        Ok(BundleHeader {
            id: r.get(0)?,
            project_id: r.get(1)?,
            name: r.get(2)?,
            version: r.get(3)?,
            updated_ms: r.get(4)?,
            count: r.get(5)?,
            has_recipe: r.get(6)?,
        })
    })?
    .collect()
}

fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<ContextBundle>> {
    tx.query_row(
        "SELECT project_id,name,version,
           CASE WHEN length(CAST(body AS BLOB)) <= ?2 THEN body ELSE '' END
         FROM agents_bundles WHERE id=?1",
        params![id, limits::PAGE_BYTES],
        |r| {
            // Never include an excerpt, a name or the serde parser's message in a diagnostic.
            let body: String = r.get(3)?;
            let value: ContextBundle =
                serde_json::from_str(&body).map_err(|_| rusqlite::Error::InvalidQuery)?;
            if value.id != id
                || value.project_id != r.get::<_, Option<String>>(0)?
                || value.name != r.get::<_, String>(1)?
                || value.version == 0
                || value.version != r.get::<_, u32>(2)?
                || safety::check(&value).is_err()
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(value)
        },
    )
    .optional()
}

enum Refused {
    Changed,
    Invalid(AgentsError),
}

fn save(
    tx: &Transaction<'_>,
    checked: u64,
    value: ContextBundle,
    body: String,
) -> rusqlite::Result<std::result::Result<BundleHeader, Refused>> {
    use Refused::Invalid;
    // The same DB owns secret changes. Retry outside the writer if anything committed since
    // the mask was obtained, including changes from a different app window.
    if current_rev(tx)? != checked {
        return Ok(Err(Refused::Changed));
    }
    let saved: Option<(u32, Option<String>)> = tx
        .query_row(
            "SELECT version,project_id FROM agents_bundles WHERE id=?1",
            [&value.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match saved {
        Some((version, project))
            if version > 0 && version == value.version - 1 && project == value.project_id => {}
        None if value.version == 1 => {
            let count: u32 =
                tx.query_row("SELECT count(*) FROM agents_bundles", [], |r| r.get(0))?;
            if count >= MAX_BUNDLES {
                return Ok(Err(Invalid(AgentsError::InvalidInput)));
            }
        }
        _ => return Ok(Err(Invalid(AgentsError::ListChanged))),
    }
    let mut exists = tx.prepare_cached("SELECT 1 FROM projects_projects WHERE id=?1")?;
    for id in value
        .project_id
        .iter()
        .chain(value.sources.iter().filter_map(|s| s.project_id.as_ref()))
    {
        if !exists.exists([id])? {
            return Ok(Err(Invalid(AgentsError::ProjectNotFound {
                id: id.clone(),
            })));
        }
    }
    let at = now_ms();
    tx.execute(
        "INSERT INTO agents_bundles(id,project_id,name,version,body,updated_ms) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,version=excluded.version,
           body=excluded.body,updated_ms=excluded.updated_ms",
        params![
            value.id,
            value.project_id,
            value.name,
            value.version,
            body,
            at
        ],
    )?;
    Ok(Ok(BundleHeader {
        id: value.id,
        project_id: value.project_id,
        name: value.name,
        version: value.version,
        count: value.sources.len() as u32,
        has_recipe: value.recipe.is_some(),
        updated_ms: at,
    }))
}

impl AgentsService {
    pub async fn bundles(&self, secrets: &SecretsService, mask: BundleMask) -> Result<BundleList> {
        let rows = self.db.read(list).await.internal("read bundle headers")?;
        let items = safety::headers(secrets, mask, rows).await?;
        Ok(BundleList { items })
    }

    pub async fn bundle(
        &self,
        p: GetAgent,
        secrets: &SecretsService,
        mask: BundleMask,
    ) -> Result<ContextBundle> {
        if !safety::valid_id(&p.id) {
            return Err(AgentsError::InvalidInput.into());
        }
        let id = p.id.clone();
        let value = self
            .db
            .read(move |tx| read(tx, &id))
            .await
            .internal("read bundle")?
            .ok_or(AgentsError::NotFound { id: p.id })?;
        safety::bundle(secrets, mask, value).await
    }

    pub async fn save_bundle(
        &self,
        mut p: ContextBundle,
        secrets: &SecretsService,
        mask: BundleMask,
    ) -> Result<BundleHeader> {
        p.version = p.version.checked_add(1).ok_or(AgentsError::ListChanged)?;
        safety::check(&p)?;
        for _ in 0..3 {
            let checked = self.db.rev();
            let value = safety::bundle(secrets, mask, p.clone()).await?;
            let body = serde_json::to_string(&value)
                .map_err(|_| Fail::Internal("encode bundle".into()))?;
            let hub = self.hub.clone();
            let saved = self
                .db
                .write_checked_with_commit(
                    move |tx| save(tx, checked, value, body),
                    move |_, rev| {
                        hub.publish::<crate::BundlesChangedTopic>(
                            rev,
                            &Done {
                                rev: rev.to_string(),
                            },
                        )
                    },
                )
                .await
                .internal("save bundle")?;
            match saved {
                Ok((header, _)) => return Ok(header),
                Err(Refused::Changed) => continue,
                Err(Refused::Invalid(error)) => return Err(error.into()),
            }
        }
        Err(AgentsError::ListChanged.into())
    }

    /// No text leaves the store here, including when the keys are unavailable.
    pub async fn delete_bundle(&self, p: DeleteBundle) -> Result<Done> {
        if !safety::valid_id(&p.id) || p.version == 0 {
            return Err(AgentsError::InvalidInput.into());
        }
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let count = tx.execute(
                        "DELETE FROM agents_bundles WHERE id=?1 AND version=?2",
                        params![p.id, p.version],
                    )?;
                    Ok(if count == 1 {
                        Ok(())
                    } else {
                        Err(AgentsError::ListChanged)
                    })
                },
                move |_, rev| {
                    hub.publish::<crate::BundlesChangedTopic>(
                        rev,
                        &Done {
                            rev: rev.to_string(),
                        },
                    )
                },
            )
            .await
            .internal("delete bundle")??;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
