//! Who a definition, a run or a schedule belongs to.
use crate::RuntimeError;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunOwner {
    Personal,
    Project { id: String },
}

impl RunOwner {
    /// The `owner` column, which locks and schedule timers share. Never a project ID.
    pub fn key(&self) -> String {
        match self {
            Self::Personal => "personal".into(),
            Self::Project { id } => format!("project:{id}"),
        }
    }

    pub fn project_id(&self) -> Option<&str> {
        match self {
            Self::Personal => None,
            Self::Project { id } => Some(id),
        }
    }

    /// The owner of a record; one without a project is personal.
    pub(crate) fn of(project_id: Option<&str>) -> Self {
        project_id.map_or(Self::Personal, |id| Self::Project { id: id.into() })
    }
}

/// The two fields of a request as one. A read without either is `None`.
pub(crate) fn requested(
    owner: Option<RunOwner>,
    project_id: Option<String>,
) -> Result<Option<RunOwner>, RuntimeError> {
    match (owner, project_id) {
        (Some(owner), Some(id)) if owner.project_id() != Some(&id) => {
            Err(RuntimeError::OwnerConflict)
        }
        (Some(owner), _) => Ok(Some(owner)),
        (None, project_id) => Ok(project_id.map(|id| RunOwner::Project { id })),
    }
}

pub(crate) fn required(
    owner: Option<RunOwner>,
    project_id: Option<String>,
) -> Result<RunOwner, RuntimeError> {
    requested(owner, project_id)?.ok_or(RuntimeError::OwnerRequired)
}
