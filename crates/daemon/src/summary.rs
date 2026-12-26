//! `notes.insert_summary`: "오늘 한 일" for one local calendar day
//! `[00:00, next 00:00)`: the user's commits in registered projects, agent tasks
//! closed that day, ended and failed runs/schedules and total recorded activity time.
use super::state::Services;
use super::summary_sources::Live;
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use devbox_agents::TaskLocation;
use devbox_agents::state::{AgentState, CloseHow};
use devbox_notes::{DevboxLink, InsertSummary, NotesError, SummaryInserted, devbox_link};
use devbox_protocol::Fail;
use devbox_runtime::RunKind;
use std::future::Future;
use std::sync::Arc;

type R<T> = Result<T, Fail<NotesError>>;
const HOUR_MS: i64 = 3_600_000;
/// Lines per section; the rest is counted.
const SECTION_LINES: usize = 100;
const TEXT_CHARS: usize = 200;

/// One local calendar day and the same bounds for `git log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Day {
    pub date: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub since: String,
    /// Inclusive in Git, so one second before the next midnight.
    pub until: String,
}
fn midnight<Tz: TimeZone>(date: NaiveDate, tz: &Tz) -> Option<DateTime<Tz>> {
    let at = date.and_hms_opt(0, 0, 0)?;
    // A DST gap at midnight starts the day at the first valid local time.
    tz.from_local_datetime(&at).earliest().or_else(|| {
        tz.from_local_datetime(&(at + chrono::Duration::hours(1)))
            .earliest()
    })
}
impl Day {
    pub(super) fn new<Tz: TimeZone>(date: NaiveDate, tz: &Tz) -> Option<Self>
    where
        Tz::Offset: std::fmt::Display,
    {
        let start = midnight(date, tz)?;
        let end = midnight(date.succ_opt()?, tz)?;
        let git = "%Y-%m-%d %H:%M:%S %z";
        Some(Self {
            date: date.format("%Y-%m-%d").to_string(),
            start_ms: start.timestamp_millis(),
            end_ms: end.timestamp_millis(),
            since: start.format(git).to_string(),
            until: (end - chrono::Duration::seconds(1)).format(git).to_string(),
        })
    }
    fn contains(&self, ms: i64) -> bool {
        (self.start_ms..self.end_ms).contains(&ms)
    }
}

#[derive(Debug, Clone)]
pub(super) struct ClosedTask {
    pub id: String,
    pub title: String,
    pub how: Option<CloseHow>,
    pub pr_url: Option<String>,
    pub closed_ms: i64,
}
#[derive(Debug, Clone)]
pub(super) struct OpenTask {
    pub id: String,
    pub title: String,
    pub state: AgentState,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub updated_ms: i64,
}
#[derive(Debug, Clone)]
pub(super) struct Commit {
    pub project: String,
    pub hash: String,
    pub subject: String,
}
#[derive(Debug, Clone, Default)]
pub(super) struct Commits {
    pub items: Vec<Commit>,
    /// Projects whose Git did not answer in time.
    pub unread: Vec<String>,
}
#[derive(Debug, Clone)]
pub(super) enum Failed {
    Run {
        kind: RunKind,
        id: String,
        run_id: String,
    },
    /// A schedule's last claim failed (its run may be listed as a `Scheduled` run).
    Schedule { id: String, run_id: Option<String> },
}
#[derive(Debug, Clone)]
pub(super) struct Failure {
    /// `None` for a personal run; `project` is only the name the line shows.
    pub project_id: Option<String>,
    pub project: String,
    pub what: Failed,
    pub at_ms: i64,
}
/// One run that ended well or was stopped. A failed one is only a [`Failure`].
#[derive(Debug, Clone)]
pub(super) struct EndedRun {
    /// Two projects may share a name, so runs are counted by this.
    pub project_id: Option<String>,
    pub project: String,
    pub kind: RunKind,
    pub def_id: String,
    pub run_id: String,
    pub ended_ms: i64,
}
#[derive(Debug, Clone, Default)]
pub(super) struct Records {
    pub failures: Vec<Failure>,
    pub ended: Vec<EndedRun>,
    /// When the run list is full (256), the earliest start in it.
    pub since_ms: Option<i64>,
}

/// Where the summary reads from (tests inject fakes).
pub(super) trait SummarySources: Sync {
    fn activity_ms(&self, day: &Day) -> impl Future<Output = R<i64>> + Send;
    /// Tasks closed within the last `hours` (open tasks are left out).
    fn closed_tasks(&self, hours: u32) -> impl Future<Output = R<Vec<ClosedTask>>> + Send;
    /// Currently open agent tasks (included only when summarizing today).
    fn open_tasks(&self) -> impl Future<Output = R<Vec<OpenTask>>> + Send;
    fn commits(&self, day: &Day) -> impl Future<Output = R<Commits>> + Send;
    /// Recent failed and ended runs and schedules whose last claim failed, any day.
    fn records(&self) -> impl Future<Output = R<Records>> + Send;
}

/// One line of source text: control characters become spaces and comment
/// delimiters are escaped, so nothing can end or forge a summary block.
fn clean(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(TEXT_CHARS)
        .collect();
    flat.replace("<!--", "&lt;!--")
        .replace("-->", "--&gt;")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn section(out: &mut String, title: &str, lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!("- {title}\n"));
    let more = lines.len().saturating_sub(SECTION_LINES);
    for line in lines.into_iter().take(SECTION_LINES) {
        out.push_str(&format!("  - {line}\n"));
    }
    if more > 0 {
        out.push_str(&format!("  - 외 {more}개\n"));
    }
}
/// Only a work folder's task loses a folder and a branch by a discard. Any other just ended.
pub(super) fn closed_as(how: Option<CloseHow>, location: TaskLocation) -> Option<CloseHow> {
    match how {
        Some(CloseHow::Discarded) if location != TaskLocation::Worktree => Some(CloseHow::Ended),
        other => other,
    }
}
fn how(how: Option<CloseHow>) -> &'static str {
    match how {
        Some(CloseHow::Merged) => "병합됨",
        Some(CloseHow::PullRequest) => "PR",
        Some(CloseHow::Discarded) => "폐기",
        Some(CloseHow::Archived) => "목록에서 정리",
        Some(CloseHow::Ended) => "끝냄",
        Some(CloseHow::Imported) => "가져옴",
        None => "닫힘",
    }
}
fn agent_state_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Preparing => "준비 중",
        AgentState::Running => "실행 중",
        AgentState::Waiting => "입력 대기",
        AgentState::Idle => "다음 지시 대기",
        AgentState::Failed => "실패",
        AgentState::Review => "검토 대기",
        AgentState::Closed => "닫힘",
    }
}
fn open_task_rank(state: AgentState) -> u8 {
    match state {
        AgentState::Waiting => 0,
        AgentState::Idle => 1,
        AgentState::Failed => 2,
        AgentState::Review => 3,
        AgentState::Running => 4,
        AgentState::Preparing => 5,
        AgentState::Closed => 6,
    }
}
fn kind(kind: RunKind) -> &'static str {
    match kind {
        RunKind::Task => "작업",
        RunKind::Service => "서비스",
        RunKind::Scheduled => "예약 실행",
        RunKind::AgentTest => "에이전트 테스트",
    }
}

/// One line per definition of an owner: how often it ran and a link to the run that ended
/// last, in the order of those last ends.
fn ended_lines(mut ended: Vec<EndedRun>) -> Vec<String> {
    ended.sort_by_key(|r| r.ended_ms);
    let mut groups: Vec<(EndedRun, usize)> = Vec::new();
    for run in ended {
        let same = groups.iter().position(|(last, _)| {
            (&last.project_id, last.kind, &last.def_id) == (&run.project_id, run.kind, &run.def_id)
        });
        let count = same.map_or(0, |at| groups.remove(at).1);
        groups.push((run, count + 1));
    }
    groups
        .into_iter()
        .map(|(run, count)| {
            let link = devbox_link(DevboxLink::Run, &run.run_id, &clean(&run.def_id));
            let project = clean(&run.project);
            format!("{project}: {link} ({}) · {count}회", kind(run.kind))
        })
        .collect()
}

/// The block text for `day`, read at `now_ms`.
pub(super) async fn compose(src: &impl SummarySources, day: &Day, now_ms: i64) -> R<String> {
    // Back to that day's midnight (plus an hour of slack for the clock read
    // inside the source), never "the last 24 hours".
    let back = ((now_ms - day.start_ms).max(0) as u64).div_ceil(HOUR_MS as u64) + 1;
    let hours = u32::try_from(back).unwrap_or(u32::MAX);
    let mut tasks: Vec<ClosedTask> = src
        .closed_tasks(hours)
        .await?
        .into_iter()
        // An imported conversation was no work here, whenever it was held.
        .filter(|t| day.contains(t.closed_ms) && t.how != Some(CloseHow::Imported))
        .collect();
    tasks.sort_by_key(|t| t.closed_ms);
    let mut open_tasks: Vec<OpenTask> = if day.contains(now_ms) {
        src.open_tasks()
            .await?
            .into_iter()
            .filter(|t| t.state != AgentState::Closed)
            .collect()
    } else {
        Vec::new()
    };
    open_tasks.sort_by(|a, b| {
        open_task_rank(a.state)
            .cmp(&open_task_rank(b.state))
            .then_with(|| b.updated_ms.cmp(&a.updated_ms))
    });
    let commits = src.commits(day).await?;
    let records = src.records().await?;
    // The list holds the latest starts: a full one may have dropped runs of this day.
    let cut = records.since_ms.is_some_and(|since| since > day.start_ms);
    let ended: Vec<EndedRun> = records
        .ended
        .into_iter()
        .filter(|r| day.contains(r.ended_ms))
        .collect();
    let failures: Vec<Failure> = records
        .failures
        .into_iter()
        .filter(|f| day.contains(f.at_ms))
        .collect();
    // A failed scheduled run already stands for its schedule's failed claim.
    let ran: std::collections::HashSet<_> = failures
        .iter()
        .filter_map(|f| match &f.what {
            Failed::Run {
                kind: RunKind::Scheduled,
                run_id,
                ..
            } => Some((f.project_id.as_deref(), run_id.as_str())),
            _ => None,
        })
        .collect();
    let mut out = String::new();
    let activity = src.activity_ms(day).await?;
    if activity > 0 {
        let minutes = (activity + 30_000) / 60_000;
        let duration = match minutes {
            0 => "1분 미만".into(),
            1..=59 => format!("{minutes}분"),
            _ => format!("{}시간 {}분", minutes / 60, minutes % 60),
        };
        out.push_str(&format!("- 활동 시간: {duration}\n"));
    }
    let commit_lines = commits
        .items
        .iter()
        .map(|c| {
            format!(
                "{}: {} {}",
                clean(&c.project),
                clean(&c.hash),
                clean(&c.subject)
            )
        })
        .collect();
    section(&mut out, "커밋", commit_lines);
    let task_lines = tasks
        .iter()
        .map(|t| {
            let link = devbox_link(DevboxLink::Task, &t.id, &clean(&t.title));
            let mut line = format!("{link} · {}", how(t.how));
            if let Some(url) = t.pr_url.as_deref().filter(|u| u.starts_with("https://")) {
                line.push_str(&format!(" · {}", clean(url)));
            }
            line
        })
        .collect();
    section(&mut out, "닫힌 에이전트 작업", task_lines);
    let open_lines = open_tasks
        .iter()
        .map(|t| {
            let link = devbox_link(DevboxLink::Task, &t.id, &clean(&t.title));
            let mut line = format!("{link} · {}", agent_state_label(t.state));
            if let Some(project) = &t.project {
                line.push_str(&format!(" · {}", clean(project)));
            }
            if let Some(branch) = t.branch.as_deref().map(clean).filter(|b| !b.is_empty()) {
                line.push_str(&format!(" ({branch})"));
            }
            line
        })
        .collect();
    section(&mut out, "열린 에이전트 작업", open_lines);
    section(&mut out, "끝난 실행", ended_lines(ended));
    let mut failure_lines = Vec::new();
    let mut schedules = std::collections::HashMap::new();
    for f in &failures {
        match &f.what {
            Failed::Run {
                kind: k,
                id,
                run_id,
            } => failure_lines.push(format!(
                "{}: {} ({})",
                clean(&f.project),
                devbox_link(DevboxLink::Run, run_id, &clean(id)),
                kind(*k)
            )),
            Failed::Schedule {
                run_id: Some(run_id),
                ..
            } if ran.contains(&(f.project_id.as_deref(), run_id.as_str())) => {}
            Failed::Schedule { id, .. } => {
                let (_, count) = schedules.entry(f.project_id.as_deref()).or_insert_with(|| {
                    let index = failure_lines.len();
                    failure_lines.push(format!("{}: 예약 {}", clean(&f.project), clean(id)));
                    (index, 0usize)
                });
                *count += 1;
            }
        }
    }
    for (index, count) in schedules.into_values() {
        if count > 1 {
            failure_lines[index].push_str(&format!(" 외 {}개", count - 1));
        }
    }
    section(&mut out, "실패한 실행·예약", failure_lines);
    if cut {
        out.push_str("- 실행이 많아 최근 256개만 보았습니다.\n");
    }
    if !commits.unread.is_empty() {
        let names: Vec<String> = commits.unread.iter().map(|p| clean(p)).collect();
        out.push_str(&format!(
            "- 커밋을 읽지 못한 프로젝트: {}\n",
            names.join(", ")
        ));
    }
    if out.is_empty() {
        out.push_str("- 기록된 일이 없습니다.\n");
    }
    Ok(format!("### 오늘 한 일\n{out}"))
}

fn parse_date(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .filter(|d| d.format("%Y-%m-%d").to_string() == date)
}

/// `notes.insert_summary` handler.
pub(super) async fn insert(s: Arc<Services>, p: InsertSummary) -> R<SummaryInserted> {
    insert_at(s, p, Local::now()).await
}

/// `now` is when the request came: the day, whether open tasks are listed and the note that
/// is written all follow from it, however late the sources answer.
pub(super) async fn insert_at(
    s: Arc<Services>,
    p: InsertSummary,
    now: DateTime<Local>,
) -> R<SummaryInserted> {
    let date = match p.date.as_deref() {
        None => now.date_naive(),
        Some(date) => parse_date(date).ok_or(NotesError::InvalidInput)?,
    };
    let day = Day::new(date, &chrono::Local).ok_or(NotesError::InvalidInput)?;
    let markdown = compose(&Live { s: s.clone() }, &day, now.timestamp_millis()).await?;
    let pc = s.notes.pc_name().await;
    s.notes.insert_summary(&day.date, &pc, &markdown).await
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
