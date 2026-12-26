pub(crate) use crate::events::{apply_event, changed};
use crate::tracker::Binding;
use crate::{
    first_instruction,
    model::*,
    profile::ToolProfile,
    state::{AgentEvent, AgentState},
    store,
};
use devbox_core::{Db, Hub, Paths};
use devbox_projects::ProjectsService;
use devbox_protocol::{Done, Fail, Internal};
use devbox_terminal::TerminalService;
#[cfg(test)]
use std::path::Path;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use tokio::sync::Mutex;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
pub(crate) type Result<T> = std::result::Result<T, Fail<AgentsError>>;
pub type Mask =
    Arc<dyn Fn(String) -> futures::future::BoxFuture<'static, Option<String>> + Send + Sync>;
pub struct AgentRuntime {
    pub mask: Mask,
    pub devbox_bin: String,
    pub use_scope: bool,
    pub cleanup_after_close: bool,
    /// Finds agent CLIs the way the user's terminal does.
    pub shell: Arc<dyn crate::command_path::ShellProbe>,
    /// Where those lookups are kept. The daemon passes the shared cache, which its environment
    /// check refreshes.
    pub lookups: Arc<crate::command_path::LookupCache>,
    pub conversations: crate::ConversationSettings,
}
type ImportLocks = Mutex<HashMap<(String, String), std::sync::Weak<Mutex<()>>>>;

pub struct AgentsService {
    pub(crate) mask: Mask,
    pub(crate) db: Db,
    pub(crate) hub: Arc<Hub>,
    pub(crate) paths: Paths,
    pub(crate) projects: Arc<ProjectsService>,
    pub(crate) terminal: Arc<TerminalService>,
    pub(crate) profiles: Vec<ToolProfile>,
    pub(crate) delegation_available: bool,
    pub(crate) devbox_bin: String,
    pub(crate) use_scope: bool,
    pub(crate) reservations: Mutex<()>,
    imports: ImportLocks,
    pub(crate) actions: Mutex<()>,
    /// One completed teardown awaiting a fresh, matching discard confirmation.
    pub(crate) discard_retry: Mutex<Option<[u8; 32]>>,
    pub(crate) cleanup_after_close: bool,
    pub(crate) hook_files: Mutex<()>,
    pub(crate) shell: Arc<dyn crate::command_path::ShellProbe>,
    pub(crate) lookups: Arc<crate::command_path::LookupCache>,
    pub(crate) background: TaskTracker,
    pub(crate) stop: CancellationToken,
    pub(crate) resource_samples: Mutex<crate::resources::ResourceSampler>,
    pub(crate) approvals: Arc<crate::approvals::Approvals>,
    /// opencode usage already exported, per task.
    pub(crate) exports: Arc<crate::usage_plugins::ExportCache>,
    /// Compiled waiting patterns by profile id, published once by the output watcher so a send
    /// reads the pane with the same patterns. Unset while no watcher runs.
    pub(crate) waiting_patterns: OnceLock<Arc<HashMap<String, crate::watch::WaitingPatterns>>>,
    /// What this daemon has seen of each task's latest pi launch (see `ready`).
    pub(crate) launches: Arc<crate::ready::Launches>,
    /// When this daemon started: it may have missed the reports of launches from before.
    pub(crate) started_ms: i64,
    /// The token totals read again after a turn's end (see `refresh_tokens`).
    pub(crate) token_refreshes: crate::metrics::TokenRefreshes,
    /// Text of conversations that is not stored yet.
    pub(crate) live: crate::chat::live::LiveTexts,
    #[cfg(test)]
    pub(crate) gate: crate::chat::gate::Gate,
    /// The actors of the conversations.
    pub(crate) chats: crate::chat::Chats,
    pub(crate) conversations: crate::ConversationSettings,
    /// Tasks whose first instruction was queued when this daemon started, until the watcher's
    /// first sight of their pane (see `first_instruction`).
    pub(crate) unobserved: std::sync::Mutex<std::collections::HashSet<String>>,
    /// The tasks this daemon process made (`create`): the restart rule holds every other one to
    /// the watcher's first sight of its pane (see `first_instruction`). Kept in memory, so no
    /// change of the clock moves a task to either side.
    pub(crate) created: std::sync::Mutex<std::collections::HashSet<String>>,
    /// The index of past tasks. Unset while it is not open: they are listed but not searched.
    pub(crate) history: OnceLock<crate::history::HistoryIndex>,
}
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
/// What shows that a Codex turn ended (see `AgentsService::complete_codex`).
pub(crate) enum CodexTurnEnd {
    /// Codex's `notify` and the launch's verified current rollout.
    Reported {
        candidate: crate::hooks::CodexCompletionCandidate,
        verified: Box<Binding>,
        from_launch: bool,
        instruction: (usize, Option<String>),
    },
    /// A launch that resumed Codex's session, before any turn, sat at Codex's prompt (see
    /// `watch::shows_prompt`) while the task and binding were as the output watcher saw them.
    /// Codex waits for the next instruction and has no message of its own.
    Ready(Box<crate::watch::Snapshot>),
}
impl AgentsService {
    pub(crate) async fn lock_import(
        &self,
        tool: &str,
        id: &str,
    ) -> tokio::sync::OwnedMutexGuard<()> {
        let key = (
            tool.to_owned(),
            crate::past::cli_id(tool, id).unwrap_or_else(|| id.to_owned()),
        );
        let lock = {
            let mut imports = self.imports.lock().await;
            imports.retain(|_, lock| lock.strong_count() > 0);
            let entry = imports.entry(key).or_default();
            entry.upgrade().unwrap_or_else(|| {
                let lock = Arc::new(Mutex::new(()));
                *entry = Arc::downgrade(&lock);
                lock
            })
        };
        lock.lock_owned().await
    }

    pub fn new(
        db: Db,
        hub: Arc<Hub>,
        paths: Paths,
        projects: Arc<ProjectsService>,
        terminal: Arc<TerminalService>,
        profiles: Vec<ToolProfile>,
        runtime: AgentRuntime,
    ) -> Self {
        Self {
            db,
            hub,
            paths,
            projects,
            terminal,
            profiles,
            delegation_available: crate::delegation::AVAILABLE,
            mask: runtime.mask,
            devbox_bin: runtime.devbox_bin,
            use_scope: runtime.use_scope,
            reservations: Mutex::new(()),
            imports: Default::default(),
            actions: Mutex::new(()),
            discard_retry: Default::default(),
            cleanup_after_close: runtime.cleanup_after_close,
            hook_files: Mutex::new(()),
            shell: runtime.shell,
            lookups: runtime.lookups,
            background: TaskTracker::new(),
            stop: CancellationToken::new(),
            resource_samples: Mutex::new(crate::resources::ResourceSampler::default()),
            approvals: Arc::default(),
            exports: Default::default(),
            waiting_patterns: OnceLock::new(),
            launches: Arc::default(),
            started_ms: now_ms(),
            token_refreshes: Default::default(),
            live: Default::default(),
            #[cfg(test)]
            gate: Default::default(),
            chats: Default::default(),
            conversations: runtime.conversations,
            unobserved: Default::default(),
            created: Default::default(),
            history: OnceLock::new(),
        }
    }
    pub fn profiles(&self) -> AgentProfiles {
        let mut items = self.profiles.clone();
        for profile in crate::profile::builtin() {
            if !items.iter().any(|p| p.id == profile.id) {
                items.push(profile)
            }
        }
        items.sort_by_key(|profile| profile.acp.is_some());
        AgentProfiles::for_start(items)
    }
    pub fn cleanup_after_close_enabled(&self) -> bool {
        self.cleanup_after_close
    }
    pub async fn get(&self, id: &str) -> Result<AgentTask> {
        let missing = id.to_owned();
        let id = id.to_owned();
        let task = self
            .db
            .read(move |tx| store::get(tx, &id))
            .await
            .internal("read agent")?
            .ok_or(AgentsError::NotFound { id: missing })?;
        crate::limits::serialized(&task, crate::limits::STORED_TASK_BYTES)?;
        Ok(task)
    }
    pub(crate) async fn update<F>(&self, id: &str, f: F) -> Result<Done>
    where
        F: FnOnce(&mut AgentTask) -> bool + Send + 'static,
    {
        let (done, _) = self
            .update_bound(id, None, false, move |task, _| f(task))
            .await?;
        Ok(done)
    }
    /// `launch`, when given, must be the task's current launch: `f` then also gets that launch's
    /// binding, which is saved with the task when `f` changes it. `announce_later` holds back the
    /// notice of a wait the update enters (see `announce_later`); the task still changes at once.
    /// Also says whether the update turned the task idle: one of its turns ended.
    pub(crate) async fn update_bound<F>(
        &self,
        id: &str,
        launch: Option<String>,
        announce_later: bool,
        f: F,
    ) -> Result<(Done, bool)>
    where
        F: FnOnce(&mut AgentTask, Option<&mut Binding>) -> bool + Send + 'static,
    {
        let id = id.to_owned();
        let hub = self.hub.clone();
        let approvals = self.approvals.clone();
        let hook = launch.is_some();
        let result = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = store::get(tx, &id)? else {
                        return Ok(Err(Some(AgentsError::NotFound { id })));
                    };
                    let queued = first_instruction::is_queued(&task);
                    let mut binding = None;
                    if let Some(launch) = launch {
                        binding = store::binding(tx, &id)?;
                        if binding.as_ref().and_then(|b| b.launch_id.as_deref())
                            != Some(launch.as_str())
                        {
                            return Ok(Err(None));
                        }
                    }
                    let stored = binding.clone();
                    let was_recovering =
                        task.reason.as_deref() == Some(crate::claude_recovery::REASON);
                    let previous_state = task.state;
                    let previous_session = task.session_id.clone();
                    if !f(&mut task, binding.as_mut()) {
                        return Ok(Err(None));
                    }
                    if let Some(b) = binding.as_mut() {
                        b.record_switch(&task, previous_session);
                    }
                    if let Some(binding) = binding.filter(|b| Some(b) != stored.as_ref()) {
                        store::put_binding(tx, &id, &binding)?;
                    }
                    if task.state != AgentState::Waiting {
                        approvals.forget(&task.id);
                    }
                    store::put(tx, &task)?;
                    let entered_recovery = task.reason.as_deref()
                        == Some(crate::claude_recovery::REASON)
                        && !was_recovering;
                    Ok(Ok((task, previous_state, queued, entered_recovery)))
                },
                move |(task, previous, queued, entered_recovery), rev| {
                    let why = first_instruction::why(task, hook);
                    first_instruction::log_cancelled(*queued, task, why);
                    changed(
                        &hub,
                        task,
                        rev,
                        !announce_later && (task.state != *previous || *entered_recovery),
                    )
                },
            )
            .await
            .internal("update agent")?;
        match result {
            Ok(((task, previous, _, _), rev)) => {
                let turned_idle = task.state == AgentState::Idle && previous != AgentState::Idle;
                if announce_later && task.state != previous && task.state == AgentState::Waiting {
                    self.announce_later(task);
                }
                let done = Done {
                    rev: rev.to_string(),
                };
                Ok((done, turned_idle))
            }
            Err(Some(e)) => Err(e.into()),
            Err(None) => Ok((
                Done {
                    rev: self.db.rev().to_string(),
                },
                false,
            )),
        }
    }
    pub async fn event(self: &Arc<Self>, p: AgentEventParams) -> Result<Done> {
        let lifecycle = matches!(
            p.source,
            crate::hooks::HookSource::Setup | crate::hooks::HookSource::Exit
        );
        let _guard = if lifecycle {
            Some(self.actions.lock().await)
        } else {
            None
        };
        let task = self.get(&p.agent_id).await?;
        // Only its actor changes the state of a conversation.
        if task.mode == AgentMode::Chat {
            return Ok(Done {
                rev: self.db.rev().to_string(),
            });
        }
        let binding = if lifecycle {
            Some(self.launch_binding(&task.id).await?)
        } else {
            None
        };
        let launch_id = binding.as_ref().and_then(|b| b.launch_id.as_deref());
        if launch_id.is_some_and(|launch| launch != p.payload) {
            return Ok(Done {
                rev: self.db.rev().to_string(),
            });
        }
        if task.state == AgentState::Closed {
            return Ok(Done {
                rev: self.db.rev().to_string(),
            });
        }
        // The launch's setup is over and its tool starts now.
        if p.source == crate::hooks::HookSource::Setup
            && p.code == Some(0)
            && launch_id == Some(p.payload.as_str())
            && self.says_ready(&task)
        {
            self.launches.tool_started(&task.id, &p.payload, now_ms());
        }
        if crate::plugin_event::is_ready_report(p.source, &p.payload) {
            return self.record_ready(&task.id, p.launch_id).await;
        }
        if p.source == crate::hooks::HookSource::Antigravity {
            return self.antigravity_event(p).await;
        }
        let launch = if p.source == crate::hooks::HookSource::Claude {
            let Some(launch) = p.launch_id.clone().filter(|id| !id.is_empty()) else {
                return Ok(Done {
                    rev: self.db.rev().to_string(),
                });
            };
            Some(launch)
        } else {
            None
        };
        // Claude ends every tool call with a hook. Without a recorded approval the ending
        // changes nothing, so skip it before keying its input or opening a write.
        if launch.is_some()
            && !self.approvals.has_pending(&task.id)
            && crate::hooks::claude_event(&p.payload)
                .is_some_and(|event| crate::hooks::ends_tool_call(&event))
        {
            return Ok(Done {
                rev: self.db.rev().to_string(),
            });
        }
        let approval = launch
            .as_ref()
            .and_then(|_| crate::hooks::approval(&p.payload));
        let mut events = if p.source == crate::hooks::HookSource::Codex {
            let Some(candidate) = crate::hooks::parse_codex_candidate(&p.payload) else {
                return Ok(Done {
                    rev: self.db.rev().to_string(),
                });
            };
            crate::limits::identity(&candidate.thread_id)?;
            crate::limits::identity(&candidate.turn_id)?;
            if candidate.cwd != task.workdir {
                return Ok(Done {
                    rev: self.db.rev().to_string(),
                });
            }
            let report = Some((p.launch_id.as_deref(), &candidate));
            let Some(verified) = self
                .refresh_binding_inner(&task, true, None, report)
                .await?
            else {
                return Ok(Done {
                    rev: self.db.rev().to_string(),
                });
            };
            return self
                .complete_codex(
                    &task.id,
                    CodexTurnEnd::Reported {
                        candidate,
                        verified: Box::new(verified),
                        from_launch: p.launch_id.is_some(),
                        instruction: task.codex_instruction(),
                    },
                )
                .await;
        } else {
            crate::hooks::parse(p.source, &p.payload, p.code)
        };
        if let (Some(b), [event @ AgentEvent::Exited { .. }]) =
            (binding.as_ref(), events.as_mut_slice())
        {
            *event = self.classify_claude_exit(&task, b, event.clone()).await;
        }
        let named = if launch.is_some() {
            crate::claude_recovery::transcript(&self.paths.home, &task, &p.payload)
        } else {
            None
        };
        for event in &events {
            if let AgentEvent::SessionStarted { session_id } = event {
                crate::limits::identity(session_id)?;
            }
        }
        if matches!(
            p.source,
            crate::hooks::HookSource::Opencode | crate::hooks::HookSource::Pi
        ) {
            // The plugin reports a resolved request even when nothing waits for it. Such a
            // report, or one that means nothing, changes nothing, so no write is opened.
            if events.is_empty()
                || (events == [AgentEvent::OutputResumed] && task.state != AgentState::Waiting)
            {
                return Ok(Done {
                    rev: self.db.rev().to_string(),
                });
            }
        }
        // A finished turn may have added tokens, so the usage read from its export is dropped,
        // but only for a report of the current launch (see below): a late one from the launch
        // before a resume says nothing about this one.
        let turn_done = matches!(
            p.source,
            crate::hooks::HookSource::Opencode | crate::hooks::HookSource::Pi
        ) && events
            .iter()
            .any(|event| matches!(event, AgentEvent::TurnComplete { .. }));
        let exports = turn_done.then(|| self.exports.clone());
        // pi asks about trust even in a folder whose trust is decided, and goes on at once.
        let trust = p.source == crate::hooks::HookSource::Pi
            && events.iter().any(|event| {
                matches!(event, AgentEvent::NeedsInput { message }
                    if message == crate::plugin_event::PI_TRUST_COPY)
            });
        // A report changes the task only while the launch it names is current: a plugin's
        // report can arrive after a resume. Only Claude's go through `approvals`; the plugins
        // pair their own requests and replies. A plugin report naming no launch applies as
        // before, so a wait is never lost for it.
        let bound = match p.source {
            crate::hooks::HookSource::Opencode | crate::hooks::HookSource::Pi => {
                p.launch_id.filter(|id| !id.is_empty())
            }
            _ => launch.clone(),
        };
        // A launch that resumed Claude's session begins at Claude's prompt with no turn (see
        // `Binding::resumed_session`). Claude says it is there by starting the resumed session.
        let start_source = launch
            .as_ref()
            .and_then(|_| crate::hooks::claude_session_source(&p.payload));
        let approvals = self.approvals.clone();
        let update = self.update_bound(&p.agent_id, bound, trust, move |t, binding| {
            if let Some(exports) = exports {
                exports.turn_completed(&t.id);
            }
            if let Some(launch) = &launch {
                let mut events = events;
                // The launch's first prompt ends its wait for one. Before it, the resumed session's
                // start ends the wait as a finished turn does, once: Claude waits for the next
                // instruction.
                let mut path_changed = false;
                if let Some(binding) = binding {
                    match crate::claude_recovery::session_start(
                        t,
                        binding,
                        &mut events,
                        start_source.as_deref(),
                        named,
                    ) {
                        Ok(changed) => path_changed = changed,
                        Err(()) => return apply_event(t, &AgentEvent::SessionMismatch, now_ms()),
                    }
                }
                return approvals.apply(t, launch, approval, events) || path_changed;
            }
            let mut changed = false;
            for event in events {
                changed |= apply_event(t, &event, now_ms())
            }
            changed
        });
        let (done, turned_idle) = update.await?;
        // The turn that ended may have added tokens. The stored total is read again, after the
        // opencode export read before it was dropped above.
        if turned_idle {
            self.refresh_tokens(&task.id);
        }
        Ok(done)
    }
    /// Ends a Codex turn as `end` shows it, checked against the task and its binding in the writer.
    pub(crate) async fn complete_codex(
        self: &Arc<Self>,
        id: &str,
        end: CodexTurnEnd,
    ) -> Result<Done> {
        let id = id.to_owned();
        let hub = self.hub.clone();
        let result = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = store::get(tx, &id)? else {
                        return Ok(Err(Some(AgentsError::NotFound { id })));
                    };
                    let binding = store::binding(tx, &id)?;
                    if task.state == AgentState::Closed || task.tool_exited {
                        return Ok(Err(None));
                    }
                    match end {
                        CodexTurnEnd::Reported {
                            candidate,
                            verified,
                            from_launch,
                            instruction,
                        } => {
                            let mut stored =
                                binding.unwrap_or_else(|| Binding::new(task.created_ms));
                            let Some(announce) = stored.codex_report(
                                &mut task,
                                *verified,
                                candidate,
                                from_launch,
                                instruction,
                            ) else {
                                return Ok(Err(None));
                            };
                            store::put_binding(tx, &id, &stored)?;
                            if !announce {
                                return Ok(Ok(None));
                            }
                        }
                        // Judged once: the launch no longer waits for its first instruction.
                        CodexTurnEnd::Ready(seen) => {
                            if !seen.current(&task, &binding) || !crate::watch::eligible(&task) {
                                return Ok(Err(None));
                            }
                            let Some(mut binding) =
                                binding.filter(|b| b.awaits_first_instruction(&task))
                            else {
                                return Ok(Err(None));
                            };
                            binding.resumed_session = false;
                            store::put_binding(tx, &id, &binding)?;
                            if !apply_event(
                                &mut task,
                                &AgentEvent::TurnComplete { message: None },
                                now_ms(),
                            ) {
                                return Ok(Err(None));
                            }
                        }
                    }
                    store::put(tx, &task)?;
                    Ok(Ok(Some(task)))
                },
                move |task, rev| {
                    if let Some(task) = task {
                        changed(&hub, task, rev, true);
                    }
                },
            )
            .await
            .internal("complete Codex turn")?;
        match result {
            Ok((task, rev)) => {
                // A superseded report records its identity only.
                if let Some(task) = task {
                    self.refresh_tokens(&task.id);
                }
                Ok(Done {
                    rev: rev.to_string(),
                })
            }
            Err(Some(e)) => Err(e.into()),
            Err(None) => Ok(Done {
                rev: self.db.rev().to_string(),
            }),
        }
    }
}
#[cfg(test)]
#[path = "correlation_tests.rs"]
mod correlation_tests;
#[cfg(all(test, unix))]
#[path = "resource_tests.rs"]
mod resource_tests;
#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
