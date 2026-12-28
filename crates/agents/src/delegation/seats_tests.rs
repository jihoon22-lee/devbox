use super::{
    Recheck,
    pairs_tests::{choice, confirm, project, write},
    seats::{self, Caller, No},
    start::Started,
    store::{Stored, StoredPair},
};
use crate::{
    AgentsService, ChatFailure, ChatProcess, CloseAgent, OpenTurn, TaskLocation, TrustChoice,
    chat::{fault::Fault, store as chats, test_fixture::Fixture},
    state::AgentState,
};
use devbox_harness::{adapter::TurnBy, model::ReportedPermission};
use futures::future::join_all;
use std::{fs, os::unix::fs::symlink, path::Path, sync::Arc, time::Duration};

async fn counts(svc: &AgentsService, parent: &str) -> (u32, u32, u32, u32) {
    let id = parent.to_owned();
    svc.db.read(move |tx| tx.query_row(
        "SELECT used,(SELECT count(*) FROM agents_children WHERE parent=?1 AND state='held'),
        (SELECT count(*) FROM agents_children WHERE parent=?1 AND state='returned'),
        (SELECT count(*) FROM agents_children WHERE parent=?1 AND state='bound' AND task IS NOT NULL)
        FROM agents_lines WHERE line=?1", [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    )).await.expect("seat counts")
}

#[tokio::test]
async fn restore_returns_every_held_seat_only_once() {
    let f = Fixture::new();
    f.chat("p", AgentState::Idle).await;
    f.write("p", |tx, row, _| {
        row.record.process = crate::ChatProcess::Off;
        tx.execute_batch("INSERT INTO agents_lines VALUES ('p',2);
        INSERT INTO agents_children(parent,number,line,state,request,body) VALUES
        ('p',1,'p','held','one','{}'), ('p',2,'p','held','two','{}'), ('p',3,'p','returned','three','{}');")
    }).await;
    for _ in 0..2 {
        let again = f.again();
        again.restore_chats().await.expect("restore");
        assert_eq!(counts(&again, "p").await, (0, 0, 3, 0));
    }
}

fn caller(id: &str, n: u32) -> Caller {
    Caller {
        parent: id.into(),
        generation: 1,
        turn: "turn".into(),
        call: n.to_string(),
    }
}

pub(crate) async fn parent(f: &Fixture, id: &str, pair: StoredPair) {
    f.svc.chats.connect(&f.svc);
    f.chat(id, AgentState::Running).await;
    let folder = f.svc.paths.home.join(id);
    fs::create_dir_all(&folder).expect("parent");
    f.write(id, move |tx, chat, task| {
        task.location = TaskLocation::Directory;
        task.workdir = folder.display().to_string();
        task.project_id = None;
        task.branch = None;
        task.base_branch = None;
        task.worktree_path = None;
        chat.record.folder = task.workdir.clone();
        chat.record.version = Some("0.180.0".into());
        chat.record.turn = Some(OpenTurn {
            id: "turn".into(),
            by: TurnBy::User,
            quiet: false,
            started_ms: 1,
        });
        chat.record.chosen.permission = Some("workspace".into());
        chat.record.reported.permission = Some(ReportedPermission {
            value: Some("workspace".into()),
            ..Default::default()
        });
        let body = serde_json::to_string(&Stored {
            next: 2,
            pairs: vec![pair],
            refused: None,
        })
        .expect("stored");
        tx.execute("INSERT INTO agents_lines VALUES (?1,0)", [&task.id])?;
        tx.execute(
            "INSERT INTO agents_delegation VALUES (?1,?1,1,1,?2)",
            [&task.id, &body],
        )?;
        for n in 1..=6 {
            tx.execute(
                "INSERT INTO agents_calls VALUES (?1,1,?2,'turn','hash','asked','{}')",
                [&task.id, &n.to_string()],
            )?;
        }
        Ok(())
    })
    .await;
}

pub(crate) async fn folder(f: &Fixture, dir: &Path, permission: &str) -> StoredPair {
    fs::create_dir_all(dir).expect("folder");
    confirm(&f.svc, choice(dir, "claude", permission), TrustChoice::Use).await
}

pub(crate) async fn fixture() -> Fixture {
    let f = Fixture::new();
    let target = folder(&f, &f.svc.paths.home.join("target"), "default").await;
    parent(&f, "p", target).await;
    f
}

pub(crate) async fn start(svc: &Arc<AgentsService>, id: &str, n: u32) -> Result<Started, No> {
    svc.start_child(&caller(id, n), "t1", "/clear")
        .await
        .expect("start")
}

async fn rest(svc: &AgentsService, id: &str) {
    let result = svc
        .chat_write(id, 0, |_, chat, task| {
            chat.record.process = ChatProcess::On;
            chat.record.direct = None;
            task.state = AgentState::Idle;
            Ok(())
        })
        .await
        .expect("rest");
    assert!(matches!(result, crate::chat::ChatWrite::Done(())));
}

#[tokio::test]
async fn four_starts_at_once_take_two_seats() {
    let f = fixture().await;
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let starts = join_all((1..=4).map(|n| start(svc, "p", n))).await;
    assert_eq!(
        starts.iter().filter(|s| matches!(s, Err(No::Busy))).count(),
        2
    );
    assert_eq!(counts(svc, "p").await, (2, 0, 0, 2));
    let first = starts.iter().find_map(|s| s.as_ref().ok()).expect("first");
    rest(svc, &first.task).await;
    assert_eq!(start(svc, "p", 5).await.expect("third").number, 3);
    assert_eq!(counts(svc, "p").await, (3, 0, 0, 3));
    assert_eq!(start(svc, "p", 6).await, Err(No::Used));
}

async fn tasks(svc: &AgentsService) -> usize {
    svc.db
        .read(|tx| Ok(crate::store::list(tx, 0)?.len()))
        .await
        .expect("tasks")
}

#[tokio::test]
async fn a_start_looks_again_when_it_writes() {
    for (i, why) in [
        No::Off,
        No::Stopping,
        No::NoTurn,
        No::NoTurn,
        No::Version,
        No::Permission,
        No::Confirm(Recheck::Settings),
    ]
    .into_iter()
    .enumerate()
    {
        let f = Fixture::new();
        let svc = &f.svc;
        parent(
            &f,
            "p",
            folder(&f, &svc.paths.home.join("target"), "acceptEdits").await,
        )
        .await;
        let held = svc.gate.stop(Fault::SeatHeld);
        let (result, ()) = tokio::join!(start(svc, "p", 1), async {
            held.reached().await;
            f.write("p", move |tx, chat, _| {
                match i {
                    0 => { tx.execute("UPDATE agents_delegation SET enabled=0", [])?; }
                    1 => chat.record.stopping = Some(1),
                    2 => { tx.execute("UPDATE agents_calls SET state='answered'", [])?; }
                    3 => chat.record.turn.as_mut().expect("turn").id = "later".into(),
                    4 => chat.record.version = Some("0.179.0".into()),
                    5 => chat.record.chosen.permission = Some("read-only".into()),
                    _ => {
                        tx.execute(
                            "UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].seen.folderId','changed')",
                            [],
                        )?;
                    }
                }
                Ok(())
            }).await;
            held.release();
        });
        assert_eq!(result, Err(why));
        assert_eq!(counts(svc, "p").await, (0, 0, 1, 0));
        assert_eq!(tasks(svc).await, 1);
    }
    let f = fixture().await;
    let svc = &f.svc;
    let prepare = svc.gate.stop(Fault::ChildPrepare);
    let held = svc.gate.stop(Fault::SeatHeld);
    let (result, ()) = tokio::join!(start(svc, "p", 1), async {
        held.reached().await;
        held.release();
    });
    result.expect("started");
    prepare.reached().await;
    f.write("p", |tx, _, _| {
        tx.execute("UPDATE agents_delegation SET enabled=0", [])
    })
    .await;
    assert_eq!(counts(svc, "p").await, (1, 0, 0, 1));
    assert_eq!(tasks(svc).await, 2);
}

#[path = "start_tests.rs"]
mod start_tests;

async fn drop_at(point: Fault, bound: u32) {
    // Dropping the first runtime also drops its gated preparation worker.
    let (f, old) = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(async {
                let mut f = fixture().await;
                {
                    let svc = &f.svc;
                    let stop = svc.gate.stop(point);
                    let _prepare = svc.gate.stop(Fault::ChildPrepare);
                    tokio::select! {
                        early=start(svc,"p",1)=>panic!("answered early {early:?}"),
                        ()=stop.reached()=>{}
                    }
                }
                let old = Arc::downgrade(&f.svc);
                f.svc = f.again();
                (f, old)
            })
    })
    .join()
    .expect("first daemon");
    assert!(old.upgrade().is_none(), "old service still owns a worker");
    f.svc.restore_chats().await.expect("restore");
    assert_eq!(counts(&f.svc, "p").await, (bound, 0, 1 - bound, bound));
    assert_eq!(tasks(&f.svc).await, 1 + bound as usize);
    let running = f
        .svc
        .db
        .read(|tx| seats::running(tx, "p", None))
        .await
        .expect("running");
    assert!(running.is_empty());
}

#[tokio::test]
async fn a_service_dropped_between_seat_and_start() {
    drop_at(Fault::SeatHeld, 0).await;
}

#[tokio::test]
async fn a_service_dropped_between_start_and_answer() {
    drop_at(Fault::SeatBound, 1).await;
}

async fn failed(f: &Fixture, id: &str) -> String {
    tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            if f.svc.get(id).await.expect("child").state == AgentState::Failed {
                let failure = f.row(id).await.record.failure;
                let Some(ChatFailure::Start { text }) = failure else {
                    panic!("{failure:?}")
                };
                return text;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("failure")
}

#[tokio::test]
async fn a_folder_swapped_by_a_link_starts_nothing() {
    for before in [true, false] {
        let f = fixture().await;
        let svc = &f.svc;
        let home = &svc.paths.home;
        let other = home.join("other");
        write(&other, "keep", "unchanged");
        let swap = || {
            fs::rename(home.join("target"), home.join("old")).expect("move");
            symlink(&other, home.join("target")).expect("link");
        };
        if before {
            swap();
            assert_eq!(start(svc, "p", 1).await, Err(No::Confirm(Recheck::Folder)));
            assert_eq!(counts(svc, "p").await, (0, 0, 0, 0));
        } else {
            let held = svc.gate.stop(Fault::SeatHeld);
            let (result, ()) = tokio::join!(start(svc, "p", 1), async {
                held.reached().await;
                swap();
                held.release();
            });
            let child = result.expect("bound");
            assert_eq!(
                failed(&f, &child.task).await,
                "맡긴 폴더가 확인한 때와 다릅니다. 시작하지 않았습니다."
            );
            assert_eq!(counts(svc, "p").await, (1, 0, 0, 1));
        }
        assert_eq!(
            fs::read_to_string(other.join("keep")).expect("file"),
            "unchanged"
        );
        assert_eq!(fs::read_dir(other).expect("dir").count(), 1);
    }
}

#[tokio::test]
async fn settings_that_came_meanwhile_start_nothing() {
    for existed in [true, false] {
        let f = Fixture::new();
        let svc = &f.svc;
        let dir = svc.paths.home.join("target");
        let name = ".claude/settings.json";
        if existed {
            write(&dir, name, "{}");
        }
        parent(&f, "p", folder(&f, &dir, "default").await).await;
        let prepare = svc.gate.stop(Fault::ChildPrepare);
        let child = start(svc, "p", 1).await.expect("bound");
        prepare.reached().await;
        write(&dir, name, r#"{"hooks":{}}"#);
        prepare.release();
        assert_eq!(
            failed(&f, &child.task).await,
            "맡긴 폴더의 도구 설정이 확인한 때와 다릅니다: .claude/settings.json. 시작하지 않았습니다."
        );
        assert_eq!(counts(svc, "p").await, (1, 0, 0, 1));
    }
}

#[tokio::test]
async fn the_folder_is_refused_only_while_somebody_works_there() {
    let f = Fixture::new();
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let dir = svc.paths.home.join("target");
    let pair = folder(&f, &dir, "acceptEdits").await;
    parent(&f, "one", pair.clone()).await;
    parent(&f, "two", pair.clone()).await;
    let both = tokio::join!(start(svc, "one", 1), start(svc, "two", 1));
    let (id, other, first, refused) = match both {
        (Ok(first), Err(No::Shared(who))) => ("one", "two", first, who),
        (Err(No::Shared(who)), Ok(first)) => ("two", "one", first, who),
        other => panic!("{other:?}"),
    };
    assert_eq!(refused.id, first.task);
    assert_eq!(refused.title, "/clear");
    assert_eq!(counts(svc, other).await, (0, 0, 1, 0));
    rest(svc, &first.task).await;
    let mut cli = crate::chat::test_fixture::task("cli", "cli", AgentState::Idle);
    cli.workdir = dir.join("sub").display().to_string();
    let idle = cli.clone();
    svc.db
        .write(move |tx| crate::store::put(tx, &idle))
        .await
        .expect("idle");
    let next = start(svc, id, 2).await.expect("same parent");
    rest(svc, &next.task).await;
    cli.state = AgentState::Running;
    svc.db
        .write(move |tx| crate::store::put(tx, &cli))
        .await
        .expect("runs");
    assert!(matches!(start(svc, other, 2).await, Err(No::Shared(who)) if who.id == "cli"));
    for (id, permission, shared) in [
        ("own", "acceptEdits", false),
        ("shared", "acceptEdits", true),
        ("reads", "default", false),
    ] {
        let mut pair = folder(&f, &svc.paths.home.join(id), permission).await;
        pair.pair.shared = shared;
        parent(&f, id, pair).await;
        let result = start(svc, id, 1).await;
        if id == "own" {
            assert!(matches!(result, Err(No::Shared(who)) if who.id == id));
        } else {
            result.expect("allowed");
        }
    }
}

#[tokio::test]
async fn the_seat_is_written_after_its_task() {
    let f = fixture().await;
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    assert!(
        svc.db
            .read(|tx| tx.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, bool>(0)))
            .await
            .expect("foreign keys")
    );
    let child = start(svc, "p", 1).await.expect("bound");
    assert_eq!(
        svc.get(&child.task)
            .await
            .expect("task")
            .delegated_by
            .as_deref(),
        Some("p")
    );
    let held = svc.gate.stop(Fault::SeatHeld);
    let (result, ()) = tokio::join!(start(svc, "p", 2), async {
        held.reached().await;
        f.write("p", |tx, _, _| seats::give_back(tx, "p", Some(2)))
            .await;
        held.release();
    });
    assert!(result.is_err());
    assert_eq!(tasks(svc).await, 2);
    assert_eq!(counts(svc, "p").await, (1, 0, 1, 1));
}

#[tokio::test]
async fn a_child_works_on_its_own_branch() {
    let f = Fixture::new();
    let svc = &f.svc;
    let repo = svc.paths.home.join("p");
    fs::create_dir(&repo).expect("repo");
    let choice = project(svc, &repo).await;
    write(&repo, "private", "not committed");
    parent(&f, "p", confirm(svc, choice, TrustChoice::Use).await).await;
    let child = start(svc, "p", 1).await.expect("bound");
    let task = svc.get(&child.task).await.expect("task");
    assert_eq!(task.location, TaskLocation::Worktree);
    let branch = task.branch.expect("branch");
    assert!(branch.starts_with("agent/"));
    // There is no host in this fixture.
    failed(&f, &child.task).await;
    let work = Path::new(&task.workdir);
    assert!(!work.join("private").exists());
    f.write("p", |_, chat, task| {
        chat.record.turn = None;
        chat.record.process = ChatProcess::Off;
        task.state = AgentState::Idle;
        Ok(())
    })
    .await;
    svc.close(CloseAgent {
        id: "p".into(),
        stop_running: false,
        confirmed: None,
        missing_git: false,
    })
    .await
    .expect("end session");
    assert!(work.join("readme").is_file());
    assert_eq!(
        devbox_git::current_branch(work).await.expect("git"),
        Some(branch)
    );
}

#[tokio::test]
async fn the_instruction_is_framed() {
    let f = fixture().await;
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let child = start(svc, "p", 1).await.expect("bound");
    let task = svc.get(&child.task).await.expect("task");
    assert_eq!(task.title, "/clear");
    let first = f.row(&child.task).await.record.direct.expect("first");
    assert!(first.starts_with("delegate-"));
    let content = svc
        .db
        .read(move |tx| chats::instruction(tx, &first))
        .await
        .expect("read")
        .expect("instruction")
        .1
        .stored
        .expect("stored")
        .content;
    let devbox_harness::adapter::ChatContent::Text { text, images } = content else {
        panic!("text")
    };
    assert_eq!(
        text,
        "Another coding agent of the same user gives you this task through Devbox. Its instruction:\n\n/clear"
    );
    assert!(images.is_empty());
}

#[tokio::test]
async fn a_child_cannot_be_a_parent() {
    let f = fixture().await;
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let child = start(svc, "p", 1).await.expect("bound");
    let id = child.task.clone();
    svc.db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO agents_delegation SELECT ?1,line,version,enabled,body
             FROM agents_delegation WHERE parent='p'",
                [id],
            )
        })
        .await
        .expect("fake parent");
    let mut from = caller(&child.task, 1);
    from.generation = 0;
    assert_eq!(
        svc.start_child(&from, "t1", "go").await.expect("refusal"),
        Err(No::Child)
    );
}

#[tokio::test]
async fn a_seat_announces_the_parent_without_changing_its_record() {
    let f = fixture().await;
    let before = f.row("p").await;
    let (_, target) = f
        .svc
        .db
        .read(|tx| seats::target(tx, "p", "t1"))
        .await
        .expect("read")
        .expect("target");
    let mut changes = f.svc.hub.subscribe("agents.changed");
    f.write("p", move |tx, chat, _| {
        seats::hold(tx, chat, &caller("p", 1), &target)?.expect("seat");
        Ok(())
    })
    .await;
    let event = tokio::time::timeout(Duration::from_secs(2), changes.recv())
        .await
        .expect("announced");
    assert!(matches!(event, Some(devbox_core::HubMessage::Event { .. })));
    assert_eq!(before, f.row("p").await);
}

#[tokio::test]
async fn a_question_after_hold_returns_the_charge() {
    let f = fixture().await;
    let svc = &f.svc;
    let held = svc.gate.stop(Fault::SeatHeld);
    let (result, ()) = tokio::join!(start(svc, "p", 1), async {
        held.reached().await;
        write(
            &svc.paths.home.join("target"),
            ".claude/settings.json",
            "{}",
        );
        held.release();
    });
    assert_eq!(result, Err(No::Confirm(Recheck::Settings)));
    assert_eq!(counts(svc, "p").await, (0, 0, 1, 0));
    assert_eq!(tasks(svc).await, 1);
}

#[tokio::test]
async fn a_busy_child_counts_until_it_is_idle_or_in_the_terminal() {
    let f = fixture().await;
    let svc = &f.svc;
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let child = start(svc, "p", 1).await.expect("bound");
    rest(svc, &child.task).await;
    let id = child.task;
    svc.chat_write(&id, 0, |_, chat, _| {
        chat.record.awaiting_turn = Some("sent".into());
        Ok(())
    })
    .await
    .expect("sent");
    let running = || svc.db.read(|tx| seats::running(tx, "p", None));
    assert_eq!(running().await.expect("busy")[0].id, id);
    svc.chat_write(&id, 0, |_, _, task| {
        task.mode = crate::AgentMode::Cli;
        task.was_chat = true;
        task.state = AgentState::Running;
        Ok(())
    })
    .await
    .expect("moved");
    assert!(running().await.expect("terminal").is_empty());
    assert_eq!(counts(svc, "p").await, (1, 0, 0, 1));
}
