use super::*;
use crate::evidence_model::{BlockedStart, RunDependency, RunLineage};
use crate::secret_input::SecretDefinition;
type Parents = std::collections::BTreeMap<String, RunDependency>;

impl RuntimeService {
    pub(super) async fn start_graph(
        &self,
        prepared: PreparedGraph,
        replacement: Option<StoredRun>,
        mut reserved: Option<OwnedMutexGuard<()>>,
        started: &mut Vec<StartedRun>,
        current: &mut Option<String>,
    ) -> R<Run> {
        let execution = self.execution()?;
        // EnvironmentFile must exist before any DB row or unit is created.
        if !execution.paths.instance_config_dir.join("env").is_file() {
            return Err(RuntimeError::DefInvalid {
                id: prepared
                    .nodes
                    .last()
                    .expect("nonempty prepared graph")
                    .id()
                    .into(),
                reason: "captured instance environment is missing; run setup".into(),
            }
            .into());
        }
        let mut last = None;
        let mut parents = Parents::default();
        let count = prepared.nodes.len();
        let bound = prepared.previous.is_some() || prepared.workflow_request.is_some();
        let mut folders = if bound {
            prepared.folder_ids.clone()
        } else if prepared
            .nodes
            .iter()
            .any(|node| matches!(node, RunDef::Task(_)))
        {
            self.folder_ids(prepared.nodes.iter()).await
        } else {
            Default::default()
        };
        for (index, def) in prepared.nodes.iter().enumerate() {
            // No step owns an error between a successful prerequisite and the next row.
            *current = None;
            self.check_starting()?;
            let final_node = index + 1 == count;
            let undoing = final_node && reserved.is_some();
            let identity = if undoing {
                reserved.take()
            } else {
                self.service_start_lock(&prepared, def).await
            };
            self.check_starting()?;
            if !final_node && let Some(run) = self.running_dependency(&prepared, def).await? {
                // Reused as it is, even from an older definition; `started` lists only launches.
                drop(identity);
                *current = Some(run.id.clone());
                last = Some(
                    self.settle_with_history(&prepared, &mut parents, run, def, final_node, true)
                        .await?,
                );
                continue;
            }
            let existing = replacement.as_ref().filter(|_| final_node);
            let id = existing
                .map(|v| v.run.id.clone())
                .or_else(|| {
                    prepared
                        .workflow_request
                        .as_ref()
                        .filter(|_| final_node)
                        .map(|v| v.request().simple().to_string())
                })
                .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
            let guard = self.run_lock(&id).await;
            if undoing && self.stored(&id).await?.run != existing.expect("reserved restart").run {
                return Err(RuntimeError::StateChanged.into());
            }
            // An earlier step had time to replace the folder, and a unit follows links.
            // This stands before the old run of a restart is stopped.
            if prepared.owner == RunOwner::Personal || bound {
                let stored = crate::personal::stored_folder(def);
                self.folders
                    .unchanged(
                        &execution.paths,
                        def.id(),
                        stored,
                        prepared.folder_ids.get(stored),
                    )
                    .await?;
            }
            // A prerequisite can replace the next task's directory. An
            // unverified folder must not produce a future retry capability.
            let actual = crate::personal::stored_folder(def);
            if !bound
                && let Some(expected) = folders.get(actual)
                && self
                    .folders
                    .unchanged(&execution.paths, def.id(), actual, Some(expected))
                    .await
                    .is_err()
            {
                folders.remove(actual);
            }
            // Checked after the folder, which may take seconds to answer.
            self.check_starting()?;
            let (kind, restart) = match def {
                RunDef::Task(_) => (
                    if prepared.agent_test {
                        RunKind::AgentTest
                    } else if final_node && prepared.schedule.is_some() {
                        RunKind::Scheduled
                    } else {
                        RunKind::Task
                    },
                    RestartPolicy::No,
                ),
                RunDef::Service(d) => (RunKind::Service, d.restart),
                RunDef::Schedule(_) => unreachable!("preflight rejects schedules"),
            };
            if let Some(existing) = existing {
                if let Some(reference) = existing.windows.as_ref().and_then(|w| w.copy.as_ref()) {
                    self.seal_windows_copy(&reference.launch_id).await?;
                }
                self.stop_unit(&existing.run.unit).await?;
                let state = Systemd
                    .show(&existing.run.unit)
                    .await
                    .internal("inspect execution before restart")?;
                if state.load_state != "not-found" {
                    Systemd
                        .reset_failed(&existing.run.unit)
                        .await
                        .internal("reset execution start limit")?;
                }
            }
            let copy_permit = if let Some(copy) = prepared.windows.get(def.id()) {
                let mut copy = copy.clone();
                if let Some(admission) = &prepared.workflow_request {
                    let review = workflow::CopyReview::new(self, admission, &prepared, def)?;
                    review.check(&self.db, execution).await?;
                    copy.review = Some(Arc::new(review));
                }
                Some(
                    self.reserve_windows_copy(
                        copy,
                        id.clone(),
                        launch::unit_name(&id, &execution.paths),
                    )
                    .await?,
                )
            } else {
                None
            };
            let secret_definition = if !crate::secret_input::requires(def) {
                None
            } else if let Some(delivery) = &prepared.workflow_request {
                Some(SecretDefinition::Workflow(
                    delivery.node(&prepared, actual)?,
                ))
            } else {
                Some(SecretDefinition::Direct(def.clone()))
            };
            let mut value = StoredRun {
                source_cwd: match def {
                    RunDef::Task(d) => d.cwd.clone(),
                    RunDef::Service(d) => d.cwd.clone(),
                    _ => None,
                },
                secret_definition,
                windows: prepared.windows.get(def.id()).map(|w| {
                    crate::windows::WindowsDefinition {
                        cwd: w.cwd.clone(),
                        def: def.clone(),
                        copy: copy_permit.as_ref().map(|p| p.reference.clone()),
                    }
                }),
                schedule: prepared.schedule.clone().filter(|_| final_node),
                run: Run {
                    id: id.clone(),
                    project_id: prepared.owner.project_id().map(str::to_owned),
                    def_id: def.id().into(),
                    kind,
                    state: RunState::Starting,
                    exit: None,
                    started_ms: now_ms(),
                    ended_ms: None,
                    restarts: 0,
                    unit: launch::unit_name(&id, &execution.paths),
                    ready: false,
                    pid: None,
                    port: match def {
                        RunDef::Task(d) => d.env.get("DEVBOX_PORT"),
                        RunDef::Service(d) => d.env.get("DEVBOX_PORT"),
                        _ => None,
                    }
                    .and_then(|s| s.parse().ok()),
                    attempt_id: None,
                    graph_fingerprint: (kind == RunKind::Service)
                        .then(|| undo::fingerprint(&prepared, def.id())),
                    agent_id: prepared
                        .agent_test
                        .then(|| prepared.worktree.clone())
                        .flatten(),
                    windows: prepared.windows.get(def.id()).map(|w| WindowsRun {
                        directory: w.cwd.clone(),
                        notice: crate::windows::EXECUTION_NOTICE.into(),
                    }),
                },
                restart,
                start_limit: if let RunDef::Service(d) = def {
                    Some(d.start_limit.clone())
                } else {
                    None
                },
                worktree: prepared.worktree.clone(),
                start_limit_notified: false,
            };
            let lineage = RunLineage {
                run_id: id.clone(),
                started_ms: value.run.started_ms,
                origin: prepared.origin,
                previous: if final_node {
                    prepared.previous.as_ref().map(|prior| prior.run_id.clone())
                } else {
                    None
                },
                dependencies: def
                    .dependencies()
                    .iter()
                    .filter_map(|name| parents.get(name).cloned())
                    .collect(),
                blocked_by: None,
                blocked: Vec::new(),
            };
            let proof = self.begin_proof(&value, &prepared, &folders, lineage).await;
            self.check_starting()?;
            workflow::validate_step(&prepared, actual).await?;
            self.save_start_with_proof(&value, Some(proof)).await?;
            *current = Some(id.clone());
            if let Some(permit) = &copy_permit {
                permit.submitted().await?;
            }
            let mut args = launch::unit_args_with_executable(
                def,
                &id,
                &execution.paths,
                execution.slice.as_deref(),
                &execution.executable,
            );
            if prepared.owner == RunOwner::Personal || prepared.previous.is_some() {
                let path = crate::personal::stored_folder(def);
                launch::keep_in_folder(
                    &mut args,
                    path,
                    prepared.folder_ids.get(path).or_else(|| folders.get(path)),
                );
            } else if !prepared.windows.contains_key(def.id())
                && let Some(expected) = folders.get(actual)
            {
                launch::keep_in_folder(&mut args, actual, Some(expected));
            }
            let ambiguous = match Systemd.run_transient(&args).await {
                Ok(()) => false,
                Err(devbox_core::CoreError::CommandUnavailable { .. }) => {
                    value.run.state = RunState::Failed;
                    value.run.ended_ms = Some(now_ms());
                    self.save_run(&value).await?;
                    return Err(Fail::Internal("start transient execution failed".into()));
                }
                // Once the helper was spawned, only observation can settle a lost reply.
                Err(_) => true,
            };
            if let Some(permit) = &copy_permit {
                permit.launched().await?;
            }
            started.push(StartedRun {
                id: id.clone(),
                kind,
            });
            // Keep the run lock through the first observation. A late reply or a
            // replacement must never reconcile a different submission.
            let observed = self.observe_submission(&value, ambiguous).await;
            drop(guard);
            drop(identity);
            let run = observed?;
            last = Some(
                self.settle_with_history(&prepared, &mut parents, run, def, final_node, false)
                    .await?,
            );
        }
        Ok(last.expect("preflight requires requested definition"))
    }

    async fn settle_with_history(
        &self,
        graph: &PreparedGraph,
        parents: &mut Parents,
        run: Run,
        def: &RunDef,
        final_node: bool,
        reused: bool,
    ) -> R<Run> {
        let observed = self.settle(run.clone(), def, final_node).await;
        match observed {
            Ok(now) => {
                let changed_definition = if reused {
                    now.graph_fingerprint
                        .as_deref()
                        .map(|old| old != undo::fingerprint(graph, def.id()))
                } else {
                    Some(false)
                };
                let inherited = def.dependencies().iter().any(|dependency| {
                    parents
                        .get(dependency)
                        .is_none_or(|d| d.changed_definition != Some(false))
                });
                let changed_definition = if inherited && changed_definition == Some(false) {
                    None
                } else {
                    changed_definition
                };
                parents.insert(
                    def.id().to_owned(),
                    RunDependency {
                        definition: def.id().into(),
                        run_id: now.id.clone(),
                        attempt_id: now.attempt_id.clone(),
                        reused,
                        changed_definition,
                    },
                );
                Ok(now)
            }
            Err(error) => {
                if !final_node
                    && let Fail::Domain(
                        RuntimeError::DependencyFailed { attempt_id, .. }
                        | RuntimeError::NotReady { attempt_id, .. },
                    ) = &error
                {
                    // A launch can have multiple unrelated roots. Only record a downstream request.
                    let mut failed = std::collections::HashSet::from([def.id()]);
                    let mut requested = def.id();
                    for node in &graph.nodes {
                        if node
                            .dependencies()
                            .iter()
                            .any(|name| failed.contains(name.as_str()))
                        {
                            failed.insert(node.id());
                            requested = node.id();
                        }
                    }
                    let blocked = BlockedStart {
                        requested: requested.into(),
                        origin: graph.origin,
                        blocked_by: run.id.clone(),
                        attempt_id: attempt_id.clone(),
                        at_ms: now_ms(),
                    };
                    let rejected = graph
                        .nodes
                        .iter()
                        .filter(|n| failed.contains(n.id()) && n.id() != def.id())
                        .map(|n| {
                            (
                                n.id().to_owned(),
                                crate::personal::stored_folder(n).to_owned(),
                            )
                        })
                        .collect();
                    self.blocked_start(run, blocked, rejected).await?;
                }
                Err(error)
            }
        }
    }
}
