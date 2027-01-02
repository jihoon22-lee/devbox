use super::state::Services;
use devbox_projects as projects;
use devbox_protocol::system::{DaemonInfo, Info, Ping, Pong};
use devbox_protocol::{NameCollector, Router};
use std::sync::Arc;

pub fn router(s: Arc<Services>) -> Router<Services> {
    let test_instance = s.paths.instance.as_str().starts_with("test-");
    let router = Router::new(s)
        .register::<Ping, _, _>(|s, _, _| async move {
            Ok(Pong {
                daemon_id: s.daemon_id.clone(),
                version: s.version.into(),
                uptime_ms: s.started.elapsed().as_millis() as i64,
            })
        })
        .register::<Info, _, _>(|s, _, _| async move {
            Ok(DaemonInfo {
                version: s.version.into(),
                instance: s.paths.instance.as_str().into(),
                pid: std::process::id(),
                started_ms: s.started_ms,
                data_dir: s.paths.data_dir.display().to_string(),
                config_path: s.paths.config_dir.join("config.toml").display().to_string(),
                startup_problems: s.startup.problems(s.activity.records_nothing()),
                home_dir: Some(s.paths.home.display().to_string()),
                notes_vault: s.notes_vault().map(|vault| vault.display().to_string()),
                notes_vault_real: s.notes_vault_real().await,
            })
        })
        .register::<devbox_protocol::system::Performance, _, _>(|s, _, _| async move {
            s.runs
                .sample_process(devbox_observe::daemon_performance())
                .await
                .map_err(devbox_protocol::Fail::Domain)
        })
        .register::<devbox_protocol::system::Doctor, _, _>(|s, _, p| async move {
            s.doctor.check(p.only).await
        })
        .register::<devbox_protocol::system::RefreshEnv, _, _>(|s, _, _| async move {
            s.doctor.refresh().await
        })
        .register::<projects::ProjectsList, _, _>(|s, _, p| async move { s.projects.list(p).await })
        .register::<projects::ProjectsActivityProfiles, _, _>(|s, _, p| async move {
            s.projects.activity_profiles(p).await
        })
        .register::<projects::ProjectsSetActivityAliases, _, _>(|s, _, p| async move {
            s.projects.set_activity_aliases(p).await
        })
        .register::<projects::ProjectsAdd, _, _>(|s, _, p| async move { s.projects.add(p).await })
        .register::<projects::ProjectsRemove, _, _>(
            |s, _, p| async move { s.projects.remove(p).await },
        )
        .register::<projects::ProjectsScan, _, _>(|s, _, p| async move { s.projects.scan(p).await })
        .register::<projects::ProjectsConfig, _, _>(
            |s, _, p| async move { s.projects.config(p).await },
        )
        .register::<projects::ProjectsTrustPreview, _, _>(|s, _, p| async move {
            super::trust::preview(s, p).await
        })
        .register::<projects::ProjectsTrustApprove, _, _>(|s, _, p| async move {
            s.projects.trust_approve(p).await
        })
        .register::<projects::ProjectsSummary, _, _>(|s, _, p| async move {
            super::launch::summary(s, p).await
        })
        .register::<projects::ProjectsLaunch, _, _>(|s, _, p| async move {
            super::launch::launch(s, p).await
        })
        .register::<projects::ProjectsClone, _, _>(|s, _, p| async move {
            s.projects.clone_repository(p).await
        })
        .register::<projects::ProjectsSetFavorite, _, _>(|s, _, p| async move {
            s.projects.set_favorite(p).await
        })
        .register::<projects::ProjectsPrompts, _, _>(|s, _, p| async move {
            s.projects.prompts(p).await
        });
    let router = router
        .register::<devbox_observe::ResolveLocation, _, _>(|s, _, p| async move {
            super::locations::resolve(s, p).await
        })
        .register::<devbox_observe::ObserveProblems, _, _>(|s, _, p| async move {
            super::problems::query(s, p).await
        })
        .register::<devbox_observe::ObservePortList, _, _>(|s, _, p| async move {
            super::observe::port_list(s, p).await
        })
        .register::<devbox_observe::ObserveProcesses, _, _>(|s, _, p| async move {
            super::observe::processes(s, p).await
        })
        .register::<devbox_observe::ObserveTerminationStatus, _, _>(|s, _, p| async move {
            s.observe.termination_status(p).await
        })
        .register::<devbox_observe::ObserveTaskResources, _, _>(|s, _, p| async move {
            super::task_resources::read(s, p).await
        })
        .register::<devbox_observe::ObserveKill, _, _>(
            |s, _, p| async move { s.observe.kill(p).await },
        )
        .register::<devbox_observe::ObserveSystem, _, _>(|s, _, _| async move {
            s.observe.system(s.paths.home.clone()).await
        })
        .register::<devbox_observe::ObserveUnits, _, _>(|s, _, _| async move {
            super::observe::units(s).await
        })
        .register::<devbox_observe::LogsOpen, _, _>(|s, ctx, p| async move {
            super::logs::open(s, ctx, p).await
        })
        .register::<devbox_observe::LogsSearch, _, _>(|s, ctx, p| async move {
            super::logs::search(s, ctx, p).await
        })
        .register::<devbox_observe::LogsQuote, _, _>(|s, _, p| async move {
            super::quote::quote(&s.secrets, p).await
        })
        .register::<devbox_runtime::RuntimeContainers, _, _>(|s, ctx, _| async move {
            super::observe::containers(s, ctx.cancel).await
        })
        .register::<devbox_runtime::RuntimeContainerAction, _, _>(|s, ctx, p| async move {
            s.containers.action(p, ctx.cancel).await
        })
        .register::<devbox_runtime::RuntimeStart, _, _>(
            |s, _, p| async move { s.runs.start(p).await },
        )
        .register::<devbox_runtime::RuntimeStop, _, _>(
            |s, _, p| async move { s.runs.stop(p).await },
        )
        .register::<devbox_runtime::RuntimeUndoStop, _, _>(|s, _, p| async move {
            s.runs.undo_stop(p).await
        })
        .register::<devbox_runtime::RuntimeRestart, _, _>(|s, _, p| async move {
            s.runs.restart(p).await
        })
        .register::<devbox_runtime::RuntimeExited, _, _>(
            |s, _, p| async move { s.runs.exited(p).await },
        )
        .register::<devbox_runtime::RuntimeDetect, _, _>(
            |s, _, p| async move { s.runs.detect(p).await },
        )
        .register::<devbox_runtime::RuntimeSchedules, _, _>(|s, _, p| async move {
            s.runs.schedules(p).await
        })
        .register::<devbox_runtime::RuntimePendingScheduleNotices, _, _>(|s, _, _| async move {
            s.runs.pending_schedule_notices().await
        })
        .register::<devbox_runtime::SchedulePreview, _, _>(|s, _, p| async move {
            s.runs.schedule_preview(p).await
        })
        .register::<devbox_runtime::ScheduleUseConfirm, _, _>(|s, _, p| async move {
            s.runs.schedule_use(p).await
        })
        .register::<devbox_runtime::RuntimeGet, _, _>(|s, _, p| async move { s.runs.get(p).await })
        .register::<devbox_runtime::RuntimeSummary, _, _>(|s, _, p| async move {
            s.runs.summary(p).await
        })
        .register::<devbox_runtime::RuntimeRuns, _, _>(|s, _, p| async move {
            if crate::older_client::VIEWER
                .try_with(|v| v.older)
                .unwrap_or(false)
            {
                s.runs.project_runs(p).await
            } else {
                s.runs.runs(p).await
            }
        })
        .register::<devbox_runtime::RuntimeList, _, _>(
            |s, _, p| async move { s.runs.list(p).await },
        )
        .register::<devbox_runtime::RuntimeOverview, _, _>(|s, _, p| async move {
            s.runs.overview(p).await
        })
        .register::<devbox_runtime::ResolveRunFolder, _, _>(|s, _, p| async move {
            s.runs.resolve_folder(p).await
        })
        .register::<devbox_runtime::RuntimeDefine, _, _>(
            |s, _, p| async move { s.runs.define(p).await },
        )
        .register::<devbox_runtime::RuntimeUndefine, _, _>(|s, _, p| async move {
            s.runs.undefine(p).await
        });
    let router = router
        .register::<devbox_terminal::TerminalAttach, _, _>(|s, ctx, p| async move {
            s.terminal.attach(ctx, p).await
        })
        .register::<devbox_terminal::TerminalWaitInput, _, _>(|s, ctx, p| async move {
            s.terminal.wait_input(ctx, p).await
        })
        .register::<devbox_terminal::TerminalResize, _, _>(|s, ctx, p| async move {
            s.terminal.resize(ctx, p).await
        })
        .register::<devbox_terminal::TerminalList, _, _>(|s, _, p| async move {
            s.terminal.list(p).await
        })
        .register::<devbox_terminal::TerminalCreate, _, _>(|s, _, p| async move {
            s.terminal.create(p).await
        })
        .register::<devbox_terminal::TerminalRename, _, _>(|s, _, p| async move {
            s.terminal.rename(p).await
        })
        .register::<devbox_terminal::TerminalClose, _, _>(|s, _, p| async move {
            s.terminal.close(p).await
        })
        .register::<devbox_terminal::TerminalCurrentDirectory, _, _>(|s, _, p| async move {
            s.terminal.current_directory(p).await
        })
        .register::<devbox_terminal::TerminalSetProject, _, _>(|s, _, p| async move {
            s.terminal.set_project(p).await
        })
        .register::<devbox_terminal::TerminalZellijList, _, _>(|s, _, _| async move {
            Ok(s.terminal.zellij_list().await)
        })
        .register::<devbox_terminal::Profiles, _, _>(
            |s, _, _| async move { Ok(s.terminal.profiles()) },
        );
    let router = router
        .register::<devbox_folders::FoldersOpen, _, _>(|s, _, p| async move {
            super::folders::open(s, p).await
        })
        .register::<devbox_folders::FoldersTree, _, _>(
            |s, _, p| async move { s.folders.tree(p).await },
        )
        .register::<devbox_folders::FoldersRead, _, _>(
            |s, _, p| async move { s.folders.read(p).await },
        )
        .register::<devbox_folders::FoldersFind, _, _>(
            |s, _, p| async move { s.folders.find(p).await },
        )
        .register::<devbox_folders::FoldersChanges, _, _>(|s, _, p| async move {
            s.folders.changes(p).await
        })
        .register::<devbox_folders::FoldersPatch, _, _>(|s, _, p| async move {
            s.folders.patch(p).await
        });
    let router = router
        .register::<devbox_agents::AgentsPins, _, _>(|s, _, _| async move { s.agents.pins().await })
        .register::<devbox_agents::AgentsPinDetail, _, _>(|s, _, p| async move {
            s.agents.pin_detail(p).await
        })
        .register::<devbox_agents::AgentsChangePin, _, _>(|s, _, p| async move {
            s.agents.change_pin(p).await
        })
        .register::<devbox_agents::TaskAttention, _, _>(|s, _, p| async move {
            s.agents.attention(p).await
        })
        .register::<devbox_agents::AgentsSnooze, _, _>(
            |s, _, p| async move { s.agents.snooze(p).await },
        )
        .register::<devbox_agents::AgentsMarkRead, _, _>(|s, _, p| async move {
            s.agents.mark_read(p).await
        })
        .register::<devbox_agents::AgentsPresets, _, _>(|s, _, p| async move {
            s.agents.presets(p).await
        })
        .register::<devbox_agents::AgentsPresetSave, _, _>(|s, _, p| async move {
            s.agents.preset_save(p).await
        })
        .register::<devbox_agents::AgentsPresetDelete, _, _>(|s, _, p| async move {
            s.agents.preset_delete(p).await
        })
        .register::<devbox_agents::AgentsHistory, _, _>(|s, _, p| async move {
            s.agents.history(p).await
        })
        .register::<devbox_agents::AgentsPast, _, _>(
            |s, _, p| async move { s.agents.past(p).await },
        )
        .register::<devbox_agents::AgentsImportCandidates, _, _>(|s, _, p| async move {
            s.agents.import_candidates(p).await
        })
        .register::<devbox_agents::AgentsImportSession, _, _>(|s, _, p| async move {
            s.agents.import_session(p).await
        })
        .register::<devbox_agents::AgentsHistoryDelete, _, _>(|s, _, p| async move {
            s.agents.delete_history(p).await
        })
        .register::<devbox_agents::AgentsDeleted, _, _>(|s, _, p| async move {
            s.agents.deleted(p).await
        })
        .register::<devbox_agents::AgentsHistoryKeep, _, _>(|s, _, p| async move {
            s.agents.history_keep(p).await
        })
        .register::<devbox_agents::AgentsHistoryKeepSet, _, _>(|s, _, p| async move {
            s.agents.set_history_keep(p).await
        })
        .register::<devbox_agents::AgentsCreate, _, _>(
            |s, _, p| async move { s.agents.create(p).await },
        )
        .register::<devbox_agents::AgentsStarted, _, _>(|s, _, p| async move {
            s.agents.started(p).await
        })
        .register::<devbox_agents::AgentsHandoverChanges, _, _>(|s, _, p| async move {
            s.agents.handover_changes(&p.id).await
        })
        .register::<devbox_agents::AgentsChildren, _, _>(|s, _, p| async move {
            s.agents.children(p).await
        })
        .register::<devbox_agents::AgentsChildResult, _, _>(|s, _, p| async move {
            s.agents.child_result(p).await
        })
        .register::<devbox_agents::AgentsNewsTaken, _, _>(|s, _, p| async move {
            s.agents.news_taken(p).await
        })
        .register::<devbox_agents::AgentsDelegation, _, _>(|s, _, p| async move {
            s.agents.delegation(p).await
        })
        .register::<devbox_agents::AgentsSetDelegation, _, _>(|s, _, p| async move {
            s.agents.set_delegation(p).await
        })
        .register::<devbox_agents::AgentsFolderWorkers, _, _>(|s, _, p| async move {
            s.agents.folder_workers(p).await
        })
        .register::<devbox_agents::AgentsStart, _, _>(
            |s, _, p| async move { s.agents.start(p).await },
        )
        .register::<devbox_agents::AgentsListMethod, _, _>(|s, _, p| async move {
            if crate::older_client::VIEWER
                .try_with(|v| v.app)
                .unwrap_or(false)
            {
                s.agents.list_with_inbox(p).await
            } else {
                s.agents.list(p).await
            }
        })
        .register::<devbox_agents::AgentsGet, _, _>(
            |s, _, p| async move { s.agents.get(&p.id).await },
        )
        .register::<devbox_agents::AgentsProfiles, _, _>(|s, _, _| async move {
            Ok(s.agents.profiles())
        })
        .register::<devbox_agents::AgentsEvent, _, _>(
            |s, _, p| async move { s.agents.event(p).await },
        );
    let router = router
        .register::<devbox_agents::AgentsSetTitle, _, _>(|s, _, p| async move {
            s.agents.set_title(p).await
        })
        .register::<devbox_agents::AgentsClose, _, _>(
            |s, _, p| async move { s.agents.close(p).await },
        )
        .register::<devbox_agents::AgentsTimeline, _, _>(|s, _, p| async move {
            s.agents.timeline(p).await
        })
        .register::<devbox_agents::AgentsTurnChanges, _, _>(|s, _, p| async move {
            s.agents.turn_changes(p).await
        })
        .register::<devbox_agents::AgentsSubmit, _, _>(
            |s, _, p| async move { s.agents.submit(p).await },
        )
        .register::<devbox_agents::AgentsQueue, _, _>(|s, _, p| async move {
            s.agents.change_queue(p).await
        })
        .register::<devbox_agents::AgentsRespond, _, _>(|s, _, p| async move {
            s.agents.respond(p).await
        })
        .register::<devbox_agents::AgentsInterrupt, _, _>(|s, _, p| async move {
            s.agents.interrupt(p).await
        })
        .register::<devbox_agents::AgentsReopen, _, _>(
            |s, _, p| async move { s.agents.reopen(p).await },
        )
        .register::<devbox_agents::AgentsConversation, _, _>(|s, _, p| async move {
            s.agents.conversation(p).await
        })
        .register::<devbox_agents::AgentsConfigure, _, _>(|s, _, p| async move {
            s.agents.configure(p).await
        })
        .register::<devbox_agents::AgentsCompact, _, _>(|s, _, p| async move {
            s.agents.compact(p).await
        })
        .register::<devbox_agents::AgentsTerminalPlan, _, _>(|s, _, p| async move {
            s.agents.terminal_plan(p).await
        })
        .register::<devbox_agents::AgentsToTerminal, _, _>(|s, _, p| async move {
            s.agents.to_terminal(p).await
        })
        .register::<devbox_agents::AgentsCapabilities, _, _>(|s, _, p| async move {
            s.agents.capabilities(p).await
        })
        .register::<devbox_agents::AgentsAttach, _, _>(
            |s, _, p| async move { s.agents.attach(p).await },
        )
        .register::<devbox_agents::AgentsAttachment, _, _>(|s, _, p| async move {
            s.agents.attachment(p).await
        })
        .register::<devbox_agents::AgentsAttachments, _, _>(|s, _, p| async move {
            s.agents.attachments(p).await
        })
        .register::<devbox_agents::AgentsAttachmentRemove, _, _>(|s, _, p| async move {
            s.agents.remove_attachment(p).await
        })
        .register::<devbox_agents::AgentsSend, _, _>(
            |s, _, p| async move { s.agents.send(p).await },
        )
        .register::<devbox_agents::AgentsResume, _, _>(|s, _, p| async move {
            s.agents.resume_confirmed(&p.id, p.plan).await
        })
        .register::<devbox_agents::AgentsRecoverConversation, _, _>(|s, _, p| async move {
            s.agents.recover_conversation(p).await
        })
        .register::<devbox_agents::AgentsReview, _, _>(|s, _, p| async move {
            s.agents.review(&p.id).await
        })
        .register::<devbox_agents::AgentsRebase, _, _>(
            |s, _, p| async move { s.agents.rebase(p).await },
        )
        .register::<devbox_agents::AgentsRebaseAbort, _, _>(|s, _, p| async move {
            s.agents.rebase_abort(&p.id).await
        })
        .register::<devbox_agents::AgentsRebaseStatus, _, _>(|s, _, p| async move {
            s.agents.rebase_status(&p.id).await
        })
        .register::<devbox_agents::AgentsMerge, _, _>(
            |s, _, p| async move { s.agents.merge(p).await },
        )
        .register::<devbox_agents::AgentsPr, _, _>(|s, _, p| async move { s.agents.pr(p).await })
        .register::<devbox_agents::AgentsDiscardCheck, _, _>(|s, _, p| async move {
            s.agents.discard_check(&p.id).await
        })
        .register::<devbox_agents::AgentsDiscard, _, _>(|s, _, p| async move {
            s.agents.discard(p).await
        })
        .register::<devbox_agents::AgentsTest, _, _>(|s, _, p| async move {
            super::agent_test::test_agent(s, &p.id).await
        })
        .register::<devbox_agents::AgentsCleanupCandidates, _, _>(|s, _, p| async move {
            s.agents.cleanup_candidates(p).await
        })
        .register::<devbox_agents::AgentsCleanup, _, _>(|s, _, p| async move {
            s.agents.cleanup(p).await
        })
        .register::<devbox_agents::AgentsChanges, _, _>(|s, _, p| async move {
            s.agents.changes(&p.id).await
        })
        .register::<devbox_agents::AgentsPatch, _, _>(
            |s, _, p| async move { s.agents.patch(p).await },
        )
        .register::<devbox_agents::AgentsUsage, _, _>(|s, _, p| async move {
            s.agents.usage(&p.id).await
        })
        .register::<devbox_agents::AgentsGitStats, _, _>(|s, _, _| async move {
            s.agents.git_stats().await
        })
        .register::<devbox_agents::AgentsResources, _, _>(|s, _, _| async move {
            s.agents.resources().await
        })
        .register::<devbox_agents::AgentsCommits, _, _>(|s, _, p| async move {
            s.agents.commits(&p.id).await
        });
    let router = super::check_routes::register(router);
    let router = super::work_routes::register(router);
    let router = super::workflows::register(router);
    let router = super::connections::register(router);
    let router = super::secret_routes::register(router);
    let router = super::tools_routes::register(router);
    let router = super::knowledge_routes::register(router);
    let router = super::source_routes::register(router);
    let router = super::lsp::register(router);
    if test_instance {
        router.register::<devbox_protocol::debug::DebugEcho, _, _>(|_, ctx, params| {
            super::debug::echo(ctx, params)
        })
    } else {
        router
    }
}

/// 선언된 메서드·주제 전체(라우터 완전성 시험과 주제 검증에 쓴다).
pub fn declared() -> NameCollector {
    let mut n = NameCollector::default();
    devbox_protocol::system::export(&mut n);
    projects::export(&mut n);
    devbox_terminal::export(&mut n);
    devbox_agents::export(&mut n);
    devbox_runtime::export(&mut n);
    devbox_workflows::export(&mut n);
    devbox_observe::export(&mut n);
    devbox_secrets::export(&mut n);
    devbox_api::export(&mut n);
    devbox_webhooks::export(&mut n);
    devbox_tools::export(&mut n);
    devbox_documents::export(&mut n);
    devbox_folders::export(&mut n);
    devbox_notes::export(&mut n);
    devbox_search::export(&mut n);
    devbox_activity::export(&mut n);
    devbox_deps::export(&mut n);
    devbox_lsp::export(&mut n);
    devbox_git::rpc::export(&mut n);
    devbox_core::notify::export(&mut n);
    n
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn pending_schedule_notices_is_a_read_only_query_without_targets() {
        let home = tempfile::tempdir().expect("owned home");
        let services = crate::build_services_for_test(home.path());
        let revision = services.db.rev();
        let router = super::router(services.clone());
        let method = "runtime.pending_schedule_notices";
        assert_eq!(
            router.kind_of(method),
            Some(devbox_protocol::MethodKind::Query)
        );
        let query = |params: &str| {
            router.dispatch(
                method,
                devbox_protocol::Ctx {
                    channel: 1,
                    cancel: tokio_util::sync::CancellationToken::new(),
                    streams: None,
                },
                serde_json::value::RawValue::from_string(params.into()).expect("query params"),
            )
        };
        let result = query("{}").await.expect("notice query");
        let notices: devbox_runtime::PendingScheduleNotices =
            serde_json::from_str(result.get()).expect("notice response");
        assert!(notices.items.is_empty());
        let err = query(r#"{"projectId":"fixture"}"#)
            .await
            .expect_err("no query targets");
        assert_eq!(err.error.code, "invalid_params");
        assert_eq!(services.db.rev(), revision);
    }

    #[tokio::test]
    async fn inbox_metadata_is_joined_only_for_the_renderers_list() {
        use crate::older_client::{VIEWER, Viewer};
        let temp = tempfile::tempdir().expect("owned home");
        let services = crate::build_services_for_test(temp.path());
        let router = super::router(services);
        let read = || async {
            let answer = router
                .dispatch(
                    "agents.list",
                    devbox_protocol::Ctx {
                        channel: 1,
                        cancel: tokio_util::sync::CancellationToken::new(),
                        streams: None,
                    },
                    serde_json::value::RawValue::from_string("{}".into()).expect("params"),
                )
                .await
                .expect("list");
            serde_json::from_str::<devbox_agents::AgentsList>(answer.get())
                .expect("typed result")
                .inbox
        };
        let (renderer, cli, older) = tokio::join!(
            VIEWER.scope(
                Viewer {
                    older: false,
                    app: true
                },
                read()
            ),
            VIEWER.scope(
                Viewer {
                    older: false,
                    app: false
                },
                read()
            ),
            VIEWER.scope(
                Viewer {
                    older: true,
                    app: false
                },
                read()
            )
        );
        assert_eq!(renderer, Some(vec![]));
        assert!(cli.is_none() && older.is_none() && read().await.is_none());
    }

    #[test]
    fn every_declared_method_is_routed() {
        let declared = super::declared();
        let t = tempfile::tempdir().expect("create fixture directory");
        let s = crate::build_services_for_test(t.path());
        let r = super::router(s);
        let mut want = declared.methods.clone();
        want.push("debug.echo");
        want.sort_unstable();
        assert_eq!(r.names(), want);
    }
}
