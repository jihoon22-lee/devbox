//! Quiet terminal output is secondary evidence; hook attention always wins.
use crate::{
    model::{AgentTask, InstructionDelivery},
    profile::{self, ProfileError},
    service::{AgentsService, CodexTurnEnd, Result, apply_event, changed, now_ms},
    state::{AgentEvent, AgentState},
    store,
    tracker::Binding,
};
use devbox_protocol::Internal;
use regex::Regex;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
const QUIET: Duration = Duration::from_secs(2);
// Rotate one idle task every two passes. A lone idle menu gets its first sample
// within about four seconds, leaving a full quiet period before the 7 s attention bound.
const IDLE_INTERVAL: Duration = Duration::from_secs(4);
/// A running turn includes up to this many history rows in addition to its visible screen.
pub(crate) const TAIL_ROWS: u32 = 15;

/// A dismissed post-turn dialog can remain in tmux history after an ordinary clear-screen.
/// Idle prompts and the waits they create are judged solely by what is still on screen.
pub(crate) fn waiting_history_rows(task: &AgentTask) -> u32 {
    if task.state == AgentState::Idle || task.waiting_from_idle_output() {
        0
    } else {
        TAIL_ROWS
    }
}

/// One compiled waiting pattern paired with an optional Korean reason label.
#[derive(Debug, Clone)]
pub(crate) struct WaitingRule {
    pub regex: Regex,
    pub reason: Option<&'static str>,
}

/// The compiled waiting patterns of one profile.
#[derive(Debug, Clone, Default)]
pub struct WaitingPatterns {
    /// Read over the last 6 non-empty rows, where a tool draws its prompts.
    pub(crate) tail: Vec<WaitingRule>,
    /// Read over the whole capture: dialogs a tool draws in the middle of the screen, above the
    /// rows `tail` reads.
    pub(crate) screen: Vec<WaitingRule>,
}
impl WaitingPatterns {
    pub(crate) fn is_empty(&self) -> bool {
        self.tail.is_empty() && self.screen.is_empty()
    }
}

/// The last 6 non-empty rows of `capture`, top to bottom, where a tool draws its prompts.
fn last_rows(capture: &str) -> Vec<&str> {
    let mut last = capture
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(6)
        .collect::<Vec<_>>();
    last.reverse();
    last
}
/// Returns `Some(reason)` when the captured rows match a waiting prompt (`reason` is `None` for
/// user-defined `waitingPatterns`), or `None` when no pattern matches.
pub fn match_waiting_reason(
    patterns: &WaitingPatterns,
    capture: &str,
) -> Option<Option<&'static str>> {
    let last = last_rows(capture).join("\n");
    if let Some(rule) = patterns.tail.iter().find(|rule| rule.regex.is_match(&last)) {
        return Some(rule.reason);
    }
    patterns
        .screen
        .iter()
        .find(|rule| rule.regex.is_match(capture))
        .map(|rule| rule.reason)
}
/// Whether the captured rows show a prompt.
pub fn matches_waiting(patterns: &WaitingPatterns, capture: &str) -> bool {
    match_waiting_reason(patterns, capture).is_some()
}
/// Whether `capture` shows Codex at its prompt with nothing running: the rows the tail patterns
/// read hold the prompt box (a row that starts with `› `) and its `? for shortcuts` footer, and
/// no working turn's status (`Working (`, `esc to interrupt`). Codex draws the prompt box and the
/// footer while it works too (codex-0.164.0/working.txt), and a dialog in the middle of the screen
/// leaves them in place, so this counts only where no waiting pattern matches. Evidence:
/// crates/agents/tests/fixtures/codex-0.167.0/resume-ready.txt (real capture).
pub(crate) fn shows_prompt(capture: &str) -> bool {
    let rows = last_rows(capture);
    let Some(input) = rows.iter().rposition(|row| row.starts_with("› ")) else {
        return false;
    };
    let footer = &rows[input + 1..];
    footer.iter().any(|row| row.contains("? for shortcuts"))
        && !footer.iter().any(|row| codex_busy_footer(row))
        && !rows
            .iter()
            .any(|row| row.contains("Working (") || row.contains("esc to interrupt"))
}
/// These are footer fields. The same words in a reply or draft carry no status.
fn codex_busy_footer(row: &str) -> bool {
    row.contains("Working (")
        || row.contains("esc to interrupt")
        || row.split(" · ").any(|field| {
            matches!(
                field.trim(),
                "Working" | "• Working" | "tab to queue message"
            ) || field.trim_start().starts_with("tab to queue message  ")
        })
}
/// Only a visible, ordinary Codex composer is safe to recheck. The current UI
/// draws rules around it. Earlier versions instead show a shortcut footer.
/// Do not mistake a transcript row above a clipped shell, overlay or editor for input.
fn codex_composer(capture: &str) -> Option<CodexComposer> {
    let rows: Vec<_> = capture
        .lines()
        .rev()
        .map(str::trim_end)
        .filter(|row| !row.is_empty())
        .take(10)
        .collect();
    let rule = |row: &str| row.starts_with("────────") && row.chars().all(|c| c == '─');
    let (draft, ready) = if let Some(bottom) = rows.iter().position(|row| rule(row)) {
        let upper = rows.get(bottom + 2)?;
        if !rule(upper) || upper.len() != rows[bottom].len() {
            return None;
        }
        let draft = match rows[bottom + 1] {
            "›" => "",
            input => input.strip_prefix("› ")?,
        };
        // The ruled composer can omit shortcuts and trim an empty draft to just ›.
        // Require a status footer below the box. Activity above or below it still
        // owns this send, and the draft itself cannot supply either signal.
        let footer = &rows[..bottom];
        let status = footer.iter().any(|row| {
            row.contains("? for shortcuts")
                || row.contains(" · /")
                || row.contains(" · ~/")
                || row.trim().split(" · ").any(|item| item == "Ready")
        });
        // Only the row immediately above the upper rule can be the progress line.
        // A completed turn's "Worked for …" can separate it from quoted chat text.
        let working = footer.iter().any(|row| codex_busy_footer(row))
            || rows.get(bottom + 3).is_some_and(|row| {
                let line = row.trim_start();
                line.starts_with("• Working (")
                    || line.starts_with("Working (")
                    || line.contains(" • esc to interrupt)")
                    || line == "esc to interrupt"
            });
        (draft, status && !working)
    } else {
        let footer = rows
            .iter()
            .position(|row| row.contains("? for shortcuts"))?;
        let input = rows[footer + 1..]
            .iter()
            .find(|row| row.starts_with("› "))?;
        (input.strip_prefix("› ")?, shows_prompt(capture))
    };
    let leading = draft.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    (!leading.starts_with(['!', '/', '@', '?'])).then(|| CodexComposer {
        draft: draft.to_owned(),
        ready,
    })
}

/// The draft is checked across redraws. A working turn can accept a follow-up through
/// the same composer, so only positive ready evidence can put that turn before the send.
pub(crate) struct CodexComposer {
    pub draft: String,
    pub ready: bool,
}

impl AgentsService {
    /// Read before reserving. A guarded Codex follow-up must see the same input
    /// row twice; other families still use one live wait check.
    pub(crate) async fn checked_followup_pane(
        &self,
        task: &AgentTask,
        session: &str,
    ) -> Result<Option<CodexComposer>> {
        let codex = profile::resolve(&self.profiles, &task.profile)
            .is_some_and(|p| p.hooks == profile::Hooks::Codex);
        let Some(patterns) = self
            .waiting_patterns
            .get()
            .and_then(|all| all.get(&task.profile))
            .filter(|patterns| !patterns.is_empty())
        else {
            if codex {
                return Err(crate::model::AgentsError::PaneCaptureUnavailable.into());
            }
            return Ok(None);
        };
        let tail = self
            .terminal
            .tmux()
            .capture_tail(session, waiting_history_rows(task))
            .await
            .map_err(|error| {
                tracing::warn!(agent_id = %task.id, %error, "capture agent pane before send failed");
                devbox_protocol::Fail::Domain(crate::model::AgentsError::PaneCaptureUnavailable)
            })?;
        if matches_waiting(patterns, &tail) {
            return Err(crate::model::AgentsError::AwaitingInput.into());
        }
        if codex {
            let composer = codex_composer(&tail).ok_or(crate::model::AgentsError::AwaitingInput)?;
            return Ok(Some(composer));
        }
        Ok(None)
    }
}
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub task: AgentTask,
    pub binding: Option<Binding>,
}
impl Snapshot {
    pub(crate) fn current(&self, task: &AgentTask, binding: &Option<Binding>) -> bool {
        &self.task == task && &self.binding == binding
    }
}
struct Observation {
    snapshot: Snapshot,
    tail: String,
    since: Instant,
    suppressed: bool,
}
impl Observation {
    fn observe(&mut self, snapshot: Snapshot, tail: String, now: Instant) -> bool {
        let changed_task = !self.snapshot.current(&snapshot.task, &snapshot.binding);
        let changed_tail = self.tail != tail;
        // After sending input, an unchanged approval screen is stale until the tool redraws.
        let instructed = self.snapshot.task.activity_seq != snapshot.task.activity_seq
            && self.snapshot.task.session_id == snapshot.task.session_id
            && self.snapshot.task.terminal_id == snapshot.task.terminal_id;
        if changed_task
            && (self.snapshot.task.state == AgentState::Waiting || instructed)
            && snapshot.task.state == AgentState::Running
        {
            self.suppressed = !changed_tail;
        }
        if changed_tail {
            self.suppressed = false;
        }
        if changed_task || changed_tail {
            self.since = now;
        }
        self.snapshot = snapshot;
        self.tail = tail;
        !self.suppressed && now.saturating_duration_since(self.since) >= QUIET
    }
}
pub(crate) fn eligible(task: &AgentTask) -> bool {
    !task.tool_exited
        && task.terminal_id.is_some()
        && (task.state == AgentState::Running
            || (task.state == AgentState::Idle
                && task.starting_since_ms.is_none()
                && !crate::first_instruction::is_queued(task))
            || (task.state == AgentState::Waiting
                && task.attention.as_ref().is_some_and(|a| a.kind == "output")))
}
impl AgentsService {
    pub(crate) async fn watched_tasks(&self) -> Result<Vec<AgentTask>> {
        Ok(self
            .db
            .read(store::active_watch_tasks)
            .await
            .internal("read active output watches")?
            .into_iter()
            .filter(eligible)
            .collect())
    }
    pub(crate) async fn output_event(
        &self,
        snapshot: Snapshot,
        waiting: Option<Option<String>>,
    ) -> Result<Option<AgentTask>> {
        let hub = self.hub.clone();
        let result = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut current) = store::get(tx, &snapshot.task.id)? else {
                        return Ok(Err(()));
                    };
                    let binding = store::binding(tx, &current.id)?;
                    if !snapshot.current(&current, &binding) || !eligible(&current) {
                        return Ok(Err(()));
                    }
                    let previous = current.state;
                    let restore_idle = waiting.is_none() && current.waiting_from_idle_output();
                    let event = if restore_idle {
                        AgentEvent::IdleDialogDismissed
                    } else if let Some(reason) = waiting {
                        AgentEvent::OutputWaiting { reason }
                    } else {
                        AgentEvent::OutputResumed
                    };
                    if !apply_event(&mut current, &event, now_ms()) {
                        return Ok(Err(()));
                    }
                    store::put(tx, &current)?;
                    let announce = current.state != previous && !restore_idle;
                    Ok(Ok((current, announce)))
                },
                move |(task, announce), rev| changed(&hub, task, rev, *announce),
            )
            .await
            .internal("apply terminal output observation")?;
        Ok(result.ok().map(|((task, _), _)| task))
    }
}
/// What the output watcher keeps between its reads of the panes.
pub(crate) struct Watcher {
    patterns: Arc<HashMap<String, WaitingPatterns>>,
    /// The profiles whose pane shows when a launch that waits for its first instruction is
    /// ready, with how their family's pane shows it: Codex and Antigravity.
    ready: HashMap<String, fn(&str) -> bool>,
    observations: HashMap<String, Observation>,
    idle_cursor: store::IdleCursor,
    last_idle: Option<Instant>,
    confirm_idle: Option<(String, Instant)>,
    /// The first instructions found at the daemon's start are settled (see [`Watcher::pass`]).
    settled: bool,
}
impl Watcher {
    /// Compiles the profiles' waiting patterns and publishes them for sends.
    pub(crate) fn new(service: &AgentsService) -> std::result::Result<Self, ProfileError> {
        let profiles = service.profiles();
        let compiled = Arc::new(profile::compiled(&profiles)?);
        // Profiles do not change while the service lives, so the first publication stays valid.
        let patterns = service.waiting_patterns.get_or_init(|| compiled).clone();
        let ready = profiles
            .items
            .into_iter()
            .filter_map(|p| {
                let shows: fn(&str) -> bool = match p.hooks {
                    profile::Hooks::Codex => shows_prompt,
                    profile::Hooks::Antigravity => crate::antigravity::shows_prompt,
                    _ => return None,
                };
                Some((p.id, shows))
            })
            .collect();
        Ok(Self {
            patterns,
            ready,
            observations: HashMap::new(),
            idle_cursor: store::IdleCursor::default(),
            last_idle: None,
            confirm_idle: None,
            settled: false,
        })
    }
    /// Whether the panes of `profile`'s tasks are read: only for a profile with waiting patterns.
    fn reads(&self, profile: &str) -> bool {
        self.patterns.get(profile).is_some_and(|p| !p.is_empty())
    }
    /// Forgets every task but `tasks`, the ones still watched.
    pub(crate) fn keep(&mut self, tasks: &[AgentTask]) {
        self.observations.retain(|id, _| {
            self.confirm_idle
                .as_ref()
                .is_some_and(|(pending, _)| pending == id)
                || tasks.iter().any(|task| &task.id == id)
        });
    }
    /// Reads `tail`, the pane of the snapshot's task captured at `now`. Once the pane has sat
    /// still for [`QUIET`], what it shows is applied to the task: a prompt waits for the user, its
    /// end resumes the task, and a launch that resumed Codex's session, at Codex's prompt before
    /// any turn, waits for the next instruction.
    pub(crate) async fn read(
        &mut self,
        service: &Arc<AgentsService>,
        snapshot: Snapshot,
        tail: String,
        now: Instant,
    ) {
        let Some(patterns) = self
            .patterns
            .get(&snapshot.task.profile)
            .filter(|p| !p.is_empty())
        else {
            return;
        };
        if crate::first_instruction::is(&snapshot.task, InstructionDelivery::Queued) {
            let id = &snapshot.task.id;
            // The daemon's first sight of this pane since it started (see `first_sight`).
            let before = crate::antigravity::shows_before_first_prompt(&tail);
            if !service.first_sight(id, before).await.unwrap_or(false) {
                return;
            }
            // agy got another prompt first, and its hooks were lost: a turn runs, or a prompt
            // is already echoed above the box.
            if crate::antigravity::shows_turn(&tail)
                || crate::antigravity::shows_earlier_prompt(&tail)
            {
                let _ = service.first_instruction_superseded(id).await;
                return;
            }
        }
        let Some(observation) = self.observations.get_mut(&snapshot.task.id) else {
            let id = snapshot.task.id.clone();
            let observation = Observation {
                snapshot,
                tail,
                since: now,
                suppressed: false,
            };
            self.observations.insert(id, observation);
            return;
        };
        if !observation.observe(snapshot.clone(), tail, now) {
            return;
        }
        let waiting = match_waiting_reason(patterns, &observation.tail);
        // Codex and agy report only turns, and a launch that got no instruction has none until
        // the user gives one: a resumed session, and any launch of agy.
        if waiting.is_none()
            && snapshot
                .binding
                .as_ref()
                .is_some_and(|binding| binding.awaits_first_instruction(&snapshot.task))
            && self
                .ready
                .get(&snapshot.task.profile)
                .is_some_and(|shows_prompt| shows_prompt(&observation.tail))
        {
            let id = snapshot.task.id.clone();
            // agy's prompt, held until now, goes in as the launch's first instruction.
            if crate::first_instruction::is(&snapshot.task, InstructionDelivery::Queued) {
                if let Err(error) = service.send_first_instruction(snapshot).await {
                    tracing::debug!(agent = %id, ?error, "first instruction not sent");
                    // Still queued: the pane is judged afresh, as on a first pass.
                    self.observations.remove(&id);
                }
                return;
            }
            let _ = service
                .complete_codex(&id, CodexTurnEnd::Ready(Box::new(snapshot)))
                .await;
            return;
        }
        let reason = waiting.map(|label| label.map(str::to_owned));
        if let Ok(Some(task)) = service.output_event(snapshot, reason).await {
            observation.snapshot.task = task;
        }
    }
}
impl Watcher {
    /// The pane of `task` could not be read on this pass. A first sight that shows nothing is
    /// not a screen before any prompt (see `first_sight`).
    pub(crate) async fn unread(&mut self, service: &AgentsService, task: &AgentTask) {
        self.observations.remove(&task.id);
        if crate::first_instruction::is(task, InstructionDelivery::Queued) {
            let _ = service.first_sight(&task.id, false).await;
        }
    }
}
impl Watcher {
    /// Keep active panes on a two-second cadence, without a burst after a slow pass.
    /// Anchor the next idle scan to its actual database tick, and never run the
    /// confirmation before a full quiet period has elapsed since capture completed.
    pub(crate) fn next_pass_at(&self, started: Instant) -> Instant {
        let regular = started.max(self.last_idle.unwrap_or(started)) + QUIET;
        self.confirm_idle
            .as_ref()
            .map_or(regular, |(_, due)| regular.max(*due))
    }

    /// One pass of the watcher's loop over every watched pane, each read at `now()`. Says `false`
    /// when the service stops meanwhile.
    ///
    /// No pane is read, so nothing is sent, until the first instructions the daemon found at its
    /// start are settled (`settle_first_instructions`): a pass on which that fails ends there, and
    /// the next tries again. A queued one is never sent by a daemon that has not noted it for the
    /// restart rule.
    pub(crate) async fn pass(
        &mut self,
        svc: &Arc<AgentsService>,
        now: impl Fn() -> Instant,
    ) -> bool {
        if !self.settled {
            if let Err(error) = svc.settle_first_instructions().await {
                tracing::warn!(
                    ?error,
                    "first instructions not settled: no pane is read yet"
                );
                return true;
            }
            self.settled = true;
        }
        let Ok(mut tasks) = svc.watched_tasks().await else {
            return true;
        };
        let tick = now();
        let pending = self.confirm_idle.take_if(|(_, due)| tick >= *due);
        let confirming = pending.is_some();
        let idle = if let Some((id, _)) = pending {
            svc.db
                .read(move |tx| store::get(tx, &id))
                .await
                .ok()
                .flatten()
        } else if self.confirm_idle.is_none()
            && self
                .last_idle
                .is_none_or(|last| tick.saturating_duration_since(last) >= IDLE_INTERVAL)
        {
            self.last_idle = Some(tick);
            let cursor = self.idle_cursor;
            svc.db
                .read(move |tx| cursor.next(tx))
                .await
                .ok()
                .flatten()
                .map(|(next, task)| {
                    self.idle_cursor = next;
                    task
                })
        } else {
            None
        };
        if let Some(idle) = idle
            && idle.state == AgentState::Idle
            && eligible(&idle)
            && !tasks.iter().any(|task| task.id == idle.id)
        {
            tasks.push(idle);
        }
        self.keep(&tasks);
        for task in tasks {
            if !self.reads(&task.profile) {
                continue;
            }
            let id = task.id.clone();
            let Ok(binding) = svc.db.read(move |tx| store::binding(tx, &id)).await else {
                continue;
            };
            let session = task.terminal_id.as_deref().expect("eligible terminal");
            let tail = tokio::select! { _ = svc.stop.cancelled() => return false, tail = svc.terminal.tmux().capture_tail(session, waiting_history_rows(&task)) => tail };
            let Ok(tail) = tail else {
                self.unread(svc, &task).await;
                continue;
            };
            let sampled = now();
            if task.state == AgentState::Idle {
                // An ordinary idle pane needs no write or saved snapshot. Confirm a matching
                // frame on the next quiet pass, then release the slot even if the pane changed.
                if !matches_waiting(&self.patterns[&task.profile], &tail) {
                    self.observations.remove(&task.id);
                    continue;
                }
                if !confirming {
                    self.confirm_idle = Some((task.id.clone(), sampled + QUIET));
                }
            }
            let snapshot = Snapshot { task, binding };
            self.read(svc, snapshot, tail, sampled).await;
        }
        true
    }
}
pub(crate) fn spawn(service: &Arc<AgentsService>) -> std::result::Result<(), ProfileError> {
    let mut watcher = Watcher::new(service)?;
    let svc = service.clone();
    svc.background.clone().spawn(async move {
        while !svc.stop.is_cancelled() {
            let started = Instant::now();
            if !watcher.pass(&svc, Instant::now).await {
                break;
            }
            let next = watcher.next_pass_at(started);
            tokio::select! {
                _ = svc.stop.cancelled() => break,
                _ = tokio::time::sleep_until(next.into()) => {}
            }
        }
    });
    Ok(())
}
#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
