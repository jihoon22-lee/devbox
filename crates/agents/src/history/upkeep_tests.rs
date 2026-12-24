use super::delete_tests::{delete, folder, seed, stored};
use super::test_fixture::*;
use super::*;
use crate::{
    antigravity::{hooks_dir, write_hooks_dir},
    chat::test_fixture::Fixture,
    create::new_id,
    service::now_ms,
};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const HOUR: i64 = 3_600_000;

/// The daemon started again on the same databases.
fn again(f: &Fixture) -> Arc<AgentsService> {
    let svc = Arc::new(AgentsService::new(
        f.svc.db.clone(),
        f.svc.hub.clone(),
        f.svc.paths.clone(),
        f.svc.projects.clone(),
        f.svc.terminal.clone(),
        vec![],
        crate::AgentRuntime {
            devbox_bin: "/owned/devbox".into(),
            use_scope: false,
            cleanup_after_close: false,
            shell: f.svc.shell.clone(),
            lookups: Arc::new(crate::command_path::LookupCache::stopped()),
            conversations: Default::default(),
        },
    ));
    let index = IndexDb::open(&f.svc.paths.index_db_path).expect("index");
    svc.start_history(index).expect("start");
    svc
}

/// Whether tidying is due and when it was last done, and how many blocks of the search table hold
/// the end of the word "zqxjkvword".
async fn upkeep(f: &Fixture) -> (Vec<(i64, i64)>, i64) {
    let index = &f.svc.history.get().expect("index").db;
    let read = index.read(|tx| {
        let rows = tx
            .prepare("SELECT due,ran_ms FROM history_upkeep")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let blocks = tx.query_row(
            "SELECT count(*) FROM history_fts_data WHERE instr(block,CAST('qxjkvword' AS BLOB))>0",
            [],
            |row| row.get(0),
        )?;
        Ok((rows, blocks))
    });
    read.await.expect("upkeep")
}

#[tokio::test]
async fn the_index_is_tidied_once_a_day() {
    let f = service().await;
    let work = Path::new("/owned/work");
    let mut ids = vec![];
    for title in ["하나", "둘", "셋", "넷"] {
        ids.push(seed(&f, title, work, "zqxjkvword").await);
    }
    let now = now_ms();
    f.svc.hourly(now).await.expect("nothing was deleted");
    assert_eq!(upkeep(&f).await.0, []);

    delete(&f, &[&ids[0], &ids[1]]).await;
    assert_eq!(upkeep(&f).await.0, [(1, 0)]);
    f.svc.hourly(now).await.expect("tidied");
    f.svc.hourly(now + HOUR).await.expect("not again");
    assert_eq!(upkeep(&f).await.0, [(0, now)]);
    let page = f.svc.history(words("zqxjkvword")).await.expect("history");
    assert_eq!(page.items.len(), 2);

    delete(&f, &[&ids[2], &ids[3]]).await;
    let (_, blocks) = upkeep(&f).await;
    assert!(
        blocks > 0,
        "a deleted word stays in the table until it is tidied"
    );
    f.svc.hourly(now + 24 * HOUR - 1).await.expect("too early");
    assert_eq!(upkeep(&f).await, (vec![(1, now)], blocks));
    // The daemon ended before it was done.
    let next = again(&f);
    next.hourly(now + 24 * HOUR).await.expect("tidied");
    assert_eq!(upkeep(&f).await, (vec![(0, now + 24 * HOUR)], 0));

    // The clock was set back: that does not keep the words for longer.
    let last = seed(&f, "다섯", work, "zqxjkvword").await;
    delete(&f, &[&last]).await;
    f.svc.hourly(now).await.expect("tidied");
    assert_eq!(upkeep(&f).await, (vec![(0, now)], 0));
}

#[tokio::test]
async fn only_folders_of_deleted_tasks_go_at_a_start() {
    let f = service().await;
    let work = Path::new("/owned/work");
    let mut gone = vec![];
    for title in ["하나", "둘"] {
        gone.push(seed(&f, title, work, "답").await);
    }
    let kept = seed(&f, "셋", work, "답").await;
    delete(&f, &[&gone[0], &gone[1]]).await;
    // As if the daemon had ended right after the write. One folder became a link meanwhile.
    let outside = f.svc.paths.home.join("outside");
    fs::create_dir(&outside).expect("folder");
    fs::write(outside.join("file"), "사용자의 것").expect("file");
    fs::create_dir(folder(&f, &gone[0])).expect("folder");
    symlink(&outside, folder(&f, &gone[1])).expect("link");
    let unknown = folder(&f, &new_id());
    fs::create_dir(&unknown).expect("folder");
    // A row that no version of Devbox writes: it leads to the user's folder.
    let agents = f.svc.paths.data_dir.join("agents");
    let up = agents.strip_prefix(&f.svc.paths.home).expect("below home");
    let row = format!("{}outside", "../".repeat(up.components().count()));
    assert!(agents.join(&row).join("file").is_file());
    f.svc
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO agents_deleted(id,deleted_ms) VALUES(?1,1)",
                [row],
            )
        })
        .await
        .expect("row");

    f.svc.finish_deletions(None).await;
    for id in &gone {
        assert!(folder(&f, id).symlink_metadata().is_err(), "it is gone");
    }
    assert!(outside.join("file").is_file(), "no link is followed");
    assert!(folder(&f, &kept).join("run.sh").is_file());
    assert!(unknown.is_dir(), "no record says that this one may go");

    // The folder of all of them leads out of the data folder.
    let moved = f.svc.paths.home.join("moved");
    fs::rename(&agents, &moved).expect("move");
    symlink(&moved, &agents).expect("link");
    fs::create_dir(moved.join(&gone[0])).expect("folder");
    f.svc.finish_deletions(None).await;
    assert!(moved.join(&gone[0]).is_dir());
}

/// Antigravity's hooks folder stands beside the task's work folder and names the task.
#[tokio::test]
async fn the_hooks_folder_goes_when_the_work_folder_is_gone() {
    let f = service().await;
    let trees = f.svc.paths.home.join("trees");
    let real = f.svc.paths.home.join("real");
    fs::create_dir_all(trees.join("there")).expect("work folder");
    fs::write(trees.join("there").join("file"), "사용자의 것").expect("file");
    fs::create_dir(&real).expect("folder");
    symlink(&real, trees.join("link")).expect("link");
    let hooks = |work: &Path| hooks_dir(work.to_str().expect("UTF-8"));
    let write = |work: &Path, id: &str| {
        write_hooks_dir(&hooks(work), "/owned/devbox", id, true).expect("hooks folder");
    };
    let mut ids = vec![];
    for work in ["gone", "there", "link/linked"] {
        let mut task = terminal(&new_id(), "owned", now_ms());
        let work = trees.join(work).to_string_lossy().into_owned();
        task.worktree_path = Some(work.clone());
        task.workdir = work;
        ids.push(stored(&f, task).await);
    }
    let (gone, there, linked): (PathBuf, PathBuf, PathBuf) =
        (trees.join("gone"), trees.join("there"), real.join("linked"));
    write(&gone, &ids[0]);
    write(&there, &ids[1]);
    write(&linked, &ids[2]);
    let mine = trees.join("gone.agy-hooks-mine");
    fs::create_dir(&mine).expect("folder");

    let answer = delete(&f, &[&ids[0], &ids[1], &ids[2]]).await;
    assert_eq!(answer.deleted, ids);
    assert!(!hooks(&gone).exists());
    assert!(mine.is_dir());
    assert!(there.join("file").is_file());
    assert!(hooks(&there).join(".agents/hooks.json").is_file());
    assert!(hooks(&linked).is_dir(), "no link is followed");

    // The daemon ended right after the write, and the user removed the other work folder.
    write(&gone, &ids[0]);
    fs::remove_dir_all(&there).expect("owned folder");
    f.svc.finish_deletions(None).await;
    assert!(!hooks(&gone).exists() && !hooks(&there).exists());
    assert!(mine.is_dir() && hooks(&linked).is_dir());
}

/// Lets `time` pass on the clock of the service, and a little on the real one.
async fn pass(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(20)).await;
}

#[tokio::test]
async fn the_daemon_does_it_by_itself_after_five_minutes() {
    let f = service().await;
    let id = seed(&f, "하나", Path::new("/owned/work"), "zqxjkvword").await;
    delete(&f, &[&id]).await;
    // What the daemon before left, which goes at once.
    let left = folder(&f, &id);
    fs::create_dir(&left).expect("folder");
    f.svc.start_upkeep();
    soon(async {
        while left.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    pass(Duration::from_secs(4 * 60)).await;
    assert_eq!(upkeep(&f).await.0, [(1, 0)]);
    let mut passed = 0;
    while upkeep(&f).await.0[0].0 == 1 {
        assert!(passed < 60, "nobody does it");
        passed += 1;
        pass(Duration::from_secs(30)).await;
    }
    // It ends with the daemon and does not hold it up.
    soon(f.svc.shutdown()).await;
}
