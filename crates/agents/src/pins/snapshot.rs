//! Summaries contain only names, opaque event identities and a small file list.
//! No commands, conversation bodies or note contents are stored with pins.
use super::{PinFact, PinFactKind as Fact, PinKind, PinTarget};
use crate::{
    AgentTask, inbox, service::now_ms, state::AgentState, store, task_info::AttentionKind,
};
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const TASKS: usize = 48;
const RUNS: usize = 24;

fn digest(data: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(data).expect("closed observation types serialize"))
    )
}

fn label(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(160).collect()
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub label: String,
    facts: Vec<PinFact>,
    pub incomplete: bool,
    #[serde(default)]
    pub vault: Option<String>,
    files_truncated: bool,
    files: Option<Vec<PinFact>>,
}
impl Snapshot {
    pub(super) fn unreadable() -> Self {
        Self::new("확인할 수 없는 관심 대상")
    }
    fn new(title: &str) -> Self {
        Self {
            label: label(title),
            ..Self::default()
        }
    }
    fn fact(&mut self, kind: Fact, title: &str, source: Option<PinTarget>, key: &impl Serialize) {
        let token = digest(&(kind, &source, key));
        self.facts.push(PinFact {
            kind,
            label: label(title),
            token,
            source,
        });
    }
    fn task(&mut self, tx: &Transaction<'_>, t: &AgentTask) -> rusqlite::Result<()> {
        let source = Some(PinTarget {
            kind: PinKind::Task,
            id: t.id.clone(),
        });
        if let Some(entry) = inbox::item(tx, t, now_ms())? {
            let kind = match entry.kind {
                AttentionKind::Failed => Fact::Failure,
                AttentionKind::Request => Fact::Question,
                AttentionKind::Estimated => Fact::Progress,
                AttentionKind::Result => Fact::Result,
            };
            self.fact(kind, &t.title, source.clone(), &entry.mark);
        }
        let state = match t.state {
            AgentState::Idle => "다음 지시 대기",
            AgentState::Preparing => "준비 중",
            AgentState::Running => "실행 중",
            AgentState::Waiting => "입력 대기",
            AgentState::Closed => "닫힘",
            AgentState::Failed => "실패",
            AgentState::Review => "검토 대기",
        };
        self.fact(
            Fact::Progress,
            &format!("{} · {state}", t.title),
            source,
            &(t.state, &t.title),
        );
        Ok(())
    }
    fn run(&mut self, run: &RunInfo) {
        let failed = run.state == "failed"
            || run
                .exit
                .as_ref()
                .is_some_and(|e| e.code.is_some_and(|code| code != 0) || e.signal.is_some());
        let (kind, status) = match run.state.as_str() {
            "stopped" => (Fact::Progress, "중지됨"),
            _ if failed => (Fact::Failure, "실패"),
            "exited" if run.exit.as_ref().and_then(|e| e.code) == Some(0) => {
                if run.kind == "agentTest" {
                    (Fact::Check, "검사 통과")
                } else {
                    (Fact::Result, "완료")
                }
            }
            "starting" => (Fact::Progress, "시작 중"),
            "running" => (Fact::Progress, "실행 중"),
            "restarting" => (Fact::Progress, "다시 시작 중"),
            _ => (Fact::Progress, "결과 확인 필요"),
        };
        self.fact(
            kind,
            &format!("{} · {status}", run.def_id),
            Some(PinTarget {
                kind: PinKind::Run,
                id: run.id.clone(),
            }),
            run,
        );
    }
    pub(super) fn delta(&self, old: &Self, detail: bool) -> Vec<PinFact> {
        let mut rows: Vec<_> = self
            .facts
            .iter()
            .filter(|f| !old.facts.iter().any(|o| o.token == f.token))
            .cloned()
            .collect();
        if detail && let Some(files) = &self.files {
            let before = old.files.as_deref().unwrap_or_default();
            for item in files {
                if !before.iter().any(|f| f.token == item.token) {
                    rows.push(item.clone());
                }
            }
            if !self.files_truncated {
                for item in before {
                    if !files
                        .iter()
                        .any(|f| f.token.get(..64) == item.token.get(..64))
                    {
                        rows.push(PinFact {
                            label: format!("변경 목록에서 빠짐 · {}", item.label),
                            ..item.clone()
                        });
                    }
                }
            }
        }
        rows.sort_by_key(|row| match row.kind {
            Fact::Question | Fact::Failure => 0,
            Fact::Progress => 2,
            _ => 1,
        });
        rows
    }
}

pub(super) struct Observation {
    pub state: Snapshot,
    pub folder: Option<PathBuf>,
}
impl Observation {
    pub(super) fn note(source: &[u8], name: &str, hash: String) -> Self {
        let mut state = Snapshot::new(name);
        state.vault = Some(digest(&source));
        state.fact(Fact::Note, name, None, &hash);
        Self {
            state,
            folder: None,
        }
    }
    pub(super) fn stamp(&self) -> String {
        digest(&(&self.state, &self.folder))
    }
    pub(super) async fn files(&mut self) {
        let Some(path) = &self.folder else { return };
        match file_facts(path).await {
            Some((files, truncated)) => {
                self.state.files = Some(files);
                self.state.files_truncated = truncated;
                self.state.incomplete |= truncated;
            }
            None => self.state.incomplete = true,
        }
    }
}

// Only on explicit selection and outside SQLite. Use the same restricted Git view as handover.
#[cfg(target_os = "linux")]
async fn file_facts(path: &std::path::Path) -> Option<(Vec<PinFact>, bool)> {
    use nix::fcntl::{AT_FDCWD, OFlag, OpenHow, ResolveFlag, openat2};
    use std::fs::File;
    use std::os::unix::fs::MetadataExt;
    if !path.is_absolute() || tokio::fs::canonicalize(path).await.ok()? != path {
        return None;
    }
    let how = OpenHow::new()
        .flags(OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_DIRECTORY)
        .resolve(ResolveFlag::RESOLVE_NO_SYMLINKS);
    let dir = File::from(openat2(AT_FDCWD, path, how).ok()?);
    let view = devbox_git::untrusted::UntrustedFolder::open(dir.try_clone().ok()?)
        .await
        .ok()??;
    let changes = view.changes_within(96, 32 * 1024).await.ok()?;
    let mut files = Vec::new();
    let mut truncated = changes.truncated;
    for item in changes.items {
        let how = OpenHow::new()
            .flags(OFlag::O_PATH | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC)
            .resolve(ResolveFlag::RESOLVE_BENEATH | ResolveFlag::RESOLVE_NO_SYMLINKS);
        let meta = openat2(&dir, item.path.as_str(), how)
            .ok()
            .and_then(|fd| File::from(fd).metadata().ok())
            .map(|m| {
                (
                    m.dev(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                    m.ctime(),
                    m.ctime_nsec(),
                )
            });
        truncated |=
            meta.is_none() && item.status != devbox_git::untrusted::UntrustedStatus::Deleted;
        let token = digest(&(&item.path, format!("{:?}", item.status), meta));
        files.push(PinFact {
            kind: Fact::File,
            label: label(&item.path),
            token: format!("{}{token}", digest(&item.path)),
            source: None,
        });
    }
    files.sort_by(|a, b| a.token.cmp(&b.token));
    Some((files, truncated))
}
#[cfg(not(target_os = "linux"))]
async fn file_facts(_: &std::path::Path) -> Option<(Vec<PinFact>, bool)> {
    None
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunInfo {
    project_id: Option<String>,
    id: String,
    def_id: String,
    kind: String,
    state: String,
    attempt_id: Option<String>,
    exit: Option<Exit>,
}
#[derive(Serialize, Deserialize)]
struct Exit {
    code: Option<i32>,
    signal: Option<String>,
}

fn read_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<RunInfo>> {
    let Some(body) = row.get::<_, Option<String>>(3)? else {
        return Ok(None);
    };
    let Ok(run) = serde_json::from_str::<RunInfo>(&body) else {
        return Ok(None);
    };
    let owner = run
        .project_id
        .as_ref()
        .map_or_else(|| "personal".to_string(), |id| format!("project:{id}"));
    if row.get::<_, String>(0)? != run.id
        || row.get::<_, String>(1)? != owner
        || row.get::<_, Option<String>>(2)? != run.project_id
    {
        return Ok(None);
    }
    Ok(Some(run))
}
const RUNS_QUERY: &str = "SELECT id,owner,project_id,CASE WHEN json_valid(body) THEN json_extract(body,'$.run') END FROM runtime_runs";
fn recent(tx: &Transaction<'_>, target: &PinTarget, state: &mut Snapshot) -> rusqlite::Result<()> {
    let (clause, filter) = match target.kind {
        PinKind::Task => (
            "(CASE WHEN json_valid(body) THEN CASE WHEN json_extract(body,'$.run.kind')='agentTest' THEN COALESCE(json_extract(body,'$.run.agentId'),json_extract(body,'$.worktree')) END END)=?1",
            target.id.clone(),
        ),
        PinKind::Project => ("owner=?1", format!("project:{}", target.id)),
        _ => return Ok(()),
    };
    let sql = format!("{RUNS_QUERY} WHERE {clause} ORDER BY started_ms DESC,id LIMIT ?2");
    let mut statement = tx.prepare_cached(&sql)?;
    for (index, entry) in statement
        .query_map(rusqlite::params![filter, RUNS + 1], read_run)?
        .enumerate()
    {
        if index == RUNS {
            state.incomplete = true;
            break;
        }
        if let Some(run) = entry? {
            state.run(&run);
        } else {
            state.incomplete = true;
        }
    }
    Ok(())
}

pub(super) fn observe(
    tx: &Transaction<'_>,
    target: &PinTarget,
) -> rusqlite::Result<Option<Observation>> {
    let mut folder = None;
    let mut state = match target.kind {
        PinKind::Project => {
            let Some((name, path)) = tx
                .query_row(
                    "SELECT name,path FROM projects_projects WHERE id=?1",
                    [&target.id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
            else {
                return Ok(None);
            };
            folder = Some(PathBuf::from(path));
            let mut state = Snapshot::new(&name);
            let mut q=tx.prepare_cached("SELECT body,id FROM agents_tasks WHERE project_id=?1 ORDER BY updated_ms DESC,id LIMIT ?2")?;
            let mut rows = q.query(rusqlite::params![target.id, TASKS + 1])?;
            for index in 0..=TASKS {
                let Some(row) = rows.next()? else {
                    break;
                };
                if index == TASKS {
                    state.incomplete = true;
                    break;
                }
                if let Ok(t) = store::decode(row) {
                    state.task(tx, &t)?
                } else {
                    state.incomplete = true;
                }
            }
            state
        }
        PinKind::Task => {
            let Some(t) = store::get(tx, &target.id)? else {
                return Ok(None);
            };
            let mut state = Snapshot::new(&t.title);
            if t.state != AgentState::Closed && !t.workdir.is_empty() {
                folder = Some(t.workdir.clone().into());
            }
            state.task(tx, &t)?;
            state
        }
        PinKind::Run => {
            let Some(run) = tx
                .query_row(&format!("{RUNS_QUERY} WHERE id=?1"), [&target.id], read_run)
                .optional()?
                .flatten()
            else {
                return Ok(None);
            };
            let mut state = Snapshot::new(&run.def_id);
            state.run(&run);
            state
        }
        PinKind::Note => return Ok(None),
    };
    recent(tx, target, &mut state)?;
    Ok(Some(Observation { state, folder }))
}
