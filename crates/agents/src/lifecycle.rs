use crate::{
    model::*,
    service::{AgentsService, Result, apply_event, changed, now_ms},
    state::{AgentEvent, AgentState},
    store,
    tracker::{self, Binding},
};
use devbox_protocol::{Fail, Internal};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};
/// Agent tasks as they were before the daemon served requests (see
/// [`AgentsService::initialize_known`]).
#[derive(Debug, Clone, Default)]
pub struct KnownTasks(HashMap<String, AgentTask>);

impl AgentsService {
    pub(crate) async fn refresh_binding(&self, task: &AgentTask, retry: bool) -> Result<Binding> {
        // Completion candidates, and a resume with no stored thread (see
        // [`Self::resume_thread`]), must always verify current metadata; only the background
        // lifecycle fallback supplies polling state.
        self.refresh_binding_inner(task, retry, None, None)
            .await?
            .ok_or_else(|| {
                AgentsError::SessionMetadata {
                    diagnostic: tracker::Diagnostic::Missing,
                }
                .into()
            })
    }

    /// The Codex thread a resume continues. A thread verified before is used while its rollout
    /// still names this task's session, without a turn since the last launch: that launch may
    /// have ended before the user sent anything. Without one, a dedicated worktree can
    /// recover a unique thread. A session that cannot be verified is an error, never a
    /// fresh start.
    pub(crate) async fn resume_thread(&self, task: &AgentTask) -> Result<String> {
        let binding = self.launch_binding(&task.id).await?;
        if binding.thread_id.is_none() {
            return self
                .refresh_binding(task, true)
                .await?
                .thread_id
                .ok_or_else(|| {
                    AgentsError::SessionMetadata {
                        diagnostic: tracker::Diagnostic::Missing,
                    }
                    .into()
                });
        }
        let (root, workdir) = (
            self.paths.home.join(".codex/sessions"),
            task.workdir.clone(),
        );
        tokio::task::spawn_blocking(move || tracker::session(&root, &workdir, &binding))
            .await
            .internal("read Codex metadata")?
            .map_err(|diagnostic| AgentsError::SessionMetadata { diagnostic }.into())
    }

    pub(crate) async fn refresh_binding_inner(
        &self,
        task: &AgentTask,
        retry: bool,
        mut poll: Option<&mut tracker::Poll>,
        report: Option<(&str, &crate::hooks::CodexCompletionCandidate)>,
    ) -> Result<Option<Binding>> {
        let id = task.id.clone();
        let mut old = self
            .db
            .read(move |tx| store::binding(tx, &id))
            .await
            .internal("read agent binding")?
            .unwrap_or_else(|| Binding::new(task.created_ms));
        if let Some((launch, candidate)) = report {
            if launch.is_empty() || old.launch_id.as_deref() != Some(launch) || task.tool_exited {
                return Ok(None);
            }
            // A current launch can change conversations inside Codex. The ID only narrows
            // the search. The primary session, cwd and latest turn are still verified below.
            if old.thread_id.as_deref() != Some(candidate.thread_id.as_str()) {
                old.thread_id = Some(candidate.thread_id.clone());
                old.rollout = None;
            }
        } else if task.worktree_path.is_none() && old.thread_id.is_none() && old.launch_id.is_some()
        {
            // In a shared checkout even a single matching rollout may belong to another CLI.
            // Wait for this launch's notify instead of guessing during a poll or resume.
            if let Some(poll) = poll {
                poll.defer();
            }
            return Ok(None);
        }
        let root = self.paths.home.join(".codex/sessions");
        let mut last = tracker::Diagnostic::Missing;
        for attempt in 0..if retry { 3 } else { 1 } {
            let (root, workdir, binding) = (root.clone(), task.workdir.clone(), old.clone());
            let polling = poll.as_deref_mut().map(std::mem::take);
            let (polling, result) = tokio::task::spawn_blocking(move || match polling {
                Some(mut state) => {
                    let result = state.refresh(Instant::now(), &root, &workdir, &binding);
                    (Some(state), result)
                }
                None => (None, tracker::refresh(&root, &workdir, &binding).map(Some)),
            })
            .await
            .internal("read Codex metadata")?;
            if let (Some(target), Some(state)) = (poll.as_deref_mut(), polling) {
                *target = state;
            }
            match result {
                Ok(None) => return Ok(None),
                Ok(Some(binding)) => {
                    if report.is_some_and(|(_, c)| !binding.matches(&c.thread_id, &c.turn_id)) {
                        return Ok(None);
                    }
                    self.save_binding(&task.id, binding.clone(), retry).await?;
                    return Ok(Some(binding));
                }
                Err(d) => last = d,
            }
            if attempt < 2 && retry {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
        Err(AgentsError::SessionMetadata { diagnostic: last }.into())
    }
    /// Saves `saved`, the binding a read of Codex's metadata built from the one stored before it.
    /// A resume or a newer turn stored meanwhile wins. What the metadata does not hold stays as
    /// stored: the task's resources and owned rebase, and whether its resumed launch still waits
    /// for a first instruction, which a send or a newly observed turn may have given. Unless `retry` (a
    /// completion report's read), a turn found since the stored one counts as a prompt.
    pub(crate) async fn save_binding(&self, id: &str, saved: Binding, retry: bool) -> Result<()> {
        let id = id.to_owned();
        let hub = self.hub.clone();
        let _ = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut current) = store::get(tx, &id)? else {
                        return Ok(Err(()));
                    };
                    if current.state == AgentState::Closed {
                        return Ok(Err(()));
                    }
                    let previous_state = current.state;
                    let current_binding = store::binding(tx, &id)?;
                    // A poll started before resume must not replace the new launch or ownership.
                    if current_binding.as_ref().is_some_and(|b| {
                        b.launch_ms != saved.launch_ms || b.launch_id != saved.launch_id
                    }) {
                        return Ok(Err(()));
                    }
                    let mut saved = saved;
                    if let Some(binding) = &current_binding {
                        saved.resources = binding.resources.clone();
                        saved.owned_rebase = binding.owned_rebase;
                        // A poll of the previous thread that finished after a switch must
                        // not switch back. Nor can a delayed report for an earlier turn.
                        if binding.thread_id.is_some() && binding.thread_id != saved.thread_id {
                            if !retry || binding.turn_started_ms >= saved.turn_started_ms {
                                return Ok(Err(()));
                            }
                            current.tokens = None;
                            current.tokens_truncated = false;
                        }
                        saved.resumed_session = binding.resumed_session && saved.turn_id.is_none();
                    }
                    if current_binding.as_ref().and_then(|b| b.turn_started_ms)
                        > saved.turn_started_ms
                    {
                        return Ok(Err(()));
                    }
                    let previous = current_binding.as_ref().and_then(|b| b.turn_id.clone());
                    if current_binding.as_ref() == Some(&saved)
                        && current.session_id == saved.thread_id
                    {
                        return Ok(Err(()));
                    }
                    store::put_binding(tx, &id, &saved)?;
                    let mut changed = false;
                    if let Some(session) = &saved.thread_id {
                        changed |= apply_event(
                            &mut current,
                            &AgentEvent::SessionStarted {
                                session_id: session.clone(),
                            },
                            now_ms(),
                        );
                    }
                    if !retry && previous != saved.turn_id {
                        changed |=
                            apply_event(&mut current, &AgentEvent::PromptSubmitted, now_ms());
                    }
                    if changed {
                        store::put(tx, &current)?;
                    }
                    Ok(Ok((current, changed, previous_state)))
                },
                move |(current, did_change, previous), rev| {
                    if *did_change {
                        changed(&hub, current, rev, current.state != *previous)
                    }
                },
            )
            .await
            .internal("save Codex binding")?;
        Ok(())
    }
    pub async fn reconcile(&self) -> Result<()> {
        self.reconcile_known(None).await
    }
    /// Agent tasks before the daemon serves requests, for [`Self::initialize_known`].
    pub async fn known_tasks(&self) -> Result<KnownTasks> {
        let tasks = self.all_tasks(None).await?;
        Ok(KnownTasks(
            tasks
                .into_iter()
                .map(|task| (task.id.clone(), task))
                .collect(),
        ))
    }
    /// `known`: only reconcile tasks unchanged since then. A retry after the daemon began
    /// serving must skip tasks created or relaunched meanwhile: their terminal may not
    /// exist yet, and a `Preparing` one would lose the worktree `prepare` is building.
    pub(crate) async fn reconcile_known(&self, known: Option<&KnownTasks>) -> Result<()> {
        let sessions = self
            .terminal
            .tmux()
            .list()
            .await
            .map_err(|e| Fail::Internal(format!("agent reconcile tmux: {e}")))?;
        for task in self.all_tasks(None).await? {
            if known.is_some_and(|known| known.0.get(&task.id) != Some(&task)) {
                continue;
            }
            self.reconcile_claude_conversation(&task).await?;
            if self.recover_tool_exit(&task.id).await? {
                continue;
            }
            if matches!(
                task.state,
                AgentState::Preparing
                    | AgentState::Running
                    | AgentState::Waiting
                    | AgentState::Idle
            ) && !task
                .terminal_id
                .as_ref()
                .is_some_and(|id| sessions.iter().any(|s| &s.name == id))
            {
                if task.state == AgentState::Preparing {
                    self.reconcile_resources(&task).await?;
                }
                let (state, terminal) = (task.state, task.terminal_id);
                // A launch or close since the read above keeps its own terminal and state.
                self.update(&task.id, move |t| {
                    t.state == state
                        && t.terminal_id == terminal
                        && apply_event(t, &AgentEvent::SessionLost, now_ms())
                })
                .await?;
            }
        }
        Ok(())
    }
    pub async fn initialize(self: &Arc<Self>) -> Result<()> {
        self.initialize_with(None).await
    }
    /// [`Self::initialize`] retried after the daemon began serving requests.
    pub async fn initialize_known(self: &Arc<Self>, known: &KnownTasks) -> Result<()> {
        self.initialize_with(Some(known)).await
    }
    async fn initialize_with(self: &Arc<Self>, known: Option<&KnownTasks>) -> Result<()> {
        self.reconcile_known(known).await?;
        crate::watch::spawn(self).internal("compile output waiting patterns")?;
        let svc = self.clone();
        self.background.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(250));
            let mut polls: HashMap<String, tracker::Poll> = HashMap::new();
            loop {
                tokio::select! {
                    _=svc.stop.cancelled()=>break,
                    _=interval.tick()=>{}
                }
                let Ok(tasks) = svc.db.read(store::open_tasks).await else {
                    continue;
                };
                let mut active = HashSet::new();
                for task in tasks {
                    if !task.tool_exited && svc.recover_tool_exit(&task.id).await.unwrap_or(false) {
                        continue;
                    }
                    let codex = crate::profile::resolve(&svc.profiles, &task.profile)
                        .is_some_and(|p| p.hooks == crate::profile::Hooks::Codex);
                    if codex
                        && !task.tool_exited
                        && matches!(
                            task.state,
                            AgentState::Running | AgentState::Waiting | AgentState::Idle
                        )
                    {
                        active.insert(task.id.clone());
                        let poll = polls.entry(task.id.clone()).or_default();
                        if poll.due(Instant::now())
                            && let Err(error) = svc.refresh_binding_inner(&task, false, Some(poll), None).await
                        {
                            // A successful read whose DB publication failed must be
                            // retried even if its file stayed unchanged.
                            poll.invalidate();
                            tracing::debug!(?error,agent=%task.id,"Codex lifecycle metadata pending");
                        }
                    }
                }
                polls.retain(|id, _| active.contains(id));
            }
        });
        Ok(())
    }
    pub async fn shutdown(&self) {
        self.stop.cancel();
        self.background.close();
        self.background.wait().await;
    }
}
