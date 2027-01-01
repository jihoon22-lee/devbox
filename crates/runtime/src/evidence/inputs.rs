//! Hash the active definitions before port allocation and environment expansion.
//! Re-reading the source must never start a graph, open a socket or read a secret.
use super::{CodeSnapshot, digest};
use crate::{
    Definition, DefinitionSource, MergedDefinitions, RunDef, RunKind, RunOwner, RuntimeService,
    TaskDef, merge, run_store::StoredRun,
};
use std::collections::BTreeMap;

pub(crate) fn sources(defs: &MergedDefinitions, ordered: &[String]) -> BTreeMap<String, String> {
    let active: BTreeMap<_, _> = defs.defs.iter().map(|d| (d.def.id(), d)).collect();
    let mut out = BTreeMap::<String, String>::new();
    for id in ordered {
        let Some(def) = active.get(id.as_str()) else {
            continue;
        };
        let Some(parents) = def
            .def
            .dependencies()
            .iter()
            .map(|id| out.get(id))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let fingerprint = digest(&(def, parents));
        out.insert(id.clone(), fingerprint);
    }
    out
}

pub(super) async fn definition(service: &RuntimeService, value: &StoredRun) -> Option<String> {
    let run = &value.run;
    let owner = RunOwner::of(run.project_id.as_deref());
    let defs = if run.kind == RunKind::AgentTest {
        let id = run.project_id.clone()?;
        let result = service
            .projects
            .config(devbox_projects::GetProjectConfig { id })
            .await
            .ok()?;
        if result.error.is_some() {
            return None;
        }
        let def = RunDef::Task(TaskDef {
            id: "[agent] test".into(),
            command: result.config.agent.test?,
            cwd: value.source_cwd.clone(),
            ..Default::default()
        });
        MergedDefinitions {
            defs: vec![Definition {
                def,
                source: DefinitionSource::ProjectFile,
            }],
            shadowed: Vec::new(),
        }
    } else {
        let file = if let Some(id) = owner.project_id() {
            service
                .projects
                .run_config_status(id)
                .await
                .ok()?
                .config
                .definitions()
        } else {
            Vec::new()
        };
        let (local, _) = service.local(&owner).await.ok()?;
        merge(file, local).ok()?
    };
    if !defs
        .defs
        .iter()
        .any(|d| d.def.id() == run.def_id && matches!(d.def, RunDef::Task(_)))
    {
        return None;
    }
    let order = defs.order_for(&run.def_id);
    sources(&defs, &order).remove(&run.def_id)
}

/// Shared by one criteria read. Never reuse across RPC calls or across folders.
#[derive(Default)]
pub struct CriterionScope {
    pub(super) base: std::sync::OnceLock<String>,
    #[cfg(target_os = "linux")]
    observed: tokio::sync::OnceCell<(
        std::path::PathBuf,
        Option<devbox_git::verification::WorktreeSnapshot>,
    )>,
}

pub(super) async fn capture(value: &StoredRun, source: Option<&str>) -> Option<CodeSnapshot> {
    observe(value, source, &CriterionScope::default()).await
}

#[cfg(target_os = "linux")]
pub(super) async fn observe(
    value: &StoredRun,
    source: Option<&str>,
    scope: &CriterionScope,
) -> Option<CodeSnapshot> {
    if value.windows.is_some() || value.run.windows.is_some() || value.run.kind == RunKind::Service
    {
        return None;
    }
    let definition = source?.to_owned();
    let cwd = std::path::Path::new(value.source_cwd.as_deref()?);
    if !cwd.is_absolute() {
        return None;
    }
    let root = scope.base.get().map_or(cwd, std::path::Path::new);
    let (folder, snapshot) = scope
        .observed
        .get_or_init(|| async {
            (
                root.to_owned(),
                devbox_git::verification::capture(root).await,
            )
        })
        .await;
    if folder != root {
        return None;
    }
    let observed = snapshot.clone()?;
    if root != cwd && devbox_git::verification::root_identity(cwd).await? != observed.worktree {
        return None;
    }
    Some(CodeSnapshot {
        checkout: Some(observed.worktree.clone()),
        head: observed.head,
        index: observed.index,
        changes: observed.changes,
        worktree: digest(&(
            observed.worktree,
            cwd,
            &value.worktree,
            &value.run.project_id,
        )),
        definition,
    })
}
#[cfg(not(target_os = "linux"))]
pub(super) async fn observe(
    _: &StoredRun,
    _: Option<&str>,
    _: &CriterionScope,
) -> Option<CodeSnapshot> {
    None
}
