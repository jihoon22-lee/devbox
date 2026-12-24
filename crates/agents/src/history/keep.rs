//! How long past tasks are kept. The user chooses it, and `agents_keep` of this very database holds
//! the choice: copied settings delete nothing. Without a choice nothing is deleted by itself.
//!
//! What is counted for the user and what the daily deletion takes is found by one function,
//! [`AgentsService::old_tasks`]. Whatever it cannot find out about a task keeps that task.

use super::delete::{KeptReason, blocked, is_gone};
use crate::{
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
    store,
};
use devbox_protocol::Internal;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};
use ts_rs::TS;

/// Whether the daemon deletes old tasks by itself. A version with `false` stops only that, should
/// it ever go wrong: the choice stays, and what the user deletes still goes.
pub(super) const DAILY_DELETE: bool = true;
/// What can be chosen.
const DAYS: [u32; 3] = [30, 90, 180];
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// A longer time since the last deletion can be a clock that is ahead.
const LONG_MS: i64 = 7 * DAY_MS;
/// Tasks deleted before the others who write get a rest.
const ROUND: usize = 200;
const REST: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetKeep {
    /// Counts for 30, 90 or 180 days. Without it, for the chosen ones.
    #[serde(default)]
    #[ts(optional)]
    pub days: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HistoryKeep {
    /// The chosen days that a task is kept after it was closed. `None`: until the user deletes it.
    pub days: Option<u32>,
    /// Tasks that would be deleted now for the days asked about.
    pub count: u32,
    /// Tasks just as old that would stay: their work folder or their branch is still there, or
    /// that cannot be told.
    pub skipped: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetKeep {
    /// 30, 90 or 180. `None`: until the user deletes them.
    pub days: Option<u32>,
}

/// The user's choice and when the daily deletion was last done for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chosen {
    days: u32,
    ran_ms: i64,
}

impl Chosen {
    /// Days that this version does not offer are no choice: nothing is deleted for them.
    fn read(tx: &Transaction<'_>) -> rusqlite::Result<Option<Self>> {
        let row: Option<(Option<i64>, i64)> = tx
            .query_row("SELECT days,ran_ms FROM agents_keep", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        Ok(row.and_then(|(stored, ran_ms)| {
            let days = DAYS
                .into_iter()
                .find(|days| stored == Some((*days).into()))?;
            Some(Self { days, ran_ms })
        }))
    }
}

/// Tasks that were closed before this time are old.
fn limit(days: u32, now_ms: i64) -> i64 {
    now_ms - i64::from(days) * DAY_MS
}

/// One that was closed before it was made was closed while the clock was behind: when that was is
/// not known.
fn is_old(task: &AgentTask, limit_ms: i64) -> bool {
    task.closed_ms
        .is_some_and(|closed_ms| (task.created_ms..limit_ms).contains(&closed_ms))
}

/// The tasks older than a limit.
struct Old {
    /// Those that go, the first closed first.
    go: Vec<String>,
    /// How many stay.
    stay: usize,
}

/// What has to be gone before the record of an old task goes.
struct Left {
    id: String,
    folder: Option<String>,
    /// The project and the name.
    branch: Option<(String, String)>,
}

/// Why the daily deletion left a task out after all.
enum Spared {
    Kept,
    /// The user chose anew. The others stay too.
    ChosenAnew,
}

impl From<KeptReason> for Spared {
    fn from(_: KeptReason) -> Self {
        Self::Kept
    }
}

/// Why the clock may be wrong, so that old tasks stay for another day although it is time. If it is
/// ahead and is corrected within that day, `ran_ms` lies ahead at the next look and nothing went.
///
/// A task whose closing time lies ahead stops only the first deletion: it would do so every day
/// until then, and it never counts as old itself.
pub(super) fn doubt(ran_ms: i64, now_ms: i64, closed_ahead: bool) -> Option<&'static str> {
    if ran_ms > now_ms {
        Some("the last time lies ahead")
    } else if ran_ms == 0 {
        closed_ahead.then_some("a closing time lies ahead")
    } else {
        (now_ms - ran_ms > LONG_MS).then_some("the last time is long ago")
    }
}

fn offered(days: Option<u32>) -> Result<()> {
    match days {
        Some(days) if !DAYS.contains(&days) => Err(AgentsError::InvalidInput.into()),
        _ => Ok(()),
    }
}

impl AgentsService {
    pub async fn history_keep(&self, p: GetKeep) -> Result<HistoryKeep> {
        offered(p.days)?;
        let days = self.chosen_days().await?;
        self.count_old(days, p.days.or(days)).await
    }

    async fn chosen_days(&self) -> Result<Option<u32>> {
        let chosen = self.db.read(Chosen::read).await;
        let chosen = chosen.internal("read how long past tasks are kept")?;
        Ok(chosen.map(|chosen| chosen.days))
    }

    /// Deletes nothing yet: the next hour does, for the new choice.
    pub async fn set_history_keep(&self, p: SetKeep) -> Result<HistoryKeep> {
        offered(p.days)?;
        let kept_for = |days: Option<u32>| days.unwrap_or(u32::MAX);
        if kept_for(p.days) > kept_for(self.chosen_days().await?) {
            // Counting can take long, and a run goes on for the old choice until then.
            self.store_choice(p.days).await?;
            return self.count_old(p.days, p.days).await;
        }
        // Nothing is chosen that deletes more than could be said.
        let keep = self.count_old(p.days, p.days).await?;
        self.store_choice(p.days).await?;
        Ok(keep)
    }

    async fn store_choice(&self, days: Option<u32>) -> Result<()> {
        let write = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO agents_keep(one,days,ran_ms) VALUES(1,?1,0) ON CONFLICT(one) DO UPDATE SET days=excluded.days,ran_ms=0",
                [days],
            )
        });
        write
            .await
            .internal("choose how long past tasks are kept")?;
        Ok(())
    }

    async fn count_old(&self, chosen: Option<u32>, asked: Option<u32>) -> Result<HistoryKeep> {
        let old = match asked {
            Some(days) => self.old_tasks(limit(days, now_ms())).await?,
            None => Old {
                go: vec![],
                stay: 0,
            },
        };
        let count = |tasks: usize| tasks.try_into().unwrap_or(u32::MAX);
        Ok(HistoryKeep {
            days: chosen,
            count: count(old.go.len()),
            skipped: count(old.stay),
        })
    }

    /// The closed tasks from before `limit_ms`. One whose work folder or branch is there stays: the
    /// app can clean those up only as long as it has the record. Whether it would is not asked,
    /// that takes several calls of Git for each task.
    async fn old_tasks(&self, limit_ms: i64) -> Result<Old> {
        let found = self.db.read(move |tx| {
            tx.prepare("SELECT body,id FROM agents_tasks WHERE state='closed' AND closed_ms<?1 ORDER BY closed_ms,id")?
                .query_map([limit_ms], |row| {
                    // One that cannot be read stays, and the others do not stay for it.
                    let Ok(task) = store::decode(row) else {
                        return Ok(None);
                    };
                    let goes = is_old(&task, limit_ms) && blocked(tx, &task, false)?.is_none();
                    Ok(goes.then_some(Left {
                        id: task.id,
                        folder: task.worktree_path,
                        branch: task.project_id.zip(task.branch),
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
        });
        let found = found.await.internal("read old past tasks")?;
        let all = found.len();
        let without_folder = tokio::task::spawn_blocking(move || {
            let mut tasks: Vec<Left> = found.into_iter().flatten().collect();
            tasks.retain(|task| {
                let folder = task.folder.as_ref();
                folder.is_none_or(|folder| is_gone(std::fs::symlink_metadata(folder)))
            });
            tasks
        });
        let without_folder = without_folder
            .await
            .internal("look for the folders of old past tasks")?;

        let mut projects: HashMap<String, Option<HashSet<String>>> = HashMap::new();
        let mut go = vec![];
        for task in without_folder {
            if let Some((project, branch)) = task.branch {
                if !projects.contains_key(&project) {
                    let branches = self.branches(&project).await;
                    projects.insert(project.clone(), branches);
                }
                let branches = projects[&project].as_ref();
                if branches.is_none_or(|refs| refs.contains(&format!("refs/heads/{branch}"))) {
                    continue;
                }
            }
            go.push(task.id);
        }
        Ok(Old {
            stay: all - go.len(),
            go,
        })
    }

    /// The branches of a project as whole refs, none if there is no such project anymore. `None`
    /// without a certain answer: Git leaves a damaged branch out and only warns.
    async fn branches(&self, project: &str) -> Option<HashSet<String>> {
        let Some(project) = self.projects.get(project).await.ok()? else {
            return Some(HashSet::new());
        };
        // Whole, because Git writes a short name in another way if a tag has it too.
        let list = ["for-each-ref", "--format=%(refname)", "refs/heads/"];
        let answer = devbox_git::run::output(Path::new(&project.path), &list).await;
        let (code, refs, warnings) = answer.ok()?;
        (code == 0 && warnings.is_empty()).then(|| refs.lines().map(String::from).collect())
    }

    /// Once a day, if the user chose how long: deletes the old tasks, with a rest after each round.
    /// What the end of the daemon cuts off is still due.
    pub(super) async fn delete_old(&self, now_ms: i64, enabled: bool) -> Result<()> {
        if !enabled {
            return Ok(());
        }
        let Some(chosen) = self.due(now_ms).await? else {
            return Ok(());
        };
        while self.delete_round(chosen, now_ms).await? == ROUND {
            tokio::time::sleep(REST).await;
        }
        Ok(())
    }

    /// The choice, if a day has passed since the last time.
    async fn due(&self, now_ms: i64) -> Result<Option<Chosen>> {
        let read = self.db.read(move |tx| {
            let Some(chosen) = Chosen::read(tx)? else {
                return Ok(None);
            };
            if (0..DAY_MS).contains(&(now_ms - chosen.ran_ms)) {
                return Ok(None);
            }
            let ahead =
                "SELECT EXISTS(SELECT 1 FROM agents_tasks WHERE state='closed' AND closed_ms>?1)";
            let closed_ahead: bool = tx.query_row(ahead, [now_ms], |row| row.get(0))?;
            Ok(Some((chosen, doubt(chosen.ran_ms, now_ms, closed_ahead))))
        });
        let read = read.await.internal("read how long past tasks are kept")?;
        let Some((chosen, doubt)) = read else {
            return Ok(None);
        };
        if let Some(why) = doubt {
            tracing::warn!(why, "old past tasks stay for another day");
            self.done_for(chosen, now_ms).await?;
            return Ok(None);
        }
        Ok(Some(chosen))
    }

    /// Deletes up to [`ROUND`] old tasks. How many went: fewer were the last of the day.
    async fn delete_round(&self, chosen: Chosen, now_ms: i64) -> Result<usize> {
        let limit_ms = limit(chosen.days, now_ms);
        let old = self.old_tasks(limit_ms).await?;
        let (mut deleted, mut failure) = (vec![], None);
        for id in old.go {
            // The user may choose anew at any time. After that nothing goes for the old choice.
            let spared = move |tx: &Transaction<'_>, task: &AgentTask| {
                Ok(if Chosen::read(tx)? != Some(chosen) {
                    Some(Spared::ChosenAnew)
                } else {
                    (!is_old(task, limit_ms)).then_some(Spared::Kept)
                })
            };
            match self.delete_unless(&id, spared).await {
                Ok(Ok(())) => deleted.push(id),
                Ok(Err(Spared::Kept)) => {}
                Ok(Err(Spared::ChosenAnew)) => break,
                // One that fails must not keep the others.
                Err(error) => failure = failure.or(Some(error)),
            }
            if deleted.len() == ROUND {
                break;
            }
        }
        self.tell_deleted(&deleted);
        if !deleted.is_empty() {
            tracing::info!(deleted = deleted.len(), "old past tasks were deleted");
        }
        if let Some(error) = failure {
            tracing::warn!(?error, "old past tasks were not deleted");
        }
        if deleted.len() < ROUND {
            self.done_for(chosen, now_ms).await?;
        }
        Ok(deleted.len())
    }

    /// Not again for a day, unless the user chose anew meanwhile.
    async fn done_for(&self, chosen: Chosen, now_ms: i64) -> Result<()> {
        let write = self.db.write(move |tx| {
            tx.execute(
                "UPDATE agents_keep SET ran_ms=?1 WHERE days=?2 AND ran_ms=?3",
                params![now_ms, chosen.days, chosen.ran_ms],
            )
        });
        write
            .await
            .internal("note the deletion of old past tasks")?;
        Ok(())
    }
}
