//! The write both starts end with: under the caller's reservation lock, one transaction takes the
//! task's branch name and port and stores it, then its preparation starts.
use crate::{
    chat::{
        model::{ChatProcess, ChatRecord},
        store as chats,
    },
    command_path::ResolvedCommand,
    delegation::{
        seats::{self, No, Seat},
        store::Seen,
    },
    model::*,
    past::Carried,
    profile::ToolProfile,
    service::{AgentsService, Result, changed, now_ms},
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_harness::{
    adapter::{self, Family, Tool},
    model::ChosenSettings,
};
use devbox_projects::{Project, trust::SetupSnapshot};
use devbox_protocol::{Fail, Internal};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// A task that passed its start's checks.
pub(crate) struct NewTask {
    pub handover: bool,
    pub delegation: Option<crate::delegation::store::Stored>,
    pub seat: Option<(Seat, Seen)>,
    /// `new_id`, chosen by the caller.
    pub id: String,
    pub location: TaskLocation,
    /// The project whose rules apply, only for a task in a project or a work folder of one.
    pub project: Option<(Project, SetupSnapshot)>,
    /// The folder of a `managed` or `directory` task, its links resolved. `project` is `None`
    /// exactly then.
    pub folder: Option<PathBuf>,
    /// The `projectId` to store.
    pub link: Option<String>,
    pub base: Option<String>,
    /// Only a task with a work folder gets a branch.
    pub branch: Option<NewBranch>,
    pub title: String,
    pub profile: ToolProfile,
    pub tool: Option<ResolvedCommand>,
    pub prompt: String,
    /// The request ID and hash of `agents.start`.
    pub request: Option<(String, String)>,
    /// The chosen values of a conversation. `None` for a command-line task.
    pub chat: Option<ChosenSettings>,
    pub once: Option<crate::chat::wire::TrustAnswer>,
    /// The conversation of an earlier task, to go on with.
    pub carried: Option<Carried>,
}

pub(crate) struct NewBranch {
    pub given: Option<String>,
    pub taken: HashSet<String>,
}

/// In front of the id of its profile: the name of a tool the user registered. No name of a known
/// tool starts like this, so a profile called `claude` shares nothing with Claude.
pub(crate) const REGISTERED: &str = "registered:";

/// How a tool is named in the store. Only one the user registered goes by its profile.
pub(crate) fn tool_name(family: Family, profile: &str) -> String {
    match family {
        Family::Codex => "codex".into(),
        Family::Claude => "claude".into(),
        Family::Synthetic => "synthetic".into(),
        Family::Antigravity => "antigravity".into(),
        Family::OpenCode => "opencode".into(),
        Family::Pi => "pi".into(),
        Family::Omp => "omp".into(),
        Family::Registered => format!("{REGISTERED}{profile}"),
    }
}

/// The file name of the tool's program.
pub(crate) fn program_name(family: Family) -> String {
    match family {
        Family::Antigravity => "agy".into(),
        family => tool_name(family, ""),
    }
}

/// Whether a stored [`tool_name`] is that of a tool the user registered.
pub(crate) fn is_registered(name: &str) -> bool {
    name.starts_with(REGISTERED)
}

/// The tool that a stored [`tool_name`] stands for.
pub(crate) fn named_tool(name: &str) -> Option<&'static dyn Tool> {
    named_family(name).map(adapter::tool)
}

pub(crate) fn named_family(name: &str) -> Option<Family> {
    if is_registered(name) {
        return Some(Family::Registered);
    }
    // Every other family there is.
    let families = [
        Family::Codex,
        Family::Claude,
        Family::Synthetic,
        Family::Antigravity,
        Family::OpenCode,
        Family::Pi,
        Family::Omp,
    ];
    families.into_iter().find(|of| tool_name(*of, "") == name)
}

/// Reserve readable names even if an old closed task no longer decodes.
/// The indexed state owns the port lifetime. Keyed reads and deletion stay strict.
fn reservations(
    tx: &rusqlite::Transaction<'_>,
    project: Option<&Project>,
) -> rusqlite::Result<(HashSet<u16>, HashSet<String>)> {
    let mut stmt = tx.prepare_cached(
        "SELECT state,project_id,
        CASE WHEN json_valid(body) THEN json_extract(body,'$.port') END,
        CASE WHEN json_valid(body) THEN json_extract(body,'$.branch') END,
        CASE WHEN json_valid(body) THEN json_extract(body,'$.projectId') END,
        CASE WHEN json_valid(body) THEN json_extract(body,'$.worktreePath') END
        FROM agents_tasks",
    )?;
    let mut rows = stmt.query([])?;
    let mut ports = HashSet::new();
    let mut names = HashSet::new();
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(0)? != "closed" {
            ports.insert(row.get::<_, u16>(2)?);
        }
        let Some(project) = project else { continue };
        let text = |col: usize| row.get_ref(col).ok().and_then(|value| value.as_str().ok());
        if [text(1), text(4)].contains(&Some(project.id.as_str()))
            && let Some(slug) = text(3).and_then(|name| name.strip_prefix("agent/"))
        {
            names.insert(slug.to_owned());
        }
        if let Some(path) = text(5) {
            reserve_path(&mut names, Path::new(&project.path), Path::new(path));
        }
    }
    Ok((ports, names))
}

fn reserve_path(taken: &mut HashSet<String>, repo: &Path, path: &Path) {
    if let Some(slug) = path.file_name().and_then(|s| s.to_str())
        && crate::plan::worktree_dir(repo, slug).is_ok_and(|dir| dir == path)
    {
        taken.insert(slug.to_owned());
    }
}

fn allocate_port_from(used: &HashSet<u16>, start: u16) -> std::result::Result<u16, AgentsError> {
    for base in (u32::from(start)..=65520).step_by(10) {
        let base = base as u16;
        if used.contains(&base) {
            continue;
        }
        let listeners: std::io::Result<Vec<_>> = (base..=base + 9)
            .map(|p| std::net::TcpListener::bind(("127.0.0.1", p)))
            .collect();
        if listeners.is_ok() {
            return Ok(base);
        }
    }
    Err(AgentsError::InvalidInput)
}

/// Either kind of refusal rolls back the entire reservation.
enum Refused {
    Task(AgentsError),
    Seat(No),
}

pub(crate) type Reservation = std::result::Result<AgentTask, No>;

pub(crate) fn ordinary(reserved: Reservation) -> Result<AgentTask> {
    reserved.map_err(|_| Fail::Internal("a start without a seat was refused by delegation".into()))
}

/// What the write found: the task it stored, or the one the request had already made.
enum Reserved {
    New(Box<(AgentTask, ToolProfile)>),
    Earlier(Box<AgentTask>),
}

impl AgentsService {
    /// The caller holds `reservations`.
    pub(crate) async fn reserve(self: &Arc<Self>, new: NewTask) -> Result<AgentTask> {
        ordinary(self.reserve_task(new).await?)
    }

    pub(crate) async fn reserve_task(self: &Arc<Self>, new: NewTask) -> Result<Reservation> {
        self.reserve_bound(new, None).await
    }

    pub(crate) async fn reserve_bound(
        self: &Arc<Self>,
        new: NewTask,
        guard: Option<crate::StartBinding>,
    ) -> Result<Reservation> {
        let NewTask {
            handover,
            delegation,
            seat,
            id,
            location,
            project,
            folder,
            link,
            base,
            mut branch,
            title,
            profile,
            tool,
            prompt,
            request,
            chat,
            once,
            carried,
        } = new;
        // Where the task works, unless it gets a work folder.
        let directory = match (&folder, &project) {
            (Some(folder), _) => folder.to_str().map(str::to_owned),
            (None, project) => project.as_ref().map(|(project, _)| project.path.clone()),
        }
        .ok_or_else(|| Fail::Internal("a new task has no folder".into()))?;
        let now = now_ms();
        // Before the task is written: a start of the watcher tried again meanwhile must know it.
        if chat.is_none() {
            self.note_created(&id);
        }
        // pi starts the session devbox names, so the task has it before anything is launched.
        let cli = chat.is_none();
        // What a conversation is stored with: its preparation commands are fixed now.
        let mut record = chat.map(|chosen| ChatRecord {
            tool: crate::profile::chat_family(&profile)
                .map(|family| tool_name(family, &profile.id))
                .unwrap_or_default(),
            process: ChatProcess::Starting,
            bound_start_pending: guard.is_some(),
            chosen,
            prepare: project
                .as_ref()
                .map_or_else(Vec::new, |(_, config)| config.setup().to_vec()),
            conversation: carried.as_ref().map(|from| from.conversation.clone()),
            // Only this task can report settings for its later reconnects. On
            // first opening the form alone supplies model and effort.
            reported: Default::default(),
            ..Default::default()
        });
        let session_id = (cli && profile.hooks == crate::profile::Hooks::Pi)
            .then(|| uuid::Uuid::new_v4().hyphenated().to_string());
        let svc = self.clone();
        let hub = self.hub.clone();
        let handle = tokio::runtime::Handle::current();
        let branched = project.as_ref().map(|(project, _)| project.clone());
        let delivery = guard
            .as_ref()
            .and_then(crate::StartBinding::delivery)
            .cloned();
        let committed_reservation = self.background.token();
        let committed = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    // Once more, with the write itself: one request, one task.
                    if let Some((request_id, hash)) = &request {
                        let found = store::requested(tx, request_id)?;
                        match crate::start_task::same_request(found, hash) {
                            Ok(None) => {}
                            Ok(Some(task)) => return Ok(Ok(Reserved::Earlier(Box::new(task)))),
                            Err(e) => return Ok(Err(Refused::Task(e))),
                        }
                    }
                    // Check the coordinator claim on the same side of the
                    // transaction boundary as task and first-instruction creation.
                    if let Some(permit) = &delivery
                        && (cli || request.as_ref().is_none_or(|(key, _)| *key != permit.request().to_string())
                            || !permit.permits(tx)?)
                    {
                        return Ok(Err(Refused::Task(AgentsError::UnsafeWorktree)));
                    }
                    if let (Some(from), Some(record)) = (&carried, &mut record) {
                        match from.take_over(tx)? {
                            Ok(from_terminal) => record.from_terminal = from_terminal,
                            Err(e) => return Ok(Err(Refused::Task(e))),
                        }
                    }
                    if let Some(id) = &link {
                        let project_exists: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM projects_projects WHERE id=?1)",
                            [id],
                            |row| row.get(0),
                        )?;
                        if !project_exists {
                            return Ok(Err(Refused::Task(AgentsError::ProjectNotFound {
                                id: id.clone(),
                            })));
                        }
                    }
                    let (ports, names) = reservations(tx, branched.as_ref())?;
                    let (branch, worktree) = match branch.as_mut().zip(branched.as_ref()) {
                        Some((NewBranch { given, taken }, project)) => {
                            // A name of a deleted task stays taken: its work folder had a path
                            // that a tool may still trust.
                            let deleted = store::deleted_branches(tx, &project.id)?;
                            // Registration can change the project ID while keeping the repository path.
                            let repo = Path::new(&project.path);
                            let mut paths = tx.prepare_cached("SELECT worktree_path FROM agents_deleted WHERE worktree_path IS NOT NULL")?;
                            for path in paths.query_map([], |row| row.get::<_,String>(0))? {
                                reserve_path(taken, repo, Path::new(&path?));
                            }
                            taken.extend(names);
                            for branch in &deleted {
                                if let Some(slug) = branch.strip_prefix("agent/") {
                                    taken.insert(slug.into());
                                }
                            }
                            let (slug, path) = match crate::plan::choose(
                                Path::new(&project.path),
                                &title,
                                now as u64,
                                given.as_deref(),
                                taken,
                            ) {
                                Ok(chosen) => chosen,
                                Err(e) => return Ok(Err(Refused::Task(e))),
                            };
                            (
                                Some(
                                    crate::plan::branch_for(&slug)
                                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                                ),
                                Some(path.to_string_lossy().into_owned()),
                            )
                        }
                        None => (None, None),
                    };
                    // A conversation gets no folder of hooks.
                    let beside = worktree.as_deref().filter(|_| cli);
                    if let Err(e) = crate::antigravity_service::hooks_folder_free(&profile, beside)
                    {
                        return Ok(Err(Refused::Task(e)));
                    }
                    let port = match allocate_port_from(&ports, 20000) {
                        Ok(v) => v,
                        Err(e) => return Ok(Err(Refused::Task(e))),
                    };
                    // The mark that a command-line screen got its first instruction; a
                    // conversation keeps it as a queued instruction instead.
                    let mut first_instruction = cli
                        .then(|| crate::first_instruction::queued(&profile, &prompt, now))
                        .flatten();
                    // Without a work folder devbox has no hooks and pastes nothing: the user
                    // types the instruction the task shows.
                    if let (None, Some(first)) = (&worktree, &mut first_instruction) {
                        first.delivery = InstructionDelivery::NotSent;
                    }
                    let waiting = u32::from(!prompt.is_empty());
                    let mut task = AgentTask {
                        delegated_by: None,
                        id,
                        project_id: link,
                        title,
                        profile: profile.id.clone(),
                        base_branch: base,
                        branch,
                        worktree_path: worktree.clone(),
                        workdir: worktree.unwrap_or(directory),
                        session_id,
                        terminal_id: None,
                        tool_exited: false,
                        state: AgentState::Preparing,
                        reason: None,
                        attention: None,
                        port,
                        prompt,
                        follow_ups: vec![],
                        tokens: None,
                        pr_url: None,
                        closed_how: None,
                        created_ms: now,
                        updated_ms: now,
                        closed_ms: None,
                        closed_commits: None,
                        closed_head_oid: None,
                        closed_merge_oid: None,
                        cleanup_error: None,
                        tokens_truncated: false,
                        activity_seq: 0,
                        // The launch below starts now; pi says when it reads its input.
                        starting_since_ms: (cli && profile.hooks == crate::profile::Hooks::Pi)
                            .then_some(now),
                        first_instruction,
                        mode: if cli { AgentMode::Cli } else { AgentMode::Chat },
                        chat: record.as_ref().map(|_| ChatSummary {
                            generation: 0,
                            process: ChatProcess::Starting,
                            waiting,
                            unknown: false,
                        }),
                        continues: carried.as_ref().map(|from| from.task.clone()),
                        was_chat: false,
                        imported: carried.as_ref().is_some_and(|from| from.imported),
                        location,
                    };
                    if let Err(error) = crate::limits::serialized(&task, crate::limits::TASK_BYTES)
                    {
                        return Ok(Err(Refused::Task(match error {
                            Fail::Domain(error) => error,
                            Fail::Internal(_) => AgentsError::InvalidInput,
                        })));
                    }
                    if let Some(stored) = &delegation
                        && let Err(error) = stored.check_shared(Path::new(&task.workdir))
                    {
                        return Ok(Err(Refused::Task(error)));
                    }
                    store::put(tx, &task)?;
                    // The child foreign key is immediate. A refusal rolls back this put too.
                    if let Some((seat, seen)) = &seat
                        && let Err(no) = seats::bind(tx, seat, seen, &mut task)?
                    {
                        return Ok(Err(Refused::Seat(no)));
                    }
                    if let Some((request_id, hash)) = &request {
                        store::set_request(tx, &task.id, request_id, hash)?;
                    }
                    let mut binding = Binding::new(now);
                    binding.launch_id = Some(uuid::Uuid::new_v4().simple().to_string());
                    binding.generation = 1;
                    if handover && cli {
                        binding.handover_profile=Some(crate::chat::terminal_policy::profile_hash(&profile));
                    }
                    // agy gets no prompt argument: its first launch waits at its prompt for an
                    // instruction, like a resumed session's (`Binding::resumed_session`).
                    binding.resumed_session = cli
                        && profile.hooks == crate::profile::Hooks::Antigravity
                        && task.worktree_path.is_some();
                    store::put_binding(tx, &task.id, &binding)?;
                    if let Some(record) = &record {
                        let first = request
                            .as_ref()
                            .map(|(request_id, _)| (request_id.as_str(), task.prompt.as_str()));
                        match chats::new_chat(tx, &task.id, record, first) {
                            // Another conversation holds an instruction of this id.
                            Err(rusqlite::Error::StatementChangedRows(0)) => {
                                return Ok(Err(Refused::Task(AgentsError::InvalidInput)));
                            }
                            stored => stored?,
                        }
                    }
                    if let Err(error) =
                        crate::delegation::ends::start(tx, &mut task, delegation.as_ref())?
                    {
                        return Ok(Err(Refused::Task(error)));
                    }
                    Ok(Ok(Reserved::New(Box::new((task, profile)))))
                },
                move |reserved, rev| {
                    let _tracked_reservation = committed_reservation;
                    let Reserved::New(new) = reserved else {
                        return;
                    };
                    let (task, profile) = new.as_ref();
                    if crate::first_instruction::is_queued(task) {
                        tracing::info!(agent = %task.id, outcome = "queued", "first instruction");
                    }
                    changed(&hub, task, rev, false);
                    if let Some(parent) = &task.delegated_by {
                        crate::events::changed_id(&hub, parent, rev);
                    }
                    let task = task.clone();
                    let profile = profile.clone();
                    let background = svc.background.clone();
                    let svc = svc.clone();
                    let _entered = handle.enter();
                    background.spawn(async move {
                        if task.delegated_by.is_some() {
                            svc.at(crate::chat::fault::Fault::ChildPrepare).await;
                        }
                        let project = project.as_ref().map(|(project, config)| (project, config));
                        if let Err(error) = svc
                            .prepare(&task, &profile, tool.as_ref(), project, once,guard.as_ref())
                            .await
                        {
                            // A conversation's error can name the work folder: the code alone.
                            if task.mode == AgentMode::Chat {
                                let code = error.code();
                                tracing::error!(%code,agent=%task.id,"agent preparation failed");
                            } else {
                                tracing::error!(?error,agent=%task.id,"agent preparation failed");
                            }
                            let _ = svc.preparation_failed(&task.id, &error).await;
                        }
                    });
                },
            )
            .await
            .internal("reserve agent")?;
        match committed {
            Ok((Reserved::New(new), _)) => Ok(Ok(new.0)),
            Ok((Reserved::Earlier(task), _)) => Ok(Ok(*task)),
            Err(Refused::Task(e)) => Err(Fail::Domain(e)),
            Err(Refused::Seat(no)) => Ok(Err(no)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The family after `family`. One that is added does not compile before it has its place here.
    fn next(family: Option<Family>) -> Option<Family> {
        match family {
            None => Some(Family::Codex),
            Some(Family::Codex) => Some(Family::Claude),
            Some(Family::Claude) => Some(Family::Synthetic),
            Some(Family::Synthetic) => Some(Family::Antigravity),
            Some(Family::Antigravity) => Some(Family::OpenCode),
            Some(Family::OpenCode) => Some(Family::Pi),
            Some(Family::Pi) => Some(Family::Omp),
            Some(Family::Omp) => Some(Family::Registered),
            Some(Family::Registered) => None,
        }
    }

    #[test]
    fn every_tool_is_found_by_its_name() {
        let mut names = HashSet::new();
        for family in std::iter::successors(next(None), |family| next(Some(*family))) {
            let name = tool_name(family, "claude");
            assert!(named_tool(&name).is_some(), "{name} is not in the list");
            assert!(names.insert(name), "{family:?} has the name of another");
        }
        assert!(named_tool("other").is_none());
        assert_eq!(tool_name(Family::Claude, "mine"), "claude");
    }

    #[test]
    fn allocate_port_skips_blocks_with_a_listening_port() {
        // Keep the fourth listener from the probe so another test cannot claim it in between.
        let (base, listener) = (20000..65520)
            .step_by(10)
            .find_map(|base| {
                let mut block = (base..=base + 9)
                    .map(|port| std::net::TcpListener::bind(("127.0.0.1", port)))
                    .collect::<std::io::Result<Vec<_>>>()
                    .ok()?;
                Some((base, block.swap_remove(3)))
            })
            .expect("available owned block");
        assert!(allocate_port_from(&HashSet::new(), base).expect("owned fixture") >= base + 10);
        drop(listener);
    }
}
