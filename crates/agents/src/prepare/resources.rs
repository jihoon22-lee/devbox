//! Track ownership of the branch and worktree across interrupted preparation.
use super::{AgentTask, AgentsService, Result, internal, now_ms};
use std::path::Path;

impl AgentsService {
    pub(super) async fn record_checkout(&self, task: &AgentTask, path: &str) -> Result<()> {
        use devbox_harness::settings_hash::{FolderId, same_folder};
        let Some(parent) = task.delegated_by.clone() else {
            return self
                .record_resources(&task.id, crate::tracker::Resources::Owned)
                .await;
        };
        let folder = Path::new(path);
        let identity = FolderId::of(folder).ok().map(|id| id.to_string());
        self.record_resources(&task.id, crate::tracker::Resources::Owned)
            .await?;
        let invalid = || crate::AgentsError::FolderInvalid { path: path.into() };
        let id = identity
            .filter(|id| task.workdir == path && same_folder(folder, id))
            .ok_or_else(invalid)?;
        let child = task.id.clone();
        let work = task.workdir.clone();
        let (stored, _) = self.db.write(move |tx| tx.execute(
            "UPDATE agents_children SET body=json_set(body,'$.checkout',json_array(?3,?4))
             WHERE parent=?1 AND task=?2 AND state='bound' AND json_type(body,'$.checkout') IS NULL",
            rusqlite::params![parent, child, work, id],
        )).await.map_err(|error| internal("bind delegated worktree", error))?;
        if stored != 1 {
            return Err(invalid().into());
        }
        Ok(())
    }

    /// Preparation can run much later than the project snapshot. Check the
    /// original owner immediately before both worktree creation and copying.
    pub(super) async fn check_bound_project(&self, task: &AgentTask, repo: &Path) -> Result<()> {
        if task.delegated_by.is_none() {
            return Ok(());
        }
        let id = task.id.clone();
        let verified = self
            .db
            .read(move |tx| crate::delegation::seats::bound(tx, &id))
            .await;
        if let Ok(body) = verified {
            let seen = body.confirmed.seen;
            let until = tokio::time::Instant::now() + self.opening_limit();
            let expected = Path::new(&seen.folder) == repo;
            let same = move || {
                use devbox_harness::settings_hash::same_folder;
                same_folder(Path::new(&seen.folder), &seen.folder_id)
                    && body
                        .checkout
                        .is_none_or(|(path, id)| same_folder(Path::new(&path), &id))
            };
            if expected && matches!(crate::chat::launch::call_tool(until, same).await, Ok(true)) {
                return Ok(());
            }
        }
        Err(crate::AgentsError::FolderInvalid {
            path: repo.display().to_string(),
        }
        .into())
    }

    pub(crate) async fn record_resources(
        &self,
        id: &str,
        resources: crate::tracker::Resources,
    ) -> Result<()> {
        let id = id.to_owned();
        self.db
            .write(move |tx| {
                let mut binding =
                    crate::store::binding(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                binding.resources = resources;
                crate::store::put_binding(tx, &id, &binding)
            })
            .await
            .map_err(|e| internal("record agent resources", e))?;
        Ok(())
    }
    pub(crate) async fn reconcile_resources(&self, task: &AgentTask) -> Result<()> {
        let (Some(path), Some(branch)) = (&task.worktree_path, &task.branch) else {
            return Ok(());
        };
        let Ok(project_id) = task.owner_project() else {
            return Ok(());
        };
        let Some(project) = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| internal("reconcile project", format!("{e:?}")))?
        else {
            return Ok(());
        };
        // Creation reserved an absent deterministic path/ref. Inspect exactly those resources;
        // never remove partial hook-written files or infer rollback from a process error.
        let path_exists = std::fs::symlink_metadata(path).is_ok();
        let branch_exists = devbox_git::branches(Path::new(&project.path))
            .await
            .ok()
            .map(|refs| refs.iter().any(|r| r == branch));
        let records = devbox_git::run::output(
            Path::new(&project.path),
            &["worktree", "list", "--porcelain", "-z"],
        )
        .await
        .ok()
        .and_then(|(code, out, _)| (code == 0).then_some(out));
        let registered = records.as_ref().map(|out| {
            out.split_terminator('\0')
                .any(|field| field == format!("worktree {path}"))
        });
        // Owned stays owned only while its directory, its branch and that directory's
        // registration on that branch are all exactly there, so cleanup can remove them.
        let exact = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
            && branch_exists == Some(true)
            && records.as_ref().is_some_and(|out| {
                out.split("\0\0").any(|record| {
                    let fields: Vec<_> = record.split('\0').collect();
                    fields.first() == Some(&format!("worktree {path}").as_str())
                        && fields.contains(&format!("branch refs/heads/{branch}").as_str())
                })
            });
        let observed = crate::tracker::Resources::Partial {
            path_exists,
            branch_exists,
            worktree_registered: registered,
        };
        let id = task.id.clone();
        self.db
            .write(move |tx| {
                let mut binding =
                    crate::store::binding(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                if exact && binding.resources == crate::tracker::Resources::Owned {
                    return Ok(());
                }
                binding.resources = observed;
                crate::store::put_binding(tx, &id, &binding)
            })
            .await
            .map_err(|e| internal("record agent resources", e))?;
        if !path_exists && branch_exists == Some(false) && registered == Some(false) {
            self.remove_agy_hooks(task);
            self.update(&task.id, move |t| {
                t.branch = None;
                t.worktree_path = None;
                t.location = crate::model::TaskLocation::Project;
                t.workdir = project.path;
                t.updated_ms = now_ms();
                true
            })
            .await?;
        }
        Ok(())
    }
}
