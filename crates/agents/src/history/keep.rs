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
pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;
pub(crate) const DAY_MS: i64 = 24 * HOUR_MS;
/// A longer time since the last deletion can be a clock that is ahead.
const LONG_MS: i64 = 7 * DAY_MS;
/// How long the old tasks stay then. A PC that is seldom on is not on for a day.
const SHORT_MS: i64 = 3 * HOUR_MS;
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
    // The choice shown in this window. An explicit null means manual deletion.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub expect: Option<u32>,
    // How many deletions the window confirmed. Required for a shorter time.
    #[serde(default)]
    #[ts(optional)]
    pub count: Option<u32>,
}

/// The row of `agents_keep` as it is: the days, and when the daily deletion was last done for
/// them, or 0 and less when it was not. `None` before the first choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stored(Option<(Option<i64>, i64, i64)>);

impl Stored {
    fn read(tx: &Transaction<'_>) -> rusqlite::Result<Self> {
        tx.query_row("SELECT days,ran_ms,chosen_ms FROM agents_keep", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()
        .map(Self)
    }

    /// Days that this version does not offer are no choice: nothing is deleted for them.
    fn chosen(self) -> Option<Chosen> {
        let (stored, ran_ms, chosen_ms) = self.0?;
        let days = DAYS
            .into_iter()
            .find(|days| stored == Some((*days).into()))?;
        Some(Chosen {
            days,
            ran_ms,
            chosen_ms,
        })
    }
}

/// The user's choice and when the daily deletion was last done for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chosen {
    days: u32,
    ran_ms: i64,
    chosen_ms: i64,
}

impl Chosen {
    fn read(tx: &Transaction<'_>) -> rusqlite::Result<Option<Self>> {
        Stored::read(tx).map(Stored::chosen)
    }

    /// Each choice gets a `ran_ms` below the one before it, so that the same days chosen again
    /// are told from the choice of before.
    fn store(tx: &Transaction<'_>, days: Option<u32>) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT INTO agents_keep(one,days,ran_ms,chosen_ms) VALUES(1,?1,0,?2) ON CONFLICT(one) DO UPDATE SET days=excluded.days,ran_ms=min(ran_ms,0)-1,chosen_ms=excluded.chosen_ms",
            params![days,now_ms()],
        )?;
        Ok(())
    }
}

/// Tasks that were closed before this time are old.
fn limit(days: u32, now_ms: i64) -> i64 {
    now_ms.saturating_sub(i64::from(days) * DAY_MS)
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
    was_chat: bool,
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

/// Why the clock may be wrong, and how long what is old stays for that although it is time. For
/// what is done once a day, last at `ran_ms`: old past tasks and unused images. If the clock is
/// ahead and is corrected within that time, `ran_ms` lies ahead at the next look and nothing went.
///
/// A stored time that lies ahead, such as when a task was closed, stops only the first deletion: it
/// would do so every day until then, and it never counts as old itself.
pub(crate) fn doubt(ran_ms: i64, now_ms: i64, ahead: bool) -> Option<(&'static str, i64)> {
    if ran_ms > now_ms {
        Some(("the last time lies ahead", DAY_MS))
    } else if ran_ms <= 0 {
        ahead.then_some(("a stored time lies ahead", DAY_MS))
    } else {
        (now_ms - ran_ms > LONG_MS).then_some(("the last time is long ago", SHORT_MS))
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
        let days = self.stored_choice().await?.chosen().map(|now| now.days);
        self.count_old(days, p.days.or(days)).await
    }

    async fn stored_choice(&self) -> Result<Stored> {
        let stored = self.db.read(Stored::read).await;
        stored.internal("read how long past tasks are kept")
    }

    /// Deletes nothing yet: the next hour does, for the new choice. The answer tells the choice
    /// that is stored then.
    pub async fn set_history_keep(&self, p: SetKeep) -> Result<HistoryKeep> {
        let SetKeep {
            days,
            expect,
            count,
        } = p;
        offered(days)?;
        let before = self.stored_choice().await?;
        let shorter = days.unwrap_or(u32::MAX) < expect.unwrap_or(u32::MAX);
        // Count before shortening. Store an extension first so the old rule stops immediately.
        let preview = if shorter && before.chosen().map(|choice| choice.days) == expect {
            let confirmed = count.ok_or(AgentsError::InvalidInput)?;
            let now = self.count_old(expect, days).await?;
            Some((now, confirmed))
        } else {
            None
        };
        let write = self.db.write_checked(move |tx| {
            let current = Stored::read(tx)?;
            // Also catch a choice of the same number of days while Git was counting.
            if current != before || current.chosen().map(|choice| choice.days) != expect {
                return Ok(Err(None));
            }
            if let Some((now, confirmed)) = &preview
                && now.count > *confirmed
            {
                return Ok(Err(Some(now.clone())));
            }
            Chosen::store(tx, days)?;
            Ok(Ok(preview.map(|(now, _)| HistoryKeep { days, ..now })))
        });
        match write
            .await
            .internal("choose how long past tasks are kept")?
        {
            Ok((Some(chosen), _)) => Ok(chosen),
            Ok((None, _)) => self.count_old(days, days).await,
            Err(Some(again)) => Ok(again),
            // The shared state_changed error has no Git comparison for this choice.
            Err(None) => Err(AgentsError::StateChanged {
                head: String::new(),
                base: String::new(),
                unmerged: 0,
            }
            .into()),
        }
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
                    let goes = (task.branch.is_none() || task.project_id.is_some()) &&
                        is_old(&task, limit_ms) && blocked(tx, &task, false, false, false)?.is_none();
                    Ok(goes.then_some(Left {
                        was_chat: task.was_chat,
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
            // Do not hold every moved task's prompt in memory during a sweep.
            if task.was_chat {
                let Ok(terminal) = self.get(&task.id).await else {
                    continue;
                };
                if self.terminal_runs(&terminal).await {
                    continue;
                }
            }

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
    pub(crate) async fn branches(&self, project: &str) -> Option<HashSet<String>> {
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
            if (0..DAY_MS).contains(&now_ms.saturating_sub(chosen.ran_ms)) {
                return Ok(None);
            }
            let ahead =
                "SELECT EXISTS(SELECT 1 FROM agents_tasks WHERE state='closed' AND closed_ms>?1)";
            let closed_ahead: bool = tx.query_row(ahead, [now_ms], |row| row.get(0))?;
            let wait = doubt(chosen.ran_ms, now_ms, closed_ahead).or_else(|| {
                // A choice is due immediately. Its timestamp is still a clock reference
                // until we have a first run. A correction backwards cannot add age.
                (chosen.ran_ms <= 0 && now_ms.saturating_sub(chosen.chosen_ms) > LONG_MS)
                    .then_some(("the choice is long ago", SHORT_MS))
            });
            Ok(Some((chosen, wait)))
        });
        let read = read.await.internal("read how long past tasks are kept")?;
        let Some((chosen, doubt)) = read else {
            return Ok(None);
        };
        if let Some((why, wait_ms)) = doubt {
            tracing::warn!(
                why,
                hours = wait_ms / HOUR_MS,
                "old past tasks stay for now"
            );
            // A time after which it is due again when the wait is over.
            self.done_for(chosen, now_ms.saturating_sub(DAY_MS - wait_ms))
                .await?;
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
            match self
                .delete_unless(&id, super::delete::Deletion::Daily, spared)
                .await
            {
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

    /// Notes that it was done at `ran_ms`: it is due again a day after that. Not if the user chose
    /// anew meanwhile.
    async fn done_for(&self, chosen: Chosen, ran_ms: i64) -> Result<()> {
        let write = self.db.write(move |tx| {
            tx.execute(
                "UPDATE agents_keep SET ran_ms=?1 WHERE days=?2 AND ran_ms=?3 AND chosen_ms=?4",
                params![ran_ms, chosen.days, chosen.ran_ms, chosen.chosen_ms],
            )
        });
        write
            .await
            .internal("note the deletion of old past tasks")?;
        Ok(())
    }
}
