//! Recheck every field that can leave the store, including after a new value is registered.
use super::{BundleHeader, BundleMask, ContextBundle, Known, Result, SecretsService};
use crate::{
    AgentsError, limits,
    task_info::{ContextKind, CriterionSource, TaskRecipe, reference},
};
use devbox_protocol::{Fail, Internal};
use devbox_secrets::SecretsError;

const MAX_SOURCES: usize = 20;
const MAX_TEXT: usize = 256 * 1024;

pub(super) fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|id_value| !id_value.is_nil() && id_value.to_string() == id)
}

fn valid_recipe(recipe: &TaskRecipe) -> bool {
    recipe.instruction.len() <= limits::INPUT_BYTES
        && !recipe.instruction.contains('\0')
        && recipe.profile.as_ref().is_none_or(|id| reference(id, 256))
        && recipe
            .workflow_id
            .as_ref()
            .is_none_or(|id| reference(id, 256))
        && recipe.criteria.len() <= 32
        && recipe.criteria.iter().all(|row| {
            reference(&row.label, 1024)
                && match &row.source {
                    CriterionSource::Check { definition } => reference(definition, 128),
                    CriterionSource::Result { task } => reference(task, 256),
                    CriterionSource::Manual { .. } | CriterionSource::Review { .. } => true,
                }
        })
}

fn valid_identity(id: &str, project: Option<&str>, name: &str) -> bool {
    valid_id(id) && project.is_none_or(|id| reference(id, 256)) && reference(name, 256)
}

/// Reject oversize input before masking, then check the size after markers have been inserted.
pub(super) fn check(bundle: &ContextBundle) -> Result<()> {
    if !valid_identity(&bundle.id, bundle.project_id.as_deref(), &bundle.name)
        || (bundle.sources.is_empty() && bundle.recipe.is_none())
        || bundle.sources.len() > MAX_SOURCES
        || !bundle.sources.iter().all(|s| s.valid_shape())
        || bundle.recipe.as_ref().is_some_and(|r| !valid_recipe(r))
    {
        return Err(AgentsError::InvalidInput.into());
    }
    if bundle
        .sources
        .iter()
        .map(|s| s.excerpt.len())
        .sum::<usize>()
        > MAX_TEXT
    {
        return Err(AgentsError::InputTooLarge {
            limit_bytes: MAX_TEXT as u32,
        }
        .into());
    }
    limits::serialized(bundle, limits::PAGE_BYTES)
}

struct Screen {
    known: Known,
    mask: BundleMask,
}

impl Screen {
    // Changing a reference may point at another source, so it cannot be silently rewritten.
    fn unchanged(&self, value: &str) -> Result<()> {
        let masked = (self.mask)(&self.known, value);
        if masked.count > 0 || masked.text != value {
            return Err(AgentsError::InvalidInput.into());
        }
        Ok(())
    }

    fn redact(&self, value: &mut String) -> u32 {
        let masked = (self.mask)(&self.known, value);
        *value = masked.text;
        masked.count
    }

    fn identity(&self, id: &str, project: Option<&str>, name: &mut String) -> Result<()> {
        self.unchanged(id)?;
        if let Some(project) = project {
            self.unchanged(project)?;
        }
        self.redact(name);
        if !valid_identity(id, project, name) {
            return Err(AgentsError::InvalidInput.into());
        }
        Ok(())
    }

    fn sanitize(&self, value: &mut ContextBundle) -> Result<()> {
        self.identity(&value.id, value.project_id.as_deref(), &mut value.name)?;
        for source in &mut value.sources {
            if source.kind == ContextKind::Log {
                self.redact(&mut source.target);
            } else {
                self.unchanged(&source.target)?;
            }
            for item in [
                &source.project_id,
                &source.task,
                &source.view,
                &source.root,
                &source.prefix,
                &source.turn,
            ]
            .into_iter()
            .flatten()
            {
                self.unchanged(item)?;
            }
            let shown = (self.mask)(&self.known, &source.excerpt);
            let altered = shown.text != source.excerpt;
            source.excerpt = shown.text;
            if shown.count > 0 {
                source.masked = Some(source.masked.unwrap_or(0).saturating_add(shown.count));
            }
            // Keep stale text available for review without certifying it with another excerpt's hash.
            if altered
                || !source.matches_revision()
                || (source.revision != "unknown" && self.unchanged(&source.revision).is_err())
            {
                source.revision = "unknown".into();
            }
        }
        if let Some(recipe) = &mut value.recipe {
            self.redact(&mut recipe.instruction);
            for id in [&recipe.profile, &recipe.workflow_id].into_iter().flatten() {
                self.unchanged(id)?;
            }
            for row in &mut recipe.criteria {
                self.redact(&mut row.label);
                match &mut row.source {
                    CriterionSource::Manual { checked } => *checked = false,
                    CriterionSource::Review { reviewed } => *reviewed = false,
                    CriterionSource::Check { definition } => self.unchanged(definition)?,
                    CriterionSource::Result { task } => self.unchanged(task)?,
                }
            }
        }
        check(value)
    }
}

async fn screen(secrets: &SecretsService, mask: BundleMask) -> Result<Screen> {
    let known = secrets.known().await.map_err(|error| match error {
        Fail::Domain(SecretsError::Locked | SecretsError::KeyMismatch) => {
            Fail::Domain(AgentsError::SecretsLocked)
        }
        _ => Fail::Internal("read known values for bundle".into()),
    })?;
    Ok(Screen {
        known: known.with_cut_titles(),
        mask,
    })
}

pub(super) async fn bundle(
    secrets: &SecretsService,
    mask: BundleMask,
    mut value: ContextBundle,
) -> Result<ContextBundle> {
    let screen = screen(secrets, mask).await?;
    tokio::task::spawn_blocking(move || {
        screen.sanitize(&mut value)?;
        Ok(value)
    })
    .await
    .internal("screen selected sources")?
}

pub(super) async fn headers(
    secrets: &SecretsService,
    mask: BundleMask,
    mut rows: Vec<BundleHeader>,
) -> Result<Vec<BundleHeader>> {
    let screen = screen(secrets, mask).await?;
    tokio::task::spawn_blocking(move || {
        for row in &mut rows {
            screen.identity(&row.id, row.project_id.as_deref(), &mut row.name)?;
        }
        Ok(rows)
    })
    .await
    .internal("screen bundle headers")?
}
