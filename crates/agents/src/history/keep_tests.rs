use super::delete_tests::{delete, git, project, stored};
use super::keep::doubt;
use super::test_fixture::*;
use super::*;
use crate::{
    AgentTask, AgentsError, AgentsHistoryDeletedTopic,
    chat::test_fixture::{Fixture, answer},
    create::new_id,
    service::now_ms,
    state::AgentState,
    store,
};
use devbox_core::{HubMessage, HubReceiver};
use devbox_protocol::{Fail, Topic};
use futures::FutureExt;
use nix::{sys::stat::Mode, unistd::mkfifo};
use rusqlite::OptionalExtension;
use std::{fs, path::Path, time::Duration};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

async fn keep(f: &Fixture, days: Option<u32>) -> HistoryKeep {
    soon(f.svc.history_keep(GetKeep { days }))
        .await
        .expect("count")
}

async fn choose(f: &Fixture, days: Option<u32>) -> HistoryKeep {
    let preview = keep(f, days).await;
    soon(f.svc.set_history_keep(SetKeep {
        days,
        expect: preview.days,
        count: Some(preview.count),
    }))
    .await
    .expect("choose")
}

fn kept(days: Option<u32>, count: u32, skipped: u32) -> HistoryKeep {
    HistoryKeep {
        days,
        count,
        skipped,
    }
}

async fn hourly(f: &Fixture, now_ms: i64) {
    soon(f.svc.hourly(now_ms)).await.expect("hourly");
}

/// The IDs that are still there, sorted.
async fn left(f: &Fixture) -> Vec<String> {
    let ids = f.svc.db.read(|tx| {
        tx.prepare("SELECT id FROM agents_tasks ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()
    });
    ids.await.expect("tasks")
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|id| (*id).clone()).collect();
    ids.sort();
    ids
}

/// A closed task that nothing is left of but its record.
fn old(closed_ms: i64) -> AgentTask {
    let mut task = terminal(&new_id(), "옛 일", closed_ms);
    task.location = TaskLocation::Directory;
    task.project_id = None;
    task.worktree_path = None;
    task.branch = None;
    task
}

/// One that had a work folder and a branch of the project.
fn worktree(closed_ms: i64, project: &str, branch: &str, folder: &Path) -> AgentTask {
    let mut task = terminal(&new_id(), "옛 일", closed_ms);
    task.project_id = Some(project.into());
    task.branch = Some(branch.into());
    task.worktree_path = Some(folder.to_string_lossy().into_owned());
    task
}

async fn told(told: &mut HubReceiver) -> Vec<String> {
    let Some(HubMessage::Event { payload, .. }) = soon(told.recv()).await else {
        panic!("no event");
    };
    let deleted: DeletedIds = serde_json::from_str(&payload).expect("deleted IDs");
    deleted.ids
}

#[tokio::test]
async fn only_old_closed_tasks_go() {
    let f = service().await;
    let now = now_ms();
    let (here, repo) = project(&f, "project").await;
    let gone = f.svc.paths.home.join("gone");
    let work = f.svc.paths.home.join("work");
    fs::create_dir(&work).expect("work folder");
    fs::write(work.join("file"), "사용자의 것").expect("file");

    let mut talk = old(now - 91 * DAY);
    talk.mode = AgentMode::Chat;
    let conversation = talk.id.clone();
    put(&f.svc.db, talk, Some(vec![user("부탁"), answer("답")])).await;
    let cleaned = worktree(now - 92 * DAY, &here, "agent/cleaned", &gone);
    let cleaned = stored(&f, cleaned).await;
    let resting = new_id();
    f.chat(&resting, AgentState::Idle).await;
    let young = stored(&f, old(now - 89 * DAY)).await;
    let with_folder = worktree(now - 91 * DAY, &here, "agent/cleaned", &work);
    let with_folder = stored(&f, with_folder).await;
    git(&repo, &["branch", "agent/left"]);
    let with_branch = worktree(now - 91 * DAY, &here, "agent/left", &gone);
    let with_branch = stored(&f, with_branch).await;
    let stay = sorted(&[&resting, &young, &with_folder, &with_branch]);

    // Asking and choosing delete nothing, and without a choice nothing is deleted.
    assert_eq!(keep(&f, None).await, kept(None, 0, 0));
    assert_eq!(keep(&f, Some(90)).await, kept(None, 2, 2));
    hourly(&f, now).await;
    assert_eq!(choose(&f, Some(90)).await, kept(Some(90), 2, 2));
    assert_eq!(left(&f).await.len(), 6);

    let mut windows = f.svc.hub.subscribe(AgentsHistoryDeletedTopic::NAME);
    hourly(&f, now).await;
    // The first closed first.
    assert_eq!(told(&mut windows).await, [cleaned, conversation]);
    assert_eq!(left(&f).await, stay);
    assert_eq!(keep(&f, None).await, kept(Some(90), 0, 2));
    assert!(
        work.join("file").is_file(),
        "a work folder is never deleted"
    );

    // A tag changes how Git writes the name of the branch.
    git(&repo, &["tag", "agent/left"]);
    let (broken, away) = project(&f, "broken").await;
    fs::remove_dir_all(away.join(".git")).expect("owned repository");
    let unknown = worktree(now - 91 * DAY, &broken, "agent/unknown", &gone);
    let unknown = stored(&f, unknown).await;
    // Below a file, so that looking for it fails.
    let hidden = worktree(now - 91 * DAY, &here, "agent/cleaned", &work.join("file/x"));
    let hidden = stored(&f, hidden).await;
    let unreadable = stored(&f, old(now - 91 * DAY)).await;
    let id = unreadable.clone();
    let write = f
        .svc
        .db
        .write(move |tx| tx.execute("UPDATE agents_tasks SET body='{' WHERE id=?1", [id]));
    write.await.expect("break");
    let removed = worktree(now - 91 * DAY, "removed", "agent/left", &gone);
    let removed = stored(&f, removed).await;
    assert_eq!(keep(&f, None).await, kept(Some(90), 1, 5));
    hourly(&f, now + DAY).await;
    assert_eq!(told(&mut windows).await, [removed]);
    let stay = [&resting, &young, &with_folder, &with_branch];
    let unknown = [&unknown, &hidden, &unreadable];
    assert_eq!(left(&f).await, sorted(&[&stay[..], &unknown[..]].concat()));

    // Another choice: it is not a day since the last time, but nothing was done for this one.
    assert_eq!(choose(&f, Some(30)).await, kept(Some(30), 1, 5));
    hourly(&f, now + DAY + HOUR).await;
    assert_eq!(told(&mut windows).await, [young]);
}

#[tokio::test]
async fn copied_settings_delete_nothing() {
    let first = Fixture::new();
    let settings = first.svc.paths.config_dir.join("config.toml");
    fs::write(&settings, "[agents]\n").expect("settings");
    choose(&first, Some(30)).await;
    let now = now_ms();
    stored(&first, old(now - 200 * DAY)).await;
    hourly(&first, now).await;
    assert_eq!(left(&first).await.len(), 0);

    let copy = Fixture::new();
    assert_ne!(copy.svc.paths.instance, first.svc.paths.instance);
    let copied = copy.svc.paths.config_dir.join("config.toml");
    fs::copy(&settings, &copied).expect("copy");
    stored(&copy, old(now - 200 * DAY)).await;
    assert_eq!(keep(&copy, None).await, kept(None, 0, 0));
    for later in [0, HOUR, DAY, 2 * DAY] {
        hourly(&copy, now + later).await;
    }
    assert_eq!(left(&copy).await.len(), 1);
}

#[tokio::test]
async fn the_daily_run_goes_on_after_200() {
    let f = Fixture::new();
    let now = now_ms();
    let write = f.svc.db.write(move |tx| {
        for n in 0..450 {
            store::put(tx, &old(now - 100 * DAY + n))?;
        }
        Ok(())
    });
    write.await.expect("tasks");
    assert_eq!(choose(&f, Some(90)).await.count, 450);
    let mut windows = f.svc.hub.subscribe(AgentsHistoryDeletedTopic::NAME);
    let svc = f.svc.clone();
    let run = tokio::spawn(async move { svc.hourly(now).await });
    for (deleted, there) in [(200, 250), (200, 50), (50, 0)] {
        assert_eq!(told(&mut windows).await.len(), deleted);
        assert_eq!(left(&f).await.len(), there);
        // It rests for a minute.
        pass(Duration::from_secs(50)).await;
        assert!(windows.recv().now_or_never().is_none());
        pass(Duration::from_secs(15)).await;
    }
    soon(run).await.expect("run").expect("hourly");

    let next = stored(&f, old(now - 100 * DAY)).await;
    for early in [HOUR, DAY - 1] {
        hourly(&f, now + early).await;
    }
    // The clock was set back by a day: nothing goes on that day.
    hourly(&f, now - DAY).await;
    hourly(&f, now - HOUR).await;
    // The version that does not do this by itself.
    let off = f.svc.delete_old(now + DAY, false).await;
    off.expect("nothing to do");
    assert_eq!(left(&f).await, std::slice::from_ref(&next));
    assert_eq!(delete(&f, &[&next]).await.deleted, [next]);

    stored(&f, old(now - 100 * DAY)).await;
    hourly(&f, now).await;
    assert_eq!(left(&f).await.len(), 0);
}

/// The clock was set back after a task was closed.
#[tokio::test]
async fn a_task_closed_in_time_to_come_stops_the_day() {
    let f = Fixture::new();
    let now = now_ms();
    choose(&f, Some(30)).await;
    stored(&f, old(now - 100 * DAY)).await;
    let later = stored(&f, old(now + HOUR)).await;
    hourly(&f, now).await;
    hourly(&f, now + 2 * HOUR).await;
    assert_eq!(left(&f).await.len(), 2);
    hourly(&f, now + DAY).await;
    assert_eq!(left(&f).await, [later]);
}

/// It stops the first run only. The user would wait for a year.
#[tokio::test]
async fn a_closing_time_a_year_ahead_costs_one_day() {
    let f = Fixture::new();
    let now = now_ms();
    choose(&f, Some(30)).await;
    let later = stored(&f, old(now + 365 * DAY)).await;
    for day in [1, 2] {
        stored(&f, old(now - 100 * DAY)).await;
        if day == 1 {
            hourly(&f, now).await;
            assert_eq!(left(&f).await.len(), 2);
        }
        hourly(&f, now + day * DAY).await;
        assert_eq!(left(&f).await, std::slice::from_ref(&later), "day {day}");
    }
}

/// At one look the date is a year ahead, and it is corrected before the next one.
#[tokio::test]
async fn a_date_a_year_ahead_loses_nothing() {
    let f = Fixture::new();
    let now = now_ms();
    choose(&f, Some(30)).await;
    hourly(&f, now).await;
    let young = stored(&f, old(now - DAY)).await;
    let nearly = stored(&f, old(now - 29 * DAY)).await;
    for later in [365 * DAY, 365 * DAY + HOUR, DAY, DAY + HOUR] {
        hourly(&f, now + later).await;
        assert_eq!(left(&f).await, sorted(&[&young, &nearly]), "{later}");
    }
    // A day after the correction it is as before.
    hourly(&f, now + 2 * DAY).await;
    assert_eq!(left(&f).await, [young]);
}

/// Three hours, and not a day: a PC that runs for an evening now and then would never get to it.
#[tokio::test]
async fn after_a_holiday_it_goes_on_three_hours_later() {
    let f = Fixture::new();
    let now = now_ms();
    choose(&f, Some(30)).await;
    hourly(&f, now).await;
    // A week is not long.
    stored(&f, old(now - 100 * DAY)).await;
    hourly(&f, now + 7 * DAY).await;
    assert_eq!(left(&f).await.len(), 0);
    for evening in [21, 42, 63] {
        stored(&f, old(now - 100 * DAY)).await;
        let on = now + evening * DAY;
        for (time, there) in [(0, 1), (HOUR, 1), (3 * HOUR - 1, 1), (3 * HOUR, 0)] {
            hourly(&f, on + time).await;
            assert_eq!(left(&f).await.len(), there, "{evening} {time}");
        }
    }
}

/// It was closed today, and the clock said another day.
#[tokio::test]
async fn a_task_closed_while_the_clock_was_behind_stays() {
    let f = Fixture::new();
    let now = now_ms();
    let mut task = old(now - 100 * DAY);
    task.created_ms = now - HOUR;
    let task = stored(&f, task).await;
    assert_eq!(choose(&f, Some(30)).await, kept(Some(30), 0, 1));
    hourly(&f, now).await;
    assert_eq!(left(&f).await, [task]);
}

#[test]
fn the_log_says_which_time_is_in_doubt() {
    let now = 100 * DAY;
    let ahead = Some(("the last time lies ahead", DAY));
    let closing = Some(("a stored time lies ahead", DAY));
    let long = Some(("the last time is long ago", 3 * HOUR));
    for (ran, closed_ahead, why) in [
        (now + 1, false, ahead),
        (now + 1, true, ahead),
        (0, true, closing),
        (-2, true, closing),
        (now - 8 * DAY, true, long),
        (now - 8 * DAY, false, long),
        (now - DAY, true, None),
        (now - DAY, false, None),
        (0, false, None),
        (-2, false, None),
    ] {
        assert_eq!(doubt(ran, now, closed_ahead), why, "{ran} {closed_ahead}");
    }
}

/// Git leaves it out of its list and only warns.
#[tokio::test]
async fn a_damaged_branch_is_not_gone() {
    let f = Fixture::new();
    let now = now_ms();
    let (here, repo) = project(&f, "project").await;
    let gone = f.svc.paths.home.join("gone");
    git(&repo, &["branch", "agent/damaged"]);
    let file = repo.join(".git/refs/heads/agent/damaged");
    let commit = fs::read(&file).expect("branch");
    fs::write(&file, "").expect("damage");
    let mut tasks = vec![];
    for branch in ["agent/damaged", "agent/cleaned"] {
        let task = worktree(now - 91 * DAY, &here, branch, &gone);
        tasks.push(stored(&f, task).await);
    }
    // What the list lacks is not known, so it says nothing of the other one either.
    assert_eq!(choose(&f, Some(90)).await, kept(Some(90), 0, 2));
    hourly(&f, now).await;
    assert_eq!(left(&f).await.len(), 2);
    fs::write(&file, commit).expect("repair");
    assert_eq!(keep(&f, None).await, kept(Some(90), 1, 1));
    hourly(&f, now + DAY).await;
    assert_eq!(left(&f).await, [tasks.remove(0)]);
}

/// Counting can take long, and until the choice is stored a run goes on for the old one.
#[tokio::test]
async fn a_longer_time_is_stored_before_it_is_counted() {
    let f = Fixture::new();
    choose(&f, Some(90)).await;
    let write = async |sql: &'static str| {
        let written = f.svc.db.write(move |tx| tx.execute_batch(sql));
        written.await.expect("sql");
    };
    for (days, stored) in [(30, 90), (180, 180), (90, 180)] {
        let expect = keep(&f, None).await.days;
        write("ALTER TABLE agents_tasks RENAME TO away").await;
        let days = Some(days);
        let answer = f
            .svc
            .set_history_keep(SetKeep {
                days,
                expect,
                count: Some(0),
            })
            .await;
        assert!(answer.is_err(), "it cannot be counted: {answer:?}");
        write("ALTER TABLE away RENAME TO agents_tasks").await;
        assert_eq!(keep(&f, None).await.days, Some(stored), "{days:?}");
    }
}

/// The days as they are stored, and when it was done for them.
async fn row(f: &Fixture) -> Option<(Option<i64>, i64)> {
    let read = f.svc.db.read(|tx| {
        tx.query_row("SELECT days,ran_ms FROM agents_keep", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()
    });
    read.await.expect("choice")
}

/// The user chooses 30 days, Git is slow to say which branches there are, and the user, or another
/// window, chooses something else meanwhile.
#[tokio::test]
async fn the_choice_that_came_last_stays() {
    // What was chosen before the 30 days, one after the other, and what is chosen after them.
    let chosen: [(&[Option<u32>], Option<u32>); 6] = [
        (&[Some(90)], Some(180)),
        (&[Some(90)], None),
        // These are what is stored already.
        (&[Some(90)], Some(90)),
        (&[], None),
        (&[None], None),
        (&[Some(90), None], None),
    ];
    for (before, last) in chosen {
        let f = Fixture::new();
        let now = now_ms();
        let (here, repo) = project(&f, "project").await;
        let gone = f.svc.paths.home.join("gone");
        let task = worktree(now - 40 * DAY, &here, "agent/cleaned", &gone);
        stored(&f, task).await;
        for days in before {
            choose(&f, *days).await;
        }
        let was = row(&f).await;

        // Git waits until somebody writes to it.
        let refs = repo.join(".git/packed-refs");
        mkfifo(&refs, Mode::S_IRUSR | Mode::S_IWUSR).expect("owned FIFO");
        let expect = before.last().copied().flatten();
        let set = |days| {
            let svc = f.svc.clone();
            tokio::spawn(async move {
                svc.set_history_keep(SetKeep {
                    days,
                    expect,
                    count: Some(1),
                })
                .await
            })
        };
        let first = set(Some(30));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(row(&f).await, was, "it is still counting");
        let second = set(last);
        soon(async {
            while row(&f).await == was {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        let open = fs::OpenOptions::new().read(true).write(true).open(&refs);
        let _open = open.expect("owned FIFO");

        let said = format!("{before:?} {last:?}");
        let answer = soon(second).await.expect("run").expect("choose");
        assert_eq!(answer, kept(last, 0, 0), "{said}");
        let stale = soon(first).await.expect("run");
        assert!(
            matches!(stale, Err(Fail::Domain(AgentsError::StateChanged { .. }))),
            "{said}: {stale:?}"
        );
        assert_eq!(keep(&f, None).await.days, last, "{said}");
        hourly(&f, now).await;
        assert_eq!(left(&f).await.len(), 1, "{said}");
    }
}

/// The run has found its tasks and waits for another action when the user chooses anew.
#[tokio::test]
async fn a_new_choice_ends_the_run() {
    for (days, there) in [(None, 2), (Some(180), 1)] {
        let f = Fixture::new();
        let now = now_ms();
        choose(&f, Some(30)).await;
        stored(&f, old(now - 100 * DAY)).await;
        stored(&f, old(now - 200 * DAY)).await;
        let action = f.svc.actions.lock().await;
        let svc = f.svc.clone();
        let run = tokio::spawn(async move { svc.hourly(now).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        choose(&f, days).await;
        drop(action);
        soon(run).await.expect("run").expect("hourly");
        assert_eq!(left(&f).await.len(), 2, "{days:?}");
        // The new one counts from the next hour on.
        hourly(&f, now + HOUR).await;
        assert_eq!(left(&f).await.len(), there, "{days:?}");
    }
}

#[tokio::test]
async fn only_what_is_offered_can_be_chosen() {
    let f = Fixture::new();
    let now = now_ms();
    stored(&f, old(now - 100 * DAY)).await;
    choose(&f, Some(180)).await;
    for days in [0, 1, 31, u32::MAX] {
        let days = Some(days);
        for refused in [
            f.svc.history_keep(GetKeep { days }).await,
            f.svc
                .set_history_keep(SetKeep {
                    days,
                    expect: Some(180),
                    count: Some(0),
                })
                .await,
        ] {
            assert!(matches!(
                refused,
                Err(Fail::Domain(AgentsError::InvalidInput))
            ));
        }
    }
    assert_eq!(keep(&f, None).await, kept(Some(180), 0, 0));
    // Days that this version does not know are no choice.
    for days in [-1, 0, 1, 365] {
        let write = f
            .svc
            .db
            .write(move |tx| tx.execute("UPDATE agents_keep SET days=?1,ran_ms=0", [days]));
        write.await.expect("write");
        assert_eq!(keep(&f, None).await, kept(None, 0, 0));
        hourly(&f, now).await;
    }
    assert_eq!(left(&f).await.len(), 1);
}

#[path = "retention_tests.rs"]
mod regressions;
