//! An undo refers to the stopped invocation and to the service graph that actually ran.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) fn verify(run: &Run, request: &UndoStop) -> R<()> {
    if run.kind != RunKind::Service
        || run.state != RunState::Stopped
        || run.attempt_id.is_none()
        || run.attempt_id != request.attempt_id
        || run.graph_fingerprint.is_none()
        || run.graph_fingerprint != request.graph_fingerprint
    {
        return Err(RuntimeError::StateChanged.into());
    }
    Ok(())
}

/// Include only this service and its transitive prerequisites, even when the service
/// itself was started for a different root. An allocated port is not a definition.
pub(super) fn fingerprint(graph: &PreparedGraph, root: &str) -> String {
    let mut wanted = HashSet::from([root]);
    let mut steps = Vec::new();
    for def in graph.nodes.iter().rev() {
        if !wanted.contains(def.id()) {
            continue;
        }
        wanted.extend(def.dependencies().iter().map(String::as_str));
        let mut step = def.clone();
        if graph.automatic_ports.contains(def.id()) {
            match &mut step {
                RunDef::Task(d) => d.env.remove("DEVBOX_PORT"),
                RunDef::Service(d) => d.env.remove("DEVBOX_PORT"),
                RunDef::Schedule(_) => None,
            };
        }
        steps.push((step, graph.windows.get(def.id()).map(|w| &w.cwd)));
    }
    let bytes = serde_json::to_vec(&(&graph.owner, &graph.worktree, steps))
        .expect("serializable service graph");
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fake_manager_test_support::in_a_fake_manager,
        personal_run_tests::{fixture, folder},
    };

    #[tokio::test]
    async fn undo_requires_the_stopped_attempt_unchanged_graph_and_no_live_successor() {
        if !in_a_fake_manager(
            module_path!(),
            "undo_requires_the_stopped_attempt_unchanged_graph_and_no_live_successor",
        ) {
            return;
        }
        let f = fixture().await;
        let cwd = folder(&f, "work");
        let service = |command: &str| {
            RunDef::Service(ServiceDef {
                id: "web".into(),
                command: command.into(),
                cwd: Some(cwd.clone()),
                ..Default::default()
            })
        };
        let define = |def, expected: Option<Definition>| {
            f.runs.define(DefineRun {
                owner: Some(RunOwner::Personal),
                project_id: None,
                def,
                save_to: SaveTo::ThisPc,
                expect: expected.map(Box::new).map(DefineExpectation::Existing),
            })
        };
        define(service("first"), None).await.expect("first");
        let start = || {
            f.runs.start(StartRun {
                owner: Some(RunOwner::Personal),
                project_id: None,
                id: "web".into(),
                worktree: None,
            })
        };
        let id = start().await.expect("started").id;
        let request = || RunId { run_id: id.clone() };
        define(
            service("changed"),
            Some(Definition {
                def: service("first"),
                source: DefinitionSource::ThisPc,
            }),
        )
        .await
        .expect("edit");
        let undo = |run: &Run| UndoStop {
            run_id: id.clone(),
            attempt_id: run.attempt_id.clone(),
            graph_fingerprint: run.graph_fingerprint.clone(),
        };
        let stopped = f.runs.stop(request()).await.expect("stopped");
        let changed = |r| assert!(matches!(r, Err(Fail::Domain(RuntimeError::StateChanged))));
        changed(f.runs.undo_stop(undo(&stopped)).await);
        f.runs.restart(request()).await.expect("explicit restart");
        let stopped = f.runs.stop(request()).await.expect("stop again");
        let mut stale = undo(&stopped);
        stale.attempt_id = Some("older".into());
        changed(f.runs.undo_stop(stale).await);
        f.runs.undo_stop(undo(&stopped)).await.expect("unchanged");
        let stopped = f.runs.stop(request()).await.expect("stop again");
        start().await.expect("replacement");
        changed(f.runs.undo_stop(undo(&stopped)).await);
        assert_eq!(
            f.runs
                .runs(RunsQuery::default())
                .await
                .expect("runs")
                .items
                .len(),
            2
        );
    }
}
