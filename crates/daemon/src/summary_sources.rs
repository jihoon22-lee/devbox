//! What `summary.rs` reads from the daemon: Git, projects, agent tasks, runs and schedules.
use super::state::Services;
use super::summary::{
    ClosedTask, Commit, Commits, Day, EndedRun, Failed, Failure, OpenTask, Records, SummarySources,
    closed_as,
};
use chrono::DateTime;
use devbox_agents::state::AgentState;
use devbox_notes::NotesError;
use devbox_protocol::Fail;
use devbox_runtime::{Run, RunOwner, RunState};
use futures::StreamExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

type R<T> = Result<T, Fail<NotesError>>;
/// Per project, both Git commands together.
const GIT_LIMIT: Duration = Duration::from_secs(3);
const COMMITS_PER_PROJECT: &str = "50";
const PERSONAL: &str = "개인";
/// The most `runtime.runs` gives.
const RUNS_READ: usize = 256;

/// `git log` arguments: the user's own commits (exact `<email>`) of `day`.
pub(super) fn log_args(day: &Day, email: &str) -> Vec<String> {
    vec![
        "log".into(),
        "--fixed-strings".into(),
        "--no-show-signature".into(),
        format!("--since={}", day.since),
        format!("--until={}", day.until),
        format!("--author=<{email}>"),
        "--format=%h%x1f%s".into(),
        "-n".into(),
        COMMITS_PER_PROJECT.into(),
    ]
}
/// `None` when the project has no `user.email` (nobody else's commits are listed).
pub(super) async fn project_commits(
    dir: &Path,
    day: &Day,
) -> Result<Option<Vec<(String, String)>>, devbox_git::GitError> {
    let (code, email, _) = devbox_git::run::output(dir, &["config", "user.email"]).await?;
    let email = email.trim();
    if code != 0 || email.is_empty() {
        return Ok(None);
    }
    let args = log_args(day, email);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (code, out, _) = devbox_git::run::output(dir, &args).await?;
    if code != 0 {
        // Not a repository yet, or no commits.
        return Ok(Some(Vec::new()));
    }
    Ok(Some(
        out.lines()
            .filter_map(|line| line.split_once('\x1f'))
            .map(|(hash, subject)| (hash.to_owned(), subject.to_owned()))
            .collect(),
    ))
}

/// Sorts the run list (latest starts first, at most 256) into what failed and what ended.
pub(super) fn records_of(runs: Vec<Run>, name: impl Fn(&str) -> String) -> Records {
    let since_ms = (runs.len() >= RUNS_READ)
        .then(|| runs.iter().map(|run| run.started_ms).min())
        .flatten()
        .and_then(|ms| i64::try_from(ms).ok());
    let mut out = Records {
        since_ms,
        ..Records::default()
    };
    for run in runs {
        let ended = run.ended_ms.or(run.exit.as_ref().map(|e| e.ended_ms));
        let Some(at) = ended.and_then(|ms| i64::try_from(ms).ok()) else {
            continue;
        };
        let project = run
            .project_id
            .as_deref()
            .map_or_else(|| PERSONAL.into(), &name);
        match run.state {
            RunState::Failed => out.failures.push(Failure {
                project_id: run.project_id,
                project,
                what: Failed::Run {
                    kind: run.kind,
                    id: run.def_id,
                    run_id: run.id,
                },
                at_ms: at,
            }),
            // `Exited` is exit code 0.
            RunState::Exited | RunState::Stopped => out.ended.push(EndedRun {
                project,
                project_id: run.project_id,
                kind: run.kind,
                def_id: run.def_id,
                run_id: run.id,
                ended_ms: at,
            }),
            RunState::Starting | RunState::Running | RunState::Restarting => {}
        }
    }
    out
}

pub(super) struct Live {
    pub(super) s: Arc<Services>,
}
impl Live {
    async fn projects(&self) -> R<Vec<devbox_projects::Project>> {
        let list = self.s.projects.list(devbox_projects::ListProjects {}).await;
        Ok(list
            .map_err(|_| Fail::Internal("list projects".into()))?
            .items)
    }
    /// A title comes from an instruction or a user: stored values in it are masked as in a text
    /// that goes into a note. A branch, which is made from a title, is masked whole.
    async fn mask_names(&self, titles: Vec<&mut String>, branches: Vec<&mut String>) -> R<()> {
        if titles.is_empty() {
            return Ok(());
        }
        let known = super::insert_note::known(&self.s).await?;
        for title in titles {
            let mut mask = |text: &str| {
                let masked = known.mask(text);
                (masked.text, masked.count)
            };
            *title = devbox_notes::masked_label(title, &mut mask).0;
        }
        for branch in branches {
            if known.in_name(branch) {
                *branch = devbox_secrets::mask::MASK.into();
            }
        }
        Ok(())
    }
}
impl SummarySources for Live {
    async fn activity_ms(&self, day: &Day) -> R<i64> {
        devbox_activity::store::total_ms(&self.s.db, day.start_ms, day.end_ms)
            .await
            .map_err(|_| Fail::Internal("read daily activity duration".into()))
    }
    async fn closed_tasks(&self, hours: u32) -> R<Vec<ClosedTask>> {
        let tasks = self.s.agents.all_tasks(Some(hours)).await;
        let tasks = tasks.map_err(|_| Fail::Internal("read agent tasks".into()))?;
        let mut tasks: Vec<ClosedTask> = tasks
            .into_iter()
            .filter_map(|t| {
                Some(ClosedTask {
                    closed_ms: t.closed_ms?,
                    id: t.id,
                    title: t.title,
                    how: closed_as(t.closed_how, t.location),
                    pr_url: t.pr_url,
                })
            })
            .collect();
        let titles = tasks.iter_mut().map(|t| &mut t.title).collect();
        self.mask_names(titles, Vec::new()).await?;
        Ok(tasks)
    }
    async fn open_tasks(&self) -> R<Vec<OpenTask>> {
        let projects = self.projects().await?;
        let name = |id: &str| {
            projects
                .iter()
                .find(|p| p.id == id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone())
        };
        let tasks = self
            .s
            .agents
            .all_tasks(Some(0))
            .await
            .map_err(|_| Fail::Internal("read open agent tasks".into()))?;
        let mut tasks: Vec<OpenTask> = tasks
            .into_iter()
            .filter(|t| t.state != AgentState::Closed)
            .map(|t| OpenTask {
                id: t.id,
                title: t.title,
                state: t.state,
                project: t.project_id.as_deref().map(name),
                branch: t.branch,
                updated_ms: t.updated_ms,
            })
            .collect();
        let names = tasks.iter_mut().map(|t| (&mut t.title, &mut t.branch));
        let (titles, branches): (Vec<_>, Vec<_>) = names.unzip();
        self.mask_names(titles, branches.into_iter().flatten().collect())
            .await?;
        Ok(tasks)
    }
    async fn commits(&self, day: &Day) -> R<Commits> {
        let projects = self.projects().await?;
        let results: Vec<_> = futures::stream::iter(projects)
            .map(|p| async move {
                let read =
                    tokio::time::timeout(GIT_LIMIT, project_commits(Path::new(&p.path), day));
                (p.name, read.await)
            })
            .buffered(4)
            .collect()
            .await;
        let mut out = Commits::default();
        for (project, read) in results {
            match read {
                Ok(Ok(Some(list))) => {
                    out.items
                        .extend(list.into_iter().map(|(hash, subject)| Commit {
                            project: project.clone(),
                            hash,
                            subject,
                        }))
                }
                Ok(Ok(None)) => {}
                // Timed out (git is killed on drop) or could not run.
                Ok(Err(_)) | Err(_) => out.unread.push(project),
            }
        }
        Ok(out)
    }
    async fn records(&self) -> R<Records> {
        let projects = self.projects().await?;
        let name = |id: &str| {
            projects
                .iter()
                .find(|p| p.id == id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone())
        };
        let runs = self
            .s
            .runs
            .runs(devbox_runtime::RunsQuery {
                owner: None,
                project_id: None,
                agent_id: None,
                limit: RUNS_READ as u32,
                ..Default::default()
            })
            .await
            .map_err(|_| Fail::Internal("list runs".into()))?;
        let mut out = records_of(runs.items, name);
        let personal = (RunOwner::Personal, PERSONAL.to_owned());
        let owners = projects
            .into_iter()
            .map(|p| (RunOwner::Project { id: p.id }, p.name));
        for (owner, project) in std::iter::once(personal).chain(owners) {
            let query = devbox_runtime::SchedulesQuery {
                owner: Some(owner.clone()),
                project_id: None,
            };
            // No `devbox.toml`, untrusted or invalid: nothing to report here.
            let Ok(schedules) = self.s.runs.schedules(query).await else {
                continue;
            };
            for item in schedules.items {
                let Some(last) = item.last else { continue };
                let at = DateTime::parse_from_rfc3339(&last.at).map(|t| t.timestamp_millis());
                if last.result == devbox_runtime::ScheduleOutcome::Failed
                    && let Ok(at) = at
                {
                    out.failures.push(Failure {
                        project_id: owner.project_id().map(str::to_owned),
                        project: project.clone(),
                        what: Failed::Schedule {
                            id: item.id,
                            run_id: last.run_id,
                        },
                        at_ms: at,
                    });
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "summary_sources_tests.rs"]
mod tests;
