use crate::*;
use std::path::Path;

fn valid_aliases(names: &[String]) -> bool {
    let mut seen = std::collections::HashSet::new();
    names.len() <= 8
        && names.iter().all(|name| {
            name.chars().count() <= 64
                && !name.contains(['/', '\\'])
                && name.trim() == name
                && !name.chars().any(char::is_control)
                && name.chars().any(char::is_alphanumeric)
                && seen.insert(name.to_lowercase())
        })
}

impl ProjectsService {
    pub async fn activity_profiles(&self, _: ListProjects) -> R<ActivityProjects> {
        let (items, rev) = self
            .db
            .read(|tx| Ok((store::activity_profiles(tx)?, current_rev(tx)?)))
            .await
            .internal("list activity profiles")?;
        Ok(ActivityProjects {
            rev: rev.to_string(),
            items,
        })
    }

    pub async fn set_activity_aliases(&self, p: SetActivityAliases) -> R<Done> {
        if !valid_aliases(&p.aliases) || !valid_aliases(&p.expected) {
            return Err(ProjectsError::InvalidActivityAliases.into());
        }
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    if store::set_activity_aliases(tx, &p)? == 0 {
                        return Ok(Err(if store::get(tx, &p.id)?.is_some() {
                            ProjectsError::ActivityAliasesChanged
                        } else {
                            ProjectsError::NotFound { id: p.id }
                        }));
                    }
                    Ok(Ok(()))
                },
                move |_, rev| publish_changed(&hub, rev),
            )
            .await
            .internal("save activity aliases")??;
        Ok(Done {
            rev: rev.to_string(),
        })
    }

    pub async fn config(&self, p: GetProjectConfig) -> R<ProjectConfigResult> {
        let project = self
            .get(&p.id)
            .await?
            .ok_or(ProjectsError::NotFound { id: p.id })?;
        tokio::task::spawn_blocking(move || match config::load(Path::new(&project.path)) {
            Ok(config) => ProjectConfigResult {
                config,
                error: None,
            },
            Err(error) => ProjectConfigResult {
                config: config::ProjectConfig::default(),
                error: Some(ProjectConfigIssue {
                    message: error.to_string(),
                }),
            },
        })
        .await
        .internal("read project configuration")
    }

    pub async fn prompts(&self, p: ProjectPrompts) -> R<PromptList> {
        let project = self
            .get(&p.id)
            .await?
            .ok_or(ProjectsError::NotFound { id: p.id })?;
        tokio::task::spawn_blocking(move || prompts::read(Path::new(&project.path)))
            .await
            .internal("read project prompts")?
    }

    pub async fn set_favorite(&self, p: SetFavorite) -> R<Done> {
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    if store::set_favorite(tx, &p.id, p.favorite)? == 0 {
                        return Ok(Err(ProjectsError::NotFound { id: p.id }));
                    }
                    Ok(Ok(()))
                },
                move |_, rev| publish_changed(&hub, rev),
            )
            .await
            .internal("set project favorite")??;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
