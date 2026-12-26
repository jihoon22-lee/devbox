//! Bounded metadata-only correlation of Codex's primary CLI thread and current turn.
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
const MAX_FILES: usize = 2048;
/// `session_meta`, the first line, carries Codex's instructions, so it has its own limit.
const MAX_FIRST_LINE_BYTES: u64 = 1024 * 1024;
/// Turn records are read from this much of a rollout's end: a long session is never read whole.
const TAIL_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// Longer lines (large tool output, for example) are skipped and counted, never parsed.
const MAX_LINE_BYTES: usize = 128 * 1024;
#[path = "tracker_poll.rs"]
mod poll;
pub(crate) use poll::Poll;
#[path = "tracker_stamp.rs"]
mod stamp;
pub(crate) use stamp::{FileId, Stamp};
#[path = "tracker_samples.rs"]
mod samples;
pub(crate) use samples::Samples;
/// A binding written before scopes had numbers is written back as it was.
fn unnumbered(generation: &u32) -> bool {
    *generation == 0
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub(crate) enum Resources {
    #[default]
    Planned,
    Owned,
    Partial {
        path_exists: bool,
        branch_exists: Option<bool>,
        worktree_registered: Option<bool>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Binding {
    pub launch_ms: i64,
    #[serde(default)]
    pub launch_id: Option<String>,
    /// The number of the launch's process scope (`devbox_core::agent_scope`). It only grows. 0:
    /// launched before scopes had numbers.
    #[serde(default, skip_serializing_if = "unnumbered")]
    pub generation: u32,
    #[serde(default)]
    pub owned_rebase: bool,
    #[serde(default)]
    pub resources: Resources,
    /// The launch resumed the tool's session (Claude `--resume`, Codex `resume`), which hands the
    /// tool no instruction: it starts at its prompt with no turn to report. Every launch of agy is
    /// one too, since agy gets no prompt argument. A send, Claude's first
    /// prompt, or the judgement that the tool is ready clears it; a send that never reached the
    /// tool puts it back. A Codex turn found in its metadata (a prompt typed in the pane) also
    /// clears this marker when its binding is saved.
    #[serde(default)]
    pub resumed_session: bool,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub rollout: Option<PathBuf>,
    pub turn_started_ms: Option<i64>,
    /// Byte position of task_started in this rollout. Two turns can start in the same ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout_stamp: Option<Box<Stamp>>,
    /// Recent (thread, turn) pairs handled on this launch. Absent on old rows and before
    /// the first turn. An empty list means discovery has seen a turn but no notify yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled_turns: Option<std::collections::VecDeque<(String, String)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_send: Option<Box<crate::codex_send::PendingSend>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_ready: Option<Box<crate::codex_send::Ready>>,
    /// A verified change of conversation can outlive the send that heard it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_switch: Option<Box<crate::codex_send::Held>>,
    /// The transcript file agy's hooks named for the task's conversation (see `usage_antigravity`).
    #[serde(default)]
    pub transcript: Option<PathBuf>,
    /// Exact transcript path reported by Claude SessionStart for this task and session.
    #[serde(default)]
    pub claude_transcript: Option<PathBuf>,
    /// The launch resumed Claude or agy and none of its hooks has confirmed the conversation yet:
    /// the first must name the task's (see `antigravity_service`).
    #[serde(default)]
    pub unconfirmed_session: bool,
    /// Codex made `thread_id` for a conversation of Devbox, before the task moved to a terminal.
    /// Its rollout says another origin than that of the terminal program, so none is asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_chat: bool,
    /// Exact approved terminal plan when a chat moved. Rechecked on launch and retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_plan: Option<String>,
    /// The original rights and command remain fixed until the tool records a switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_base: Option<String>,
    /// A turn reported another conversation on the current, verified launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_session: Option<String>,
    /// A terminal handover retains the profile the user confirmed, also on restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_profile: Option<String>,
}
impl Binding {
    /// Only a report bound to this launch can attest to a terminal switch.
    pub(crate) fn record_switch(&mut self, task: &crate::AgentTask, before: Option<String>) {
        if task.was_chat && !task.tool_exited && task.session_id != before {
            self.switched_session = task.session_id.clone();
        }
    }

    pub fn new(launch_ms: i64) -> Self {
        Self {
            launch_ms,
            launch_id: None,
            generation: 0,
            owned_rebase: false,
            resources: Resources::Planned,
            resumed_session: false,
            thread_id: None,
            turn_id: None,
            rollout: None,
            turn_started_ms: None,
            turn_offset: None,
            rollout_stamp: None,
            handled_turns: None,
            codex_send: None,
            codex_ready: None,
            codex_switch: None,
            transcript: None,
            claude_transcript: None,
            unconfirmed_session: false,
            from_chat: false,
            terminal_plan: None,
            terminal_base: None,
            switched_session: None,
            handover_profile: None,
        }
    }
    pub fn matches(&self, thread: &str, turn: &str) -> bool {
        self.thread_id.as_deref() == Some(thread) && self.turn_id.as_deref() == Some(turn)
    }
    /// Whether `task`, on this launch, resumed a session and still waits at the tool's prompt for
    /// its first instruction: no turn began, and the task runs with nothing asked of the user.
    pub(crate) fn awaits_first_instruction(&self, task: &crate::model::AgentTask) -> bool {
        self.resumed_session
            && self.turn_id.is_none()
            && task.state == crate::state::AgentState::Running
            && task.attention.is_none()
    }
}
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, thiserror::Error,
)]
#[serde(rename_all = "camelCase")]
pub enum Diagnostic {
    #[error("primary Codex metadata is missing")]
    Missing,
    #[error("primary Codex metadata is ambiguous")]
    Ambiguous,
    #[error("Codex metadata exceeds bounded limits")]
    LimitExceeded,
    #[error("Codex metadata is invalid or truncated")]
    Invalid,
    #[error("Codex metadata path is unsafe")]
    UnsafePath,
    #[error("Codex metadata cannot be read")]
    Unavailable,
}
/// What a rollout must show besides being the task's primary session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// A turn started since the binding's launch: completion reports and idle detection.
    Turn,
    /// Nothing more: a resume only needs to know which session is the task's.
    Session,
}
#[derive(Deserialize)]
struct Record {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    payload: Box<serde_json::value::RawValue>,
}
// Other Codex origins use structured source enums. Inspect only the provenance
// discriminators before decoding the metadata contract of an eligible CLI user.
#[derive(Deserialize)]
struct Provenance {
    source: Box<serde_json::value::RawValue>,
    thread_source: Option<Box<serde_json::value::RawValue>>,
}
impl Provenance {
    fn primary(&self) -> bool {
        serde_json::from_str::<String>(self.source.get())
            .ok()
            .as_deref()
            == Some("cli")
            && self
                .thread_source
                .as_ref()
                .and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
                .as_deref()
                == Some("user")
    }
}
#[derive(Deserialize)]
struct Session {
    id: String,
    timestamp: String,
    cwd: String,
}
#[derive(Deserialize)]
struct Lifecycle {
    #[serde(rename = "type")]
    kind: String,
    turn_id: Option<String>,
}
#[derive(Deserialize)]
struct Context {
    turn_id: String,
    cwd: String,
}
fn identity(text: &str) -> Result<(), Diagnostic> {
    crate::limits::identity(text).map_err(|error| match error {
        devbox_protocol::Fail::Domain(crate::model::AgentsError::InputTooLarge { .. }) => {
            Diagnostic::LimitExceeded
        }
        _ => Diagnostic::Invalid,
    })
}
fn safe_path(path: &Path) -> Result<(), Diagnostic> {
    for ancestor in path.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(m) if m.file_type().is_symlink() => return Err(Diagnostic::UnsafePath),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Diagnostic::Unavailable),
        }
    }
    Ok(())
}
fn files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    depth: usize,
    launch_ms: i64,
    known_thread: Option<&str>,
    searched: &mut usize,
) -> Result<(), Diagnostic> {
    if depth > 4 {
        return Err(Diagnostic::LimitExceeded);
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(Diagnostic::Unavailable),
    };
    for entry in entries {
        *searched += 1;
        if *searched > 8192 {
            return Err(Diagnostic::LimitExceeded);
        }
        let entry = entry.map_err(|_| Diagnostic::Unavailable)?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|_| Diagnostic::Unavailable)?;
        if kind.is_symlink() {
            return Err(Diagnostic::UnsafePath);
        }
        if !path.starts_with(root) {
            return Err(Diagnostic::UnsafePath);
        }
        if kind.is_dir() {
            if depth == 2 && known_thread.is_none() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| Diagnostic::UnsafePath)?;
                let parts: Vec<_> = rel
                    .components()
                    .map(|x| x.as_os_str().to_string_lossy())
                    .collect();
                if parts.len() == 3 {
                    let date = format!("{}-{}-{}T00:00:00Z", parts[0], parts[1], parts[2]);
                    if utc_ms(&date).is_some_and(|at| at.saturating_add(86400000) <= launch_ms) {
                        continue;
                    }
                }
            }
            files(
                root,
                &path,
                out,
                depth + 1,
                launch_ms,
                known_thread,
                searched,
            )?;
        } else if kind.is_file()
            && path.extension().is_some_and(|x| x == "jsonl")
            && path
                .file_name()
                .is_some_and(|x| x.to_string_lossy().starts_with("rollout-"))
        {
            if known_thread.is_some_and(|id| {
                !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(&format!("-{id}.jsonl")))
            }) {
                continue;
            }
            out.push(path);
            if out.len() > MAX_FILES {
                return Err(Diagnostic::LimitExceeded);
            }
        }
    }
    Ok(())
}
/// The primary binding in the rollout at `path`: `session_meta` from its first line, the
/// current turn from its last [`TAIL_BYTES`]. `skipped` counts lines over [`MAX_LINE_BYTES`].
/// For [`Need::Session`] only the first line is read and charged to `budget`, and the binding
/// has no turn.
fn read(
    path: &Path,
    workdir: &str,
    binding: &Binding,
    need: Need,
    budget: &mut u64,
    skipped: &mut usize,
) -> Result<Option<Binding>, Diagnostic> {
    safe_path(path)?;
    let mut file = std::fs::File::open(path).map_err(|_| Diagnostic::Unavailable)?;
    let metadata = file.metadata().map_err(|_| Diagnostic::Unavailable)?;
    let size = metadata.len();
    let mut line = Vec::new();
    let first = BufReader::new((&mut file).take(MAX_FIRST_LINE_BYTES.min(*budget) + 1))
        .read_until(b'\n', &mut line)
        .map_err(|_| Diagnostic::Unavailable)? as u64;
    if first == 0 {
        return Ok(None);
    }
    // Even an unrelated session or subagent consumes part of the discovery budget.
    if first > MAX_FIRST_LINE_BYTES || first > *budget {
        return Err(Diagnostic::LimitExceeded);
    }
    *budget -= first;
    if line.last() != Some(&b'\n') {
        return Err(Diagnostic::Invalid);
    }
    let record: Record = serde_json::from_slice(&line).map_err(|_| Diagnostic::Invalid)?;
    if record.kind != "session_meta" {
        return Ok(None);
    }
    // Only with the thread known, which is compared below.
    let from_chat = binding.from_chat && binding.thread_id.is_some();
    if !from_chat {
        let provenance: Provenance =
            serde_json::from_str(record.payload.get()).map_err(|_| Diagnostic::Invalid)?;
        if !provenance.primary() {
            return Ok(None);
        }
    }
    let meta: Session =
        serde_json::from_str(record.payload.get()).map_err(|_| Diagnostic::Invalid)?;
    let created = utc_ms(&meta.timestamp).ok_or(Diagnostic::Invalid)?;
    if meta.cwd != workdir {
        return Ok(None);
    }
    if let Some(known) = &binding.thread_id {
        if &meta.id != known {
            return Ok(None);
        }
    } else if created < binding.launch_ms {
        return Ok(None);
    }
    identity(&meta.id)?;
    let mut current = binding.clone();
    current.thread_id = Some(meta.id);
    current.rollout = Some(path.into());
    current.turn_id = None;
    current.turn_started_ms = None;
    current.turn_offset = None;
    current.handled_turns = None;
    current.codex_send = None;
    current.codex_ready = None;
    current.codex_switch = None;
    current.rollout_stamp = None;
    if need == Need::Session {
        return Ok(Some(current));
    }
    // The window starts after the first line at the earliest. Reading from the byte before it
    // drops the line the window cuts and keeps one that starts exactly at the window.
    let start = first.max(size.saturating_sub(TAIL_BYTES));
    let window = size.saturating_sub(start);
    if window > *budget {
        return Err(Diagnostic::LimitExceeded);
    }
    *budget -= window;
    file.seek(SeekFrom::Start(start - 1))
        .map_err(|_| Diagnostic::Unavailable)?;
    let mut tail = BufReader::new(file.take(window + 1));
    let mut offset = start - 1
        + tail
            .skip_until(b'\n')
            .map_err(|_| Diagnostic::Unavailable)? as u64;
    let mut context = None;
    let mut stamp = Stamp::new(&metadata);
    loop {
        line.clear();
        let bytes = tail
            .by_ref()
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| Diagnostic::Unavailable)?;
        if bytes == 0 {
            break;
        }
        let line_start = offset;
        offset += bytes as u64;
        if bytes > MAX_LINE_BYTES {
            // Skip the rest without holding it, also while Codex is still writing the line.
            if line.last() != Some(&b'\n') {
                offset += tail
                    .skip_until(b'\n')
                    .map_err(|_| Diagnostic::Unavailable)? as u64;
            }
            *skipped += 1;
            continue;
        }
        if line.last() != Some(&b'\n') {
            return Err(Diagnostic::Invalid);
        }
        let record: Record = serde_json::from_slice(&line).map_err(|_| Diagnostic::Invalid)?;
        if record.kind == "session_meta" {
            return Err(Diagnostic::Invalid);
        } else if record.kind == "event_msg" {
            let event: Lifecycle =
                serde_json::from_str(record.payload.get()).map_err(|_| Diagnostic::Invalid)?;
            if event.kind == "task_started" {
                let at = record
                    .timestamp
                    .as_deref()
                    .and_then(utc_ms)
                    .ok_or(Diagnostic::Invalid)?;
                if at >= binding.launch_ms || binding.appended_since_send(&stamp, line_start) {
                    let turn = event
                        .turn_id
                        .filter(|s| !s.is_empty())
                        .ok_or(Diagnostic::Invalid)?;
                    identity(&turn)?;
                    current.turn_id = Some(turn);
                    current.turn_started_ms = Some(at);
                    current.turn_offset = Some(line_start);
                    stamp.usage_after_start = false;
                }
            } else if event.kind == "token_count" && current.turn_id.is_some() {
                // A late usage record changes the file clocks without starting a turn.
                stamp.usage_after_start = true;
            }
        } else if record.kind == "turn_context" {
            let parsed: Context =
                serde_json::from_str(record.payload.get()).map_err(|_| Diagnostic::Invalid)?;
            context = Some(parsed);
        }
    }
    if let Some(context) = context
        && current.turn_id.as_deref() == Some(context.turn_id.as_str())
        && context.cwd != workdir
    {
        return Err(Diagnostic::Invalid);
    }
    current.rollout_stamp = Some(Box::new(stamp));
    Ok(current.turn_id.is_some().then_some(current))
}
pub(crate) fn refresh(
    root: &Path,
    workdir: &str,
    binding: &Binding,
) -> Result<Binding, Diagnostic> {
    let mut skipped = 0;
    let found = find(root, workdir, binding, Need::Turn, &mut skipped);
    if skipped > 0 {
        tracing::debug!(skipped, "skipped Codex rollout lines over the line limit");
    }
    found
}
/// The thread a resume continues: the binding's known thread, while its rollout still opens
/// with this task's primary CLI `session_meta`, checked as [`refresh`] checks it. Unlike
/// [`refresh`], no turn since the binding's launch is needed: a launch can end before the user
/// sends anything. Without a known thread there is no session to check.
pub(crate) fn session(root: &Path, workdir: &str, binding: &Binding) -> Result<String, Diagnostic> {
    if binding.thread_id.is_none() {
        return Err(Diagnostic::Missing);
    }
    find(root, workdir, binding, Need::Session, &mut 0)?
        .thread_id
        .ok_or(Diagnostic::Missing)
}
fn find(
    root: &Path,
    workdir: &str,
    binding: &Binding,
    need: Need,
    skipped: &mut usize,
) -> Result<Binding, Diagnostic> {
    safe_path(root)?;
    if let Some(path) = &binding.rollout {
        if !path.starts_with(root) {
            return Err(Diagnostic::UnsafePath);
        }
        let mut budget = MAX_TOTAL_BYTES;
        return read(path, workdir, binding, need, &mut budget, skipped)?
            .ok_or(Diagnostic::Missing);
    }
    let mut candidates = Vec::new();
    files(
        root,
        root,
        &mut candidates,
        0,
        binding.launch_ms,
        binding.thread_id.as_deref(),
        &mut 0,
    )?;
    let mut budget = MAX_TOTAL_BYTES;
    let mut matches = Vec::new();
    for path in candidates {
        if let Some(bound) = read(&path, workdir, binding, need, &mut budget, skipped)? {
            matches.push(bound)
        }
    }
    match matches.len() {
        0 => Err(Diagnostic::Missing),
        1 => Ok(matches.remove(0)),
        _ => Err(Diagnostic::Ambiguous),
    }
}
/// Parse the UTC timestamps emitted by rollout metadata, without loading message bodies.
pub(crate) fn utc_ms(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    if date.len() != 10 || !(8..=18).contains(&time.len()) {
        return None;
    }
    let mut dates = date.split('-');
    let year: i64 = dates.next()?.parse().ok()?;
    let month: i64 = dates.next()?.parse().ok()?;
    let day: i64 = dates.next()?.parse().ok()?;
    let mut times = time.split(':');
    let hour: i64 = times.next()?.parse().ok()?;
    let minute: i64 = times.next()?.parse().ok()?;
    let second = times.next()?;
    let (sec, fraction) = second.split_once('.').unwrap_or((second, ""));
    let sec: i64 = sec.parse().ok()?;
    if !(1970..=9999).contains(&year)
        || fraction.len() > 9
        || dates.next().is_some()
        || times.next().is_some()
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..60).contains(&sec)
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > max_day {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let fraction = format!("{fraction:0<3}");
    let millis: i64 = fraction.get(..3)?.parse().ok()?;
    days.checked_mul(86400000)?
        .checked_add(hour * 3600000 + minute * 60000 + sec * 1000 + millis)
}
#[cfg(test)]
#[path = "tracker_tests.rs"]
mod tests;
