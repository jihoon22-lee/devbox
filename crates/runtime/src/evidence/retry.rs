//! Never accept a command, environment or working folder as a recheck input.
use super::*;
use crate::graph::StartTarget;

pub(super) fn review(stored: &StoredRun, proof: &Proof, snapshot: Option<String>) -> RecheckRun {
    RecheckRun {
        run_id: stored.run.id.clone(),
        expect: digest(&(
            &snapshot,
            &proof.binding,
            &proof.nonce,
            &proof.folders,
            &proof.source,
            &stored.run.attempt_id,
            &stored.run.exit,
            stored.run.state,
        )),
        snapshot,
    }
}

/// One graph may start in multiple directories. Bind the physical directory of
/// every definition this root depends on, even if those paths were typed by hand.
pub(super) fn folder_binding(
    graph: &PreparedGraph,
    root: &str,
    ids: &crate::folder_identity::FolderIds,
) -> Option<String> {
    let mut needed = std::collections::HashSet::from([root]);
    let mut folders = std::collections::BTreeMap::new();
    for node in graph.nodes.iter().rev() {
        if !needed.contains(node.id()) {
            continue;
        }
        needed.extend(node.dependencies().iter().map(String::as_str));
        let path = crate::personal::stored_folder(node);
        folders.insert(node.id(), (path, ids.get(path)?));
    }
    (needed.len() == folders.len()).then(|| digest(&folders))
}

impl RuntimeService {
    async fn original(&self, p: &RecheckRun) -> R<(StoredRun, Proof)> {
        let id = p.run_id.clone();
        let (row, proof) = self
            .db
            .read(move |tx| Ok((run_store::get(tx, &id)?, read_proof(tx, &id)?)))
            .await
            .internal("find reviewed check")?;
        let (Some(stored), Some(proof)) = (row, proof) else {
            return Err(RuntimeError::StateChanged.into());
        };
        if !proof.ended
            || proof.source.is_none()
            || proof.folders.is_none()
            || proof.binding != binding(&stored)
            || proof.attempt != stored.run.attempt_id
            || stored.run.kind == RunKind::Service
            || stored.run.state.is_live()
            || review(&stored, &proof, p.snapshot.clone()) != *p
        {
            return Err(RuntimeError::StateChanged.into());
        }
        Ok((stored, proof))
    }

    /// The daemon uses this to choose the agent's worktree ownership and trust checks.
    pub async fn recheck_agent(&self, p: &RecheckRun) -> R<Option<String>> {
        let (stored, _) = self.original(p).await?;
        Ok(stored.run.agent_id)
    }

    pub async fn recheck(&self, p: RecheckRun) -> R<Run> {
        let (value, _) = self.original(&p).await?;
        if value.run.kind == RunKind::AgentTest {
            return Err(RuntimeError::StateChanged.into());
        }
        let prepared = self
            .authorize_target(&StartTarget {
                owner: RunOwner::of(value.run.project_id.as_deref()),
                id: value.run.def_id,
                worktree: value.worktree,
            })
            .await?;
        self.submit_recheck(p, prepared).await
    }

    pub(crate) async fn submit_recheck(&self, p: RecheckRun, mut graph: PreparedGraph) -> R<Run> {
        let (value, proof) = self.original(&p).await?;
        let run = &value.run;
        let Some(RunDef::Task(def)) = graph.nodes.last() else {
            return Err(RuntimeError::StateChanged.into());
        };
        if graph.owner != RunOwner::of(run.project_id.as_deref())
            || graph.worktree != value.worktree
            || graph.agent_test != (run.kind == RunKind::AgentTest)
            || run.def_id != def.id
            || value.source_cwd != def.cwd
            || graph.sources.get(&def.id) != proof.source.as_ref()
        {
            return Err(RuntimeError::StateChanged.into());
        }
        graph.origin = RunOrigin::Recheck;
        let folders = self.folder_ids(graph.nodes.iter()).await;
        if folder_binding(&graph, &def.id, &folders) != proof.folders {
            return Err(RuntimeError::StateChanged.into());
        }
        if let Some(expected) = p.snapshot.as_ref() {
            let current = inputs::capture(&value, proof.source.as_deref()).await;
            if current.as_ref().map(digest).as_ref() != Some(expected) {
                return Err(RuntimeError::StateChanged.into());
            }
        }
        graph.folder_ids = folders;
        graph.previous = Some(review(&value, &proof, None));
        self.start_prepared_graph(graph).await
    }
}
