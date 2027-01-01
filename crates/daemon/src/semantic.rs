//! Resolve a snapshot twice. The app submits only the compare identity and a repository-relative path.
use super::state::Services;
use devbox_agents::{AgentsError, TaskLocation, compare::ComparisonFile, state::AgentState};
use devbox_folders::{FolderFileQuery, FoldersService};
use devbox_lsp::{
    LspError, SemanticQuery, SemanticReason, SemanticReport,
    semantic::{SemanticInput, VerifiedText, vacant, valid_path},
};
use devbox_protocol::Fail;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use SemanticReason::{Changed, OutsideProject, Untrusted};
type Read<T> = Result<T, SemanticReason>;

// Interactive only. Do not queue language server starts behind an earlier comparison.
static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(PartialEq)]
struct Grant {
    project_id: String,
    project: PathBuf,
    approval: Option<String>,
    created: i64,
    folder: PathBuf,
}

async fn grant(s: &Services, id: &str) -> Read<Grant> {
    let task = s.agents.get(id).await.map_err(|_| Changed)?;
    if task.id != id || task.state == AgentState::Closed {
        return Err(Changed);
    }
    let project_id = task.owner_project().map_err(|_| OutsideProject)?;
    let checked = s
        .projects
        .check_run_snapshot(project_id)
        .await
        .map_err(|_| Untrusted)?;
    let approval = checked.authorized.ok_or(Untrusted)?;
    let project = PathBuf::from(approval.canonical_path());
    let folder = PathBuf::from(&task.workdir);
    if approval.project_id() != project_id
        || (task.location == TaskLocation::Project && project != folder)
        || tokio::fs::canonicalize(&folder)
            .await
            .map_err(|_| OutsideProject)?
            != folder
    {
        return Err(OutsideProject);
    }
    Ok(Grant {
        project_id: project_id.to_owned(),
        project,
        approval: checked.approval_stamp,
        created: task.created_ms,
        folder,
    })
}

async fn source(s: &Services, query: &SemanticQuery) -> Read<ComparisonFile> {
    s.agents
        .comparison_file(&query.id, &query.path, &query.expect)
        .await
        .map_err(|error| match error {
            Fail::Domain(AgentsError::InputTooLarge { .. }) => SemanticReason::Limited,
            Fail::Domain(AgentsError::UnsafeWorktree | AgentsError::NotInProject) => OutsideProject,
            Fail::Domain(AgentsError::ProjectTrustRequired { .. }) => Untrusted,
            Fail::Domain(
                AgentsError::ListChanged
                | AgentsError::WorktreeGone
                | AgentsError::StateChanged { .. },
            ) => Changed,
            _ => SemanticReason::Unavailable,
        })
}

fn relative(root: &Path, folder: &Path, path: &str) -> Read<String> {
    if !valid_path(path) || !folder.starts_with(root) {
        return Err(OutsideProject);
    }
    let absolute = root.join(path);
    let local = absolute
        .strip_prefix(folder)
        .ok()
        .and_then(Path::to_str)
        .filter(|p| valid_path(p))
        .ok_or(OutsideProject)?;
    Ok(local.into())
}

fn same(a: &ComparisonFile, b: &ComparisonFile) -> bool {
    a.project_id == b.project_id
        && a.root == b.root
        && a.workdir == b.workdir
        && a.base_identity == b.base_identity
        && a.path == b.path
        && a.from_path == b.from_path
        && a.before == b.before
        && a.current == b.current
}

/// A separate read-only folder view avoids evicting a user's active editor/folder views.
struct Access {
    folders: Arc<FoldersService>,
    view: String,
    registered: bool,
}
impl Access {
    async fn open(s: &Services, source: &ComparisonFile, grant: &Grant) -> Read<Self> {
        if source.workdir != grant.folder || source.project_id != grant.project_id {
            return Err(Changed);
        }
        let folders = FoldersService::new(s.paths.private_dirs());
        let view = folders
            .open(source.workdir.clone())
            .await
            .map_err(|_| OutsideProject)?;
        if Path::new(&view.path) != source.workdir {
            return Err(OutsideProject);
        }
        Ok(Self {
            folders,
            view: view.id,
            registered: grant.project == source.workdir,
        })
    }

    async fn text(&self, s: &Services, source: &ComparisonFile, path: &str) -> Read<String> {
        if !valid_path(path) {
            return Err(OutsideProject);
        }
        let file = self
            .folders
            .read(FolderFileQuery {
                view: self.view.clone(),
                path: path.to_owned(),
            })
            .await
            .map_err(|_| OutsideProject)?;
        if file.unreadable.is_some() || file.size > 512 * 1024 {
            return Err(SemanticReason::Limited);
        }
        let text = file.text.ok_or(OutsideProject)?;
        if self.registered {
            let key = devbox_documents::DocKey {
                root: format!("project:{}", source.project_id),
                path: path.to_owned(),
            };
            let disk = s
                .documents
                .code_authority_at(
                    &key,
                    None,
                    &source.workdir,
                    tokio_util::sync::CancellationToken::new(),
                )
                .await
                .map_err(|_| OutsideProject)?;
            if disk.key != key || disk.rev.is_none() || disk.text.as_deref() != Some(text.as_str())
            {
                return Err(Changed);
            }
        }
        Ok(text)
    }

    async fn check(
        &self,
        s: &Services,
        source: &ComparisonFile,
        path: &str,
    ) -> Read<Option<String>> {
        if source.current.is_none() || source.from_path.is_some() {
            let old = source.from_path.as_ref().unwrap_or(&source.path);
            let local = relative(&source.root, &source.workdir, old)?;
            let old_path = source.workdir.join(&local);
            if s.paths
                .private_dirs()
                .iter()
                .any(|dir| old_path.starts_with(dir))
                || !vacant(&source.workdir, &local).await
            {
                return Err(OutsideProject);
            }
            // A deletion has no current file to pin the held directory through a read.
            if self
                .folders
                .open(source.workdir.clone())
                .await
                .map_err(|_| Changed)?
                .id
                != self.view
            {
                return Err(Changed);
            }
        }
        if let Some(expected) = source.current.as_ref() {
            let current = self.text(s, source, path).await?;
            if current != *expected
                && devbox_documents::decode_text(expected.as_bytes())
                    .is_none_or(|(text, _, _)| text != current)
            {
                return Err(Changed);
            }
            return Ok(Some(VerifiedText::checksum(&current)));
        }
        Ok(None)
    }

    async fn links(&self, s: &Services, source: &ComparisonFile, report: &mut SemanticReport) {
        // Ignore server-provided jumps that are unreadable, outside the owned view or stale.
        let mut files = HashMap::new();
        for row in &mut report.symbols {
            for list in [&mut row.definitions, &mut row.references] {
                for place in list.iter() {
                    if files.len() >= 16 {
                        break;
                    }
                    if !files.contains_key(&place.path) {
                        let text = self.text(s, source, &place.path).await.ok();
                        files.insert(place.path.clone(), text.map(VerifiedText::new));
                    }
                }
                let mut seen = std::collections::HashSet::new();
                list.retain_mut(|place| {
                    let valid = files
                        .get(&place.path)
                        .and_then(|t| t.as_ref())
                        .is_some_and(|text| text.bind(place, &row.name));
                    report.limited |= !valid;
                    valid && seen.insert((place.path.clone(), place.line))
                });
            }
        }
    }
}

async fn analyze(s: &Services, query: &SemanticQuery) -> Read<SemanticReport> {
    let _permit = SLOT.try_acquire().map_err(|_| SemanticReason::Busy)?;
    let approved = grant(s, &query.id).await?;
    let original = source(s, query).await?;
    if original.path != query.path {
        return Err(Changed);
    }
    let path = relative(&original.root, &original.workdir, &original.path)?;
    let from_path = original
        .from_path
        .as_deref()
        .map(|p| relative(&original.root, &original.workdir, p))
        .transpose()?;
    let access = Access::open(s, &original, &approved).await?;
    let digest = access.check(s, &original, &path).await?;
    if grant(s, &query.id).await? != approved {
        return Err(Changed);
    }
    let input = SemanticInput {
        root: original.workdir.clone(),
        project_id: original.project_id.clone(),
        path: path.clone(),
        base_path: original
            .from_path
            .as_ref()
            .unwrap_or(&original.path)
            .clone(),
        before: original.before.clone(),
        current: original.current.clone(),
        base: original.base_identity.clone(),
        from_path,
    };
    let mut report = s.lsp.semantic(query, input).await;
    if report.reason.is_some() {
        return Ok(report);
    }
    access.links(s, &original, &mut report).await;
    let current = source(s, query).await?;
    if !same(&original, &current) || grant(s, &query.id).await? != approved {
        return Err(Changed);
    }
    report.work_digest = access.check(s, &current, &path).await?;
    if report.work_digest != digest {
        return Err(Changed);
    }
    Ok(report)
}

pub(super) async fn read(
    s: Arc<Services>,
    p: SemanticQuery,
) -> Result<SemanticReport, Fail<LspError>> {
    if p.id.trim().is_empty()
        || p.id.len() > 256
        || p.id.chars().any(char::is_control)
        || p.expect.is_empty()
        || p.expect.len() > 256
        || p.expect.chars().any(char::is_control)
        || !valid_path(&p.path)
    {
        return Err(LspError::InvalidInput.into());
    }
    let result = tokio::time::timeout(Duration::from_secs(15), analyze(&s, &p))
        .await
        .unwrap_or(Err(SemanticReason::TimedOut));
    Ok(result.unwrap_or_else(|reason| SemanticReport::unavailable(&p, reason)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repository_locations_stay_in_the_selected_task_folder() {
        let repo = Path::new("/fixture");
        let work = Path::new("/fixture/app");
        assert_eq!(
            relative(repo, work, "app/src/model.ts").as_deref(),
            Ok("src/model.ts")
        );
        for path in [
            "app-old/src/model.ts",
            "other/file",
            "/app/src/a",
            "app/../sibling",
            "app/.git/config",
        ] {
            assert_eq!(relative(repo, work, path), Err(OutsideProject));
        }
    }
    #[tokio::test]
    async fn an_unknown_owner_cannot_reach_a_language_server() {
        let home = tempfile::tempdir().expect("owned");
        let s = crate::build_services_for_test(home.path());
        let p = SemanticQuery {
            id: "gone".into(),
            path: "src/lib.rs".into(),
            expect: "missing".into(),
        };
        assert!(matches!(grant(&s, &p.id).await, Err(Changed)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn jumps_use_the_held_worktree_and_refuse_missing_or_linked_files() {
        let home = tempfile::tempdir().expect("owned");
        let s = crate::build_services_for_test(home.path());
        let fixture = tempfile::tempdir().expect("tree");
        let root = fixture.path().join("work");
        std::fs::create_dir(&root).expect("work");
        let raw = "\u{feff}abc\r\n";
        std::fs::write(root.join("inside.rs"), raw).expect("file");
        std::fs::write(fixture.path().join("elsewhere.rs"), "add()").expect("foreign");
        std::os::unix::fs::symlink("../elsewhere.rs", root.join("link.rs")).expect("link");
        let mut file = ComparisonFile {
            root: root.clone(),
            workdir: root.clone(),
            project_id: "p".into(),
            path: "inside.rs".into(),
            before: None,
            current: Some(raw.into()),
            from_path: None,
            base_identity: "base".into(),
        };
        let mut approved = Grant {
            project: fixture.path().join("original"),
            project_id: "wrong".into(),
            approval: None,
            created: 1,
            folder: root.clone(),
        };
        assert!(matches!(
            Access::open(&s, &file, &approved).await,
            Err(Changed)
        ));
        approved.project_id = "p".into();
        let access = Access::open(&s, &file, &approved).await.expect("view");
        let checksum = access.check(&s, &file, "inside.rs").await.expect("owned");
        // folders.read delivers UTF-8 text without a BOM, with CRLF normalized to LF.
        assert_eq!(
            checksum.as_deref(),
            Some("edeaaff3f1774ad2888673770c6d64097e391bc362d7d6fb34982ddf0efd18cb")
        );
        for path in ["link.rs", "missing.rs", "../elsewhere.rs"] {
            assert!(access.text(&s, &file, path).await.is_err());
        }
        file.current = None;
        file.before = Some("add()".into());
        assert!(access.check(&s, &file, "inside.rs").await.is_err());
        file.path = "deleted.rs".to_owned();
        let removed = access
            .check(&s, &file, "deleted.rs")
            .await
            .expect("deleted");
        assert_eq!(removed, None);
        std::fs::rename(&root, fixture.path().join("moved")).expect("replace");
        std::fs::create_dir(&root).expect("new");
        std::fs::write(root.join("inside.rs"), "add()").expect("reused");
        assert!(access.check(&s, &file, "deleted.rs").await.is_err());
        assert!(access.text(&s, &file, "inside.rs").await.is_err());
    }
}
