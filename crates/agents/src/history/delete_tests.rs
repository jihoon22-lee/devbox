mod delegated;

use super::test_fixture::*;
use super::*;
use crate::{
    AgentTask, AgentsError, AgentsHistoryDeletedTopic, GetTimeline, ListAgents, StartAgentTask,
    StartTarget,
    chat::{
        model::{ChatProcess, ChatSummary},
        test_fixture::{Fixture, answer},
    },
    create::new_id,
    reserve::NewTask,
    service::now_ms,
    start_task::{Start, content_hash},
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_core::HubMessage;
use devbox_protocol::{Fail, Topic};
use rusqlite::{Transaction, types::ValueRef};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    time::Duration,
};

/// The rows with `needle` in any column of any table there is, with the name of the table. What
/// FTS keeps for itself is left out.
fn rows_with(tx: &Transaction<'_>, needle: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let tables: Vec<String> = tx
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'history\\_fts\\_%' ESCAPE '\\' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = vec![];
    for table in tables {
        let mut statement = tx.prepare(&format!("SELECT * FROM \"{table}\""))?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let mut texts = vec![];
            for column in 0..columns {
                texts.push(match row.get_ref(column)? {
                    ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
                        String::from_utf8_lossy(bytes).into_owned()
                    }
                    other => format!("{other:?}"),
                });
            }
            if texts.iter().any(|text| text.contains(needle)) {
                found.push((table.clone(), texts.join("|")));
            }
        }
    }
    Ok(found)
}

/// The same in both databases.
async fn everywhere(f: &Fixture, needle: &str) -> Vec<(String, String)> {
    let index = &f.svc.history.get().expect("index").db;
    let (here, there) = (needle.to_owned(), needle.to_owned());
    let mut found = f
        .svc
        .db
        .read(move |tx| rows_with(tx, &here))
        .await
        .expect("scan");
    found.extend(
        index
            .read(move |tx| rows_with(tx, &there))
            .await
            .expect("scan"),
    );
    found
}

fn tables(rows: &[(String, String)]) -> Vec<&str> {
    let mut names: Vec<&str> = rows.iter().map(|(table, _)| table.as_str()).collect();
    names.dedup();
    names
}

pub(super) fn folder(f: &Fixture, id: &str) -> PathBuf {
    f.svc.paths.data_dir.join("agents").join(id)
}

/// A closed conversation that every table and the data folder have something of.
pub(super) async fn seed(f: &Fixture, title: &str, workdir: &Path, text: &str) -> String {
    let mut task = closed(&new_id(), title, now_ms());
    let id = task.id.clone();
    task.location = TaskLocation::Directory;
    task.worktree_path = None;
    task.branch = None;
    task.workdir = workdir.to_string_lossy().into_owned();
    put(&f.svc.db, task, Some(vec![user("찾아 줘"), answer(text)])).await;
    let (row, image) = (id.clone(), format!("i{id}"));
    f.svc
        .db
        .write(move |tx| {
            store::put_binding(tx, &row, &Binding::new(0))?;
            store::set_request(tx, &row, &format!("r{row}"), "hash")?;
            tx.execute("INSERT INTO agents_closed_reviews(id,body) VALUES(?1,'{}')", [&row])?;
            tx.execute(
                "INSERT INTO agents_instructions(id,chat,place,state,version,hash,body) VALUES(?1,?2,1,'done',1,'h','{}')",
                [format!("n{row}"), row.clone()],
            )?;
            tx.execute(
                "INSERT INTO agents_images(id,chat,name,size,sha256,at_ms) VALUES(?1,?2,'그림.png',3,'s',1)",
                [&image, &row],
            )
        })
        .await
        .expect("seed");
    let own = folder(f, &id);
    fs::create_dir_all(own.join("images")).expect("folder");
    fs::write(own.join("run.sh"), title).expect("script");
    fs::write(own.join("images").join("one.png"), text).expect("image");
    look(f, &id).await;
    id
}

async fn look(f: &Fixture, id: &str) {
    let index = f.svc.history.get().expect("index");
    index.look_again(&[id.to_owned()]).await.expect("indexed");
}

pub(super) async fn delete(f: &Fixture, ids: &[&str]) -> DeletedHistory {
    let ids = ids.iter().map(|id| (*id).to_owned()).collect();
    let asked = f.svc.delete_history(DeleteHistory {
        ids,
        confirmed_cleanup: vec![],
    });
    soon(asked).await.expect("delete")
}

fn all_deleted(ids: &[&str]) -> DeletedHistory {
    DeletedHistory {
        deleted: ids.iter().map(|id| (*id).to_owned()).collect(),
        kept: vec![],
    }
}

async fn task_count(f: &Fixture) -> usize {
    let tasks = f.svc.db.read(|tx| store::list(tx, i64::MIN)).await;
    tasks.expect("tasks").len()
}

#[tokio::test]
async fn deleting_one_of_two_same_titles() {
    let f = service().await;
    let shared = f.svc.paths.home.join("shared");
    fs::create_dir(&shared).expect("work folder");
    fs::write(shared.join("work.txt"), "사용자의 것").expect("work");
    let gone = seed(&f, "같은 제목", &shared, "참새가 있습니다").await;
    let stays = seed(&f, "같은 제목", &shared, "참새가 있습니다").await;
    let before = everywhere(&f, &stays).await;
    let found = f.svc.history(words("참새")).await.expect("history").items;
    assert_eq!(found.len(), 2);

    assert_eq!(delete(&f, &[&gone]).await, all_deleted(&[&gone]));
    assert_eq!(everywhere(&f, &stays).await, before);
    let still = f.svc.history(words("참새")).await.expect("history").items;
    let expected: Vec<_> = found
        .into_iter()
        .filter(|entry| entry.id == stays)
        .collect();
    assert_eq!(still, expected);
    let own = folder(&f, &stays);
    assert_eq!(
        fs::read(own.join("run.sh")).expect("script"),
        "같은 제목".as_bytes()
    );
    let image = fs::read(own.join("images").join("one.png")).expect("image");
    assert_eq!(image, "참새가 있습니다".as_bytes());
    let work = fs::read_to_string(shared.join("work.txt")).expect("work");
    assert_eq!(work, "사용자의 것");
    assert!(!folder(&f, &gone).exists());
}

/// The start of a command-line tool in a folder of its own.
fn request(id: &str, prompt: &str) -> StartAgentTask {
    StartAgentTask {
        request_id: id.into(),
        target: StartTarget::Managed { project_id: None },
        title: Some("owned".into()),
        profile: "claude".into(),
        prompt: prompt.into(),
        mode: AgentMode::Cli,
        settings: None,
        trust: None,
        handover: false,
        confirm_folder_settings: false,
        delegation: None,
    }
}

fn refused<T: std::fmt::Debug>(started: Result<T>) {
    match started {
        Err(Fail::Domain(AgentsError::TaskDeleted {})) => {}
        other => panic!("not refused as deleted: {other:?}"),
    }
}

#[tokio::test]
async fn a_late_start_does_not_bring_it_back() {
    let f = service().await;
    let first = request("req-1", "처음");
    let hash = content_hash(&first).expect("hash");
    let task = terminal(&new_id(), "owned", now_ms());
    let id = task.id.clone();
    put(&f.svc.db, task, None).await;
    let (row, stored) = (id.clone(), hash.clone());
    f.svc
        .db
        .write(move |tx| store::set_request(tx, &row, "req-1", &stored))
        .await
        .expect("request");
    let same = f.svc.start(first.clone()).await.expect("the task it made");
    assert_eq!(same.id, id);

    assert_eq!(delete(&f, &[&id]).await, all_deleted(&[&id]));
    refused(f.svc.start(first).await);
    refused(f.svc.start(request("req-1", "다른 것")).await);

    // Deleted after the first question, then after the second one: the write itself asks again.
    let start = || Start {
        handover: false,
        title: Some("owned".into()),
        prompt: "처음".into(),
        profile_id: "claude".into(),
        chat: None,
        trust: None,
        delegation: None,
        request: ("req-1".into(), hash.clone()),
        carried: None,
    };
    refused(f.svc.start_in_folder(start(), None, None).await);
    let new = NewTask {
        handover: false,
        seat: None,
        delegation: None,
        id: new_id(),
        location: TaskLocation::Directory,
        project: None,
        folder: Some(f.svc.paths.home.clone()),
        link: None,
        base: None,
        branch: None,
        title: "owned".into(),
        profile: crate::profile::resolve(&[], "claude").expect("profile"),
        tool: None,
        prompt: "처음".into(),
        request: Some(start().request),
        chat: None,
        once: None,
        carried: None,
    };
    refused(f.svc.reserve(new).await);
    assert_eq!(task_count(&f).await, 0);
}

pub(super) fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .env("HOME", repo.parent().expect("home"))
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A registered project with one commit. Its ID and its folder.
pub(super) async fn project(f: &Fixture, name: &str) -> (String, PathBuf) {
    let repo = f.svc.paths.home.join(name);
    fs::create_dir(&repo).expect("repository");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    let path = repo.to_string_lossy().into_owned();
    let added = f
        .svc
        .projects
        .add(devbox_projects::AddProject { path })
        .await;
    (added.expect("register").id, repo)
}

#[tokio::test]
async fn a_deleted_branch_name_is_not_used_again() {
    let f = service().await;
    let (project, repo) = project(&f, "project").await;
    // The work folder and the branch are cleaned up already: only the record knows the name.
    let mut ids = vec![];
    for (owner, branch) in [
        (project.as_str(), "agent/owned"),
        ("other", "agent/owned-2"),
    ] {
        let mut task = terminal(&new_id(), "owned", now_ms());
        task.project_id = Some(owner.into());
        task.branch = Some(branch.into());
        task.worktree_path = Some(
            crate::plan::worktree_dir(&repo, branch.trim_start_matches("agent/"))
                .expect("path")
                .display()
                .to_string(),
        );
        ids.push(task.id.clone());
        put(&f.svc.db, task, None).await;
    }
    let both = [ids[0].as_str(), &ids[1]];
    assert_eq!(delete(&f, &both).await, all_deleted(&both));

    let mut again = request("req-2", "");
    again.target = StartTarget::Worktree {
        project_id: project,
        base_branch: Some("main".into()),
        branch: None,
    };
    let mut explicit = again.clone();
    if let StartTarget::Worktree { branch, .. } = &mut explicit.target {
        *branch = Some("owned-2".into());
    }
    assert!(matches!(
        f.svc.start(explicit).await,
        Err(Fail::Domain(AgentsError::BranchExists { .. }))
    ));
    let started = f.svc.start(again).await.expect("start");
    soon(f.svc.shutdown()).await;
    assert_eq!(started.branch.as_deref(), Some("agent/owned-3"));
    let work = started.worktree_path.expect("work folder");
    assert!(work.ends_with("-3"), "{work}");
}

/// Stores a task that has no conversation of its own. Its ID.
pub(super) async fn stored(f: &Fixture, task: AgentTask) -> String {
    let id = task.id.clone();
    put(&f.svc.db, task, None).await;
    id
}

#[tokio::test]
async fn a_failed_cleanup_is_kept() {
    let f = service().await;
    let work = f.svc.paths.home.join("work");
    fs::create_dir(&work).expect("work folder");
    let task = |error: Option<&str>, folder: &Path| {
        let mut task = terminal(&new_id(), "owned", now_ms());
        task.cleanup_error = error.map(str::to_owned);
        task.worktree_path = Some(folder.to_string_lossy().into_owned());
        task
    };
    let failed = stored(&f, task(Some("agents.worktree_dirty"), &work)).await;
    let cleaned = stored(&f, task(Some("agents.worktree_dirty"), &work.join("gone"))).await;
    let left = stored(&f, task(None, &work)).await;
    let mut running = task(None, &work);
    running.state = AgentState::Running;
    running.closed_ms = None;
    let running = stored(&f, running).await;
    let mut ending = closed(&new_id(), "owned", now_ms());
    ending.chat = Some(ChatSummary {
        generation: 1,
        process: ChatProcess::On,
        waiting: 0,
        unknown: false,
    });
    let ending = stored(&f, ending).await;
    let before = [&failed, &running, &ending];
    let mut rows = vec![];
    for id in before {
        rows.push(everywhere(&f, id).await);
    }

    let unknown = new_id();
    let asked = [
        &failed,
        &running,
        &ending,
        &unknown,
        "../../project",
        &cleaned,
        &left,
    ];
    let answer = delete(&f, &asked).await;
    assert_eq!(answer.deleted, [cleaned, left]);
    let kept: Vec<_> = answer
        .kept
        .iter()
        .map(|kept| (kept.id.as_str(), kept.reason))
        .collect();
    let expected = [
        (failed.as_str(), KeptReason::Cleaning),
        (&running, KeptReason::Open),
        (&ending, KeptReason::Ending),
        (&unknown, KeptReason::Missing),
        ("../../project", KeptReason::Missing),
    ];
    assert_eq!(kept, expected);
    for (id, rows) in before.into_iter().zip(rows) {
        assert_eq!(everywhere(&f, id).await, rows);
    }
    assert!(work.is_dir(), "a work folder is never deleted");
}

/// The task is opened again after it was looked at and before its rows would go.
#[tokio::test]
async fn a_task_that_opens_meanwhile_is_kept() {
    let f = service().await;
    let mut task = terminal(&new_id(), "owned", now_ms());
    let id = stored(&f, task.clone()).await;
    let asked = [id.as_str()];
    let (go, wait) = mpsc::channel::<()>();
    task.state = AgentState::Running;
    // The writer stands at the first and the second is behind it before anything is asked.
    let (held, opened, answer, ()) = tokio::join!(
        f.svc.db.write(move |_| {
            let _ = wait.recv_timeout(Duration::from_secs(20));
            Ok(())
        }),
        f.svc.db.write(move |tx| store::put(tx, &task)),
        delete(&f, &asked),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            go.send(()).expect("the writer waits");
        }
    );
    held.expect("held");
    opened.expect("opened");
    assert_eq!(answer.deleted, Vec::<String>::new());
    assert_eq!(
        answer.kept,
        [KeptHistory {
            id,
            reason: KeptReason::Open
        }]
    );
    assert_eq!(task_count(&f).await, 1);
}

/// How many texts the search table finds by two letters from the middle of the word.
async fn nests(f: &Fixture) -> i64 {
    let index = &f.svc.history.get().expect("index").db;
    let sql = "SELECT count(*) FROM history_fts WHERE history_fts MATCH '\"새둥\"'";
    let count = index.read(move |tx| tx.query_row(sql, [], |row| row.get(0)));
    count.await.expect("count")
}

#[tokio::test]
async fn nothing_shows_it_any_more() {
    let f = service().await;
    let id = seed(
        &f,
        "숲",
        Path::new("/owned/work"),
        "숲에 숨은참새둥지가 있습니다",
    )
    .await;
    delegated::seed_child(&f, &id).await;
    let every = [
        "agents_calls",
        "agents_chats",
        "agents_children",
        "agents_closed_reviews",
        "agents_delegation",
        "agents_images",
        "agents_instructions",
        "agents_items",
        "agents_news",
        "agents_runtime",
        "agents_tasks",
        "history_rows",
        "history_tasks",
    ];
    assert_eq!(tables(&everywhere(&f, &id).await), every);
    assert_eq!(
        tables(&everywhere(&f, "숨은참새둥지").await),
        ["agents_items"]
    );
    assert_eq!(nests(&f).await, 1);

    assert_eq!(delete(&f, &[&id]).await, all_deleted(&[&id]));
    let left = everywhere(&f, &id).await;
    assert_eq!(tables(&left), ["agents_deleted"]);
    assert!(!left[0].1.contains('숲'), "{left:?}");
    assert_eq!(everywhere(&f, "숨은참새둥지").await, []);
    assert_eq!(nests(&f).await, 0);
    assert!(!folder(&f, &id).exists());
    for text in ["", "참새"] {
        let page = f.svc.history(words(text)).await.expect("history");
        assert_eq!((ids(&page), page.filling), (vec![], false));
    }
    let list = ListAgents {
        include_closed_hours: Some(24),
        after_id: None,
    };
    assert_eq!(f.svc.list(list).await.expect("list").items.len(), 0);
    let missing = |error: Fail<AgentsError>| match error {
        Fail::Domain(AgentsError::NotFound { id }) => id,
        other => panic!("{other:?}"),
    };
    assert_eq!(missing(f.svc.get(&id).await.expect_err("no task")), id);
    let page = GetTimeline {
        id: id.clone(),
        before: None,
        after_change: None,
        limit: None,
    };
    assert_eq!(
        missing(f.svc.timeline(page).await.expect_err("no task")),
        id
    );
    let ids = vec![new_id(), id.clone(), id.clone()];
    let deleted = f.svc.deleted(GetDeleted { ids }).await.expect("deleted");
    assert_eq!(deleted.ids, [id]);
}

#[tokio::test]
async fn each_task_counts_once_and_every_window_is_told() {
    let f = service().await;
    let work = Path::new("/owned/work");
    let (one, two) = (
        seed(&f, "하나", work, "답").await,
        seed(&f, "둘", work, "답").await,
    );
    let unknown = new_id();
    for ids in [vec![], (0..201).map(|_| new_id()).collect::<Vec<_>>()] {
        let refused = f
            .svc
            .delete_history(DeleteHistory {
                ids,
                confirmed_cleanup: vec![],
            })
            .await;
        assert!(matches!(
            refused,
            Err(Fail::Domain(AgentsError::InvalidInput))
        ));
    }
    for ids in [vec![], (0..501).map(|_| new_id()).collect::<Vec<_>>()] {
        let refused = f.svc.deleted(GetDeleted { ids }).await;
        assert!(matches!(
            refused,
            Err(Fail::Domain(AgentsError::InvalidInput))
        ));
    }

    let mut told = f.svc.hub.subscribe(AgentsHistoryDeletedTopic::NAME);
    assert_eq!(delete(&f, &[&one, &one]).await, all_deleted(&[&one]));
    // The answer to the first request was lost: the same again, with one more.
    let answer = delete(&f, &[&one, &unknown, &two]).await;
    assert_eq!(answer.deleted, [one.clone(), two.clone()]);
    let nothing = delete(&f, &[&unknown]).await;
    assert_eq!(nothing.kept.len(), 1);
    for ids in [vec![one.clone()], vec![one.clone(), two.clone()]] {
        let Some(HubMessage::Event { payload, .. }) = soon(told.recv()).await else {
            panic!("no event");
        };
        assert_eq!(
            &*payload,
            serde_json::to_string(&DeletedIds { ids }).expect("json")
        );
    }
    let more = tokio::time::timeout(Duration::from_millis(50), told.recv()).await;
    assert!(more.is_err(), "nothing was deleted, so nobody is told");
}

#[tokio::test]
async fn a_broken_task_does_not_stop_the_others() {
    let f = service().await;
    let work = Path::new("/owned/work");
    let mut ids = vec![];
    for title in ["하나", "둘", "셋"] {
        ids.push(seed(&f, title, work, "답").await);
    }
    let broken = ids[1].clone();
    let write = f
        .svc
        .db
        .write(move |tx| tx.execute("UPDATE agents_tasks SET body='{' WHERE id=?1", [broken]));
    write.await.expect("break");
    let mut told = f.svc.hub.subscribe(AgentsHistoryDeletedTopic::NAME);
    let asked = DeleteHistory {
        ids: ids.clone(),
        confirmed_cleanup: vec![],
    };
    let answer = f.svc.delete_history(asked).await;
    assert!(matches!(answer, Err(Fail::Internal(_))), "{answer:?}");
    let asked = GetDeleted { ids: ids.clone() };
    let gone = f.svc.deleted(asked).await.expect("deleted");
    assert_eq!(gone.ids, [ids[0].clone(), ids[2].clone()]);
    let Some(HubMessage::Event { payload, .. }) = soon(told.recv()).await else {
        panic!("no event");
    };
    assert_eq!(&*payload, serde_json::to_string(&gone).expect("json"));
    assert!(folder(&f, &ids[1]).join("run.sh").is_file());
}
