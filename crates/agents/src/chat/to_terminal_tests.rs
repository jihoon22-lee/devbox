//! A conversation goes on in the terminal of its task: each tool as its scripted stand-in, from a
//! conversation whose tool is off. With tools that run, and a real daemon, it is in
//! `crates/cli/tests/chat_terminal.rs`.

use super::{
    model::{ReopenChat, SubmitHow, SubmitInstruction},
    queue_tests::asked as reserved,
    terminal_fixture::*,
    to_terminal::ToTerminal,
};
use crate::{
    model::*,
    past::PastReason,
    past_tests::{had, put},
    state::AgentState,
    store,
    tracker::{Binding, Resources},
};
use devbox_harness::{
    adapter::ChatContent,
    model::{ReportedPermission, SettingKey},
};
use serde_json::json;
use std::process::Command;

/// As the window sends it.
fn said(text: &str) -> ChatContent {
    serde_json::from_value(json!({"type":"text","text":text})).expect("content")
}

#[tokio::test]
async fn the_terminal_takes_over_one_conversation() {
    let place = Place::new().await;
    for tool in TOOLS {
        let id = tool.id;
        place.chat(id, &tool).await;
        let past = format!("{id}-past");
        let closed = AgentTask {
            state: AgentState::Closed,
            closed_ms: Some(1),
            ..place.task(&past, &tool)
        };
        put(&place.f, closed, place.record(&tool, TALK)).await;

        let answer = place.moves(id).await.expect("moved");
        assert_eq!(answer.withdrawn, []);
        assert!(
            serde_json::to_value(&answer)
                .expect("answer")
                .get("uncarriedPermission")
                .is_none()
        );
        let task = answer.task;
        assert_eq!(task.mode, AgentMode::Cli);
        assert!(task.was_chat && !task.tool_exited);
        assert_eq!(task.session_id.as_deref(), Some(TALK));
        place.answers(&task, "hello").await;
        let starts = place.starts(&tool);
        let [line] = &starts[..] else {
            panic!("{id}: {starts:?}");
        };
        let ends = format!("{} {TALK}", tool.asks);
        assert!(
            line == &ends || line.ends_with(&format!(" {ends}")),
            "{line}"
        );
        for extra in ["--add-dir", " -a ", "--permission-mode", "--approval-mode"] {
            assert!(!line.contains(extra), "{line}");
        }
        let binding = place.binding(id).await;
        assert!(binding.from_chat);
        assert_eq!(binding.generation, 2);
        let thread = (tool == CODEX).then_some(TALK);
        assert_eq!(binding.thread_id.as_deref(), thread);
        if tool == ANTIGRAVITY {
            assert!(!binding.resumed_session && !binding.unconfirmed_session);
        }

        // It is open here, so it goes on nowhere else.
        let carry = json!({"requestId":format!("carry-{id}"),"target":{"kind":"past","task":past},
            "title":null,"profile":id,"prompt":"","mode":"chat"});
        let carry = serde_json::from_value(carry).expect("request");
        let refused = domain(place.f.svc.start(carry).await);
        assert_eq!(held(refused), (id.into(), format!("제목 {id}")));

        if !matches!(id, "antigravity" | "omp") {
            place.turn(id, &tool).await;
        }
        // The end of the program is found by who follows the tasks in a terminal.
        place.types(&task, "exit");
        let ended = place.state(id, AgentState::Review).await;
        assert!(ended.tool_exited);
    }
    // The folder is the user's: nothing appears beside it.
    let beside: Vec<_> = std::fs::read_dir(&place.home)
        .expect("own home")
        .map(|entry| entry.expect("entry").file_name())
        .filter(|name| name.to_string_lossy().starts_with("work"))
        .collect();
    assert_eq!(beside, ["work"]);
}

#[tokio::test]
async fn the_terminal_gets_only_the_permission_of_its_conversation() {
    let read = Some(("read-only", "-a on-request -s read-only"));
    let write = Some(("workspace", "-a on-request -s workspace-write"));
    let full = Some(("full", "-a never -s danger-full-access"));
    let edits = Some(("acceptEdits", "--permission-mode=acceptEdits"));
    let ask = Some(("always-ask", "--approval-mode always-ask"));
    for (name, permission, actual, expected) in [
        ("codex", "read-only", None, read),
        ("codex", "workspace", None, write),
        ("codex", "full", None, full),
        ("codex", "future", None, None),
        ("codex", "full", Some("read-only"), read),
        ("codex", "workspace", Some("full"), write),
        ("claude", "acceptEdits", None, edits),
        ("omp", "always-ask", None, ask),
        ("opencode", "ask", None, None),
        ("antigravity", "plan", None, None),
        ("pi", "unasked", None, None),
    ] {
        let place = Place::new().await;
        let tool = TOOLS
            .into_iter()
            .find(|tool| tool.id == name)
            .expect("tool");
        let id = "a";
        place.chat(id, &tool).await;
        place
            .f
            .write(id, move |_, chat, _| {
                chat.record.chosen.permission = Some(permission.into());
                chat.record.opening = chat.record.chosen.clone();
                super::settings::opened(&mut chat.record, 1);
                chat.record.reported.permission = actual.map(|value: &str| ReportedPermission {
                    value: Some(value.into()),
                    detail: value.into(),
                });
                Ok(())
            })
            .await;
        let moved = place.moves(id).await.expect("moved");
        let answer = serde_json::to_value(&moved).expect("answer");
        place.answers(&moved.task, "hello").await;
        let starts = place.starts(&tool);
        let line = starts.last().expect("command");
        if let Some((sent, flag)) = expected {
            assert!(line.contains(flag), "{line}");
            assert!(answer.get("uncarriedPermission").is_none());
            assert_eq!(answer["carriedPermission"], sent);
        } else if name == "opencode" {
            // The policy is passed through the environment, not a CLI option.
            assert_eq!(answer["carriedPermission"], "ask");
            assert!(answer.get("uncarriedPermission").is_none());
        } else {
            assert_eq!(answer["uncarriedPermission"], permission);
            assert!(answer.get("carriedPermission").is_none());
            assert!(
                !line.split_whitespace().any(|arg| arg == permission),
                "{line}"
            );
        }
    }
}

/// A wider choice still waits for an instruction (Codex) or a new opening (Claude and omp).
/// Stopping the tool clears waiting changes but keeps the choice for a future chat.
async fn terminal_permission(
    name: &str,
    before: Option<&'static str>,
    wider: &'static str,
    flag: Option<&str>,
) {
    let place = Place::new().await;
    let tool = TOOLS
        .into_iter()
        .find(|tool| tool.id == name)
        .expect("tool");
    place.chat("a", &tool).await;
    place
        .f
        .write("a", move |_, chat, _| {
            let record = &mut chat.record;
            record.chosen.permission = before.map(Into::into);
            record.opening = record.chosen.clone();
            super::settings::opened(record, 1);
            if record.tool == "codex" {
                record.reported.permission = Some(ReportedPermission {
                    value: None,
                    detail: "on-request · readOnly · auto_review".into(),
                });
            }
            record.process = super::model::ChatProcess::On;
            super::settings::change(record, SettingKey::Permission, Some(wider.into()), 2);
            super::settings::over(record);
            record.process = super::model::ChatProcess::Off;
            Ok(())
        })
        .await;
    let moved = place.moves("a").await.expect("moved");
    place.answers(&moved.task, "hello").await;
    place.types(&moved.task, "exit");
    place.state("a", AgentState::Review).await;
    let again = place.f.svc.resume("a").await.expect("resumed");
    place.answers(&again, "again").await;
    let starts = place.starts(&tool);
    assert_eq!(starts.len(), 2);
    for line in starts {
        let wide = ["danger-full-access", "bypassPermissions", "yolo"];
        assert!(!wide.iter().any(|word| line.contains(word)), "{line}");
        if let Some(flag) = flag {
            assert!(line.contains(flag), "{line}");
        } else {
            assert!(
                !line
                    .split_whitespace()
                    .any(|word| matches!(word, "-a" | "-s")),
                "{line}"
            );
        }
    }
    let answer = serde_json::to_value(moved).expect("answer");
    assert_eq!(answer["carriedPermission"], json!(before));
    assert_eq!(
        answer["uncarriedPermission"],
        json!(before.is_none().then_some(wider))
    );
}

#[tokio::test]
async fn terminal_permission_stays_narrow_on_move_and_retry() {
    let read = Some("-a on-request -s read-only");
    let plan = Some("--permission-mode=plan");
    let ask = Some("--approval-mode always-ask");
    for (name, before, wider, flag) in [
        ("codex", Some("read-only"), "full", read),
        ("codex", None, "full", None),
        ("claude", Some("plan"), "bypassPermissions", plan),
        ("omp", Some("always-ask"), "yolo", ask),
    ] {
        terminal_permission(name, before, wider, flag).await;
    }
}

#[test]
fn terminal_permission_never_uses_an_attempted_opening_or_a_refused_setting() {
    use super::{settings, to_terminal::permission_args};
    let mut record = had("claude", TALK).expect("chat");
    record.opening.permission = Some("bypassPermissions".into());
    record.chosen = record.opening.clone();
    assert_eq!(permission_args(&record), None);

    record.opening.permission = Some("plan".into());
    record.chosen = record.opening.clone();
    settings::opened(&mut record, 1);
    record.process = super::model::ChatProcess::On;
    settings::change(
        &mut record,
        SettingKey::Permission,
        Some("acceptEdits".into()),
        2,
    );
    settings::ask(&mut record, 3).expect("asked");
    let plan = vec!["--permission-mode=plan".to_owned()];
    assert_eq!(permission_args(&record), Some(plan.clone()));
    settings::refused(&mut record, SettingKey::Permission, "no".into(), 4);
    assert_eq!(permission_args(&record), Some(plan));
}

/// The work folder that Devbox made for a conversation has the connection beside it from then on.
#[tokio::test]
async fn antigravity_is_heard_in_a_work_folder() {
    let mut place = Place::new().await;
    let project = place.home.join("project");
    let work = place.home.join("project-agents/fix");
    std::fs::create_dir(&project).expect("project");
    let git = |arguments: &[&str]| {
        let mut command = Command::new("git");
        command.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
        command.args(["-c", "commit.gpgSign=false"]).args(arguments);
        let output = command.current_dir(&project).output().expect("git");
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-qb", "main"]);
    git(&["commit", "-qm", "one", "--allow-empty"]);
    let path = work.to_str().expect("UTF-8 path");
    git(&["worktree", "add", "-q", "-b", "agent/fix", path]);
    place.folder = work.clone();
    let tool = ANTIGRAVITY;
    place.knows(&tool, &work);
    let task = AgentTask {
        location: TaskLocation::Worktree,
        worktree_path: Some(path.into()),
        branch: Some("agent/fix".into()),
        base_branch: Some("main".into()),
        project_id: Some("p".into()),
        ..place.task("a", &tool)
    };
    put(&place.f, task, place.record(&tool, TALK)).await;
    let path = project.display().to_string();
    let written = place.f.svc.db.write(move |tx| {
        tx.execute(
            "INSERT INTO projects_projects(id,name,path,favorite,added_ms) VALUES('p','p',?1,0,0)",
            [path],
        )?;
        let binding = Binding {
            resources: Resources::Owned,
            ..Binding::new(0)
        };
        store::put_binding(tx, "a", &binding)
    });
    written.await.expect("owned write");

    let task = place.moves("a").await.expect("moved").task;
    place.answers(&task, "hello").await;
    let hooks = place.home.join("project-agents/fix.agy-hooks");
    let expected = format!("--add-dir {} --conversation {TALK}", hooks.display());
    assert_eq!(place.starts(&tool), [expected]);
    assert!(hooks.is_dir());
    let binding = place.binding("a").await;
    assert!(binding.resumed_session && binding.unconfirmed_session);
    assert_eq!(binding.resources, Resources::Owned);
    place.turn("a", &tool).await;
}

#[tokio::test]
async fn a_crash_between_stop_and_launch_leaves_a_resumable_task() {
    let place = Place::new().await;
    for tool in TOOLS {
        place.chat(tool.id, &tool).await;
        let left = place
            .f
            .svc
            .leave_chat(&asked(&place.f.svc, tool.id).await.expect("terminal plan"))
            .await;
        has_ended(&left.expect("left").task);
    }
    // The daemon ends here, and another one takes the database.
    place.f.svc.shutdown().await;
    let svc = place.f.again();
    svc.initialize().await.expect("initialized");
    for tool in TOOLS {
        has_ended(&svc.get(tool.id).await.expect("task"));
        assert_eq!(place.starts(&tool), [""; 0], "{}", tool.id);
        let task = svc.resume(tool.id).await.expect("resumed");
        assert_eq!(task.session_id.as_deref(), Some(TALK));
        place.answers(&task, "hello").await;
        let starts = place.starts(&tool);
        let ends = format!("{} {TALK}", tool.asks);
        assert!(
            starts.len() == 1 && starts[0].ends_with(&ends),
            "{}: {starts:?}",
            tool.id
        );
    }
    svc.shutdown().await;
}

#[tokio::test]
async fn resume_waits_for_a_program_without_a_stored_terminal() {
    resume_after_loss(None).await;
}

#[tokio::test]
async fn resume_waits_for_a_program_that_outlived_its_terminal() {
    resume_after_loss(Some("t0123456789abcdef0123456789abcdef".into())).await;
}

async fn resume_after_loss(terminal: Option<String>) {
    let place = Place::new().await;
    let svc = &place.f.svc;
    place.chat("a", &CODEX).await;
    let task = svc
        .leave_chat(&asked(svc, "a").await.expect("terminal plan"))
        .await
        .expect("moved")
        .task;
    let binding = place.binding("a").await;
    let phase = svc.phase_path(&task, binding.launch_id.as_deref().expect("launch"));
    std::fs::write(phase, "tool\n").expect("tool started");
    svc.update("a", move |task| {
        task.terminal_id = terminal;
        task.tool_exited = false;
        task.state = AgentState::Failed;
        task.reason = Some("session_lost".into());
        true
    })
    .await
    .expect("lost");
    let program = crate::past_tests::live_program(&place.f).await;
    let refused = domain(svc.resume("a").await);
    assert!(matches!(refused, AgentsError::ToolRunning), "{refused:?}");
    assert_eq!(place.binding("a").await, binding);
    assert_eq!(place.terminals(), 0);
    drop(program);
    // The lost terminal cannot write exit:0. The absence of the program is enough.
    let task = svc
        .resume("a")
        .await
        .expect("resumed after the program ended");
    place.answers(&task, "hello").await;
    assert_eq!(place.starts(&CODEX).len(), 1);
}

/// Whatever starts a tool on a stored conversation: another task that is open has it.
#[tokio::test]
async fn nothing_opens_a_conversation_that_another_task_has() {
    let place = Place::new().await;
    for tool in TOOLS {
        let own = format!("{}-own", tool.id);
        place.chat(&own, &tool).await;
        let other = format!("{}-other", tool.id);
        put(
            &place.f,
            place.task(&other, &tool),
            place.record(&tool, TALK),
        )
        .await;
        let expected = || (other.clone(), format!("제목 {other}"));
        let before = place.f.dump(&own).await;
        let svc = &place.f.svc;

        assert_eq!(held(domain(place.moves(&own).await)), expected());
        let reopen = ReopenChat {
            id: own.clone(),
            generation: 1,
            stop_running: false,
            confirmed: None,
            trust: None,
            ask_again: false,
        };
        assert_eq!(held(domain(svc.reopen(reopen).await)), expected());
        let submit = SubmitInstruction {
            id: own.clone(),
            request_id: format!("{own}-1"),
            generation: 1,
            content: said("둘"),
            how: SubmitHow::Queue,
            trust: None,
            stop_running: false,
            confirmed: None,
        };
        assert_eq!(held(domain(svc.submit(submit).await)), expected());
        // The first is the task, which now says that no process runs.
        assert_eq!(place.f.dump(&own).await[1..], before[1..], "{own}");

        // The same for one that has moved there before.
        let task = AgentTask {
            mode: AgentMode::Cli,
            was_chat: true,
            tool_exited: true,
            state: AgentState::Review,
            session_id: Some(TALK.into()),
            ..place.task(&own, &tool)
        };
        let launch = "launch".to_owned();
        let phase = svc.phase_path(&task, &launch);
        std::fs::create_dir_all(phase.parent().expect("folder")).expect("folder");
        std::fs::write(phase, "exit:0\n").expect("phase");
        let codex = tool == CODEX;
        let written = svc.db.write(move |tx| {
            let binding = Binding {
                launch_id: Some(launch),
                thread_id: codex.then(|| TALK.into()),
                from_chat: true,
                ..Binding::new(0)
            };
            store::put_binding(tx, &task.id, &binding)?;
            store::put(tx, &task)
        });
        written.await.expect("owned write");
        assert_eq!(held(domain(svc.resume(&own).await)), expected());
        assert_eq!(place.starts(&tool), [""; 0], "{own}");
    }
    assert_eq!(place.terminals(), 0);
}

#[tokio::test]
async fn a_move_needs_a_conversation_that_the_terminal_can_open() {
    let place = Place::new().await;
    let refused = async |id: &str| match domain(place.moves(id).await) {
        AgentsError::PastUnavailable { reason } => reason,
        other => panic!("{other:?}"),
    };
    place.chat("a", &CODEX).await;
    let newer = domain(
        place
            .f
            .svc
            .to_terminal(ToTerminal {
                generation: 2,
                ..asked(&place.f.svc, "a").await.expect("terminal plan")
            })
            .await,
    );
    assert!(
        matches!(newer, AgentsError::ChatChanged { generation: 1 }),
        "{newer:?}"
    );
    let unused = had("codex", "nothing-said").map(|mut record| {
        record.conversation.as_mut().expect("conversation").used = false;
        record
    });
    put(&place.f, place.task("unused", &CODEX), unused).await;
    assert_eq!(refused("unused").await, PastReason::NeverUsed);
    // No tool calls a conversation this: it would be an option of the program.
    for id in ["--yolo", "a b", "../a"] {
        let name = format!("odd-{}", id.len());
        put(&place.f, place.task(&name, &CODEX), had("codex", id)).await;
        assert_eq!(refused(&name).await, PastReason::Tool, "{id}");
    }
    let cli = AgentTask {
        mode: AgentMode::Cli,
        ..place.task("cli", &CODEX)
    };
    put(&place.f, cli, None).await;
    let not = domain(place.moves("cli").await);
    assert!(matches!(not, AgentsError::NotChat {}), "{not:?}");
    // Once it has moved it is no conversation any more, so a second request does nothing.
    place.moves("a").await.expect("moved");
    let again = domain(place.moves("a").await);
    assert!(matches!(again, AgentsError::NotChat {}), "{again:?}");
    assert_eq!(place.terminals(), 1);
}

/// The reservations come back in the order in which they would have gone out, and a terminal that
/// does not open takes nothing of that away.
#[tokio::test]
async fn a_move_without_a_terminal_is_a_move_all_the_same() {
    let place = Place::new().await;
    place.chat("a", &CODEX).await;
    for words in ["two", "three"] {
        reserved(&place.f, "a", words, SubmitHow::Queue).await;
    }
    // Codex has no record of it, so its program cannot be started on it.
    std::fs::remove_dir_all(place.home.join(".codex")).expect("own sessions");
    let answer = place.moves("a").await.expect("moved");
    assert_eq!(answer.withdrawn, [said("two"), said("three")]);
    has_ended(&answer.task);
    has_ended(&place.f.svc.get("a").await.expect("task"));
    assert_eq!(place.terminals(), 0);
    // [재개], once the record is there again.
    place.rollout(TALK, &place.folder);
    let task = place.f.svc.resume("a").await.expect("resumed");
    place.answers(&task, "hello").await;
}

/// What follows the tasks in a terminal: one row that nobody can read, with a conversation or
/// without one, takes nothing from the others.
#[tokio::test]
async fn one_broken_row_stops_no_status() {
    let place = Place::new().await;
    // An unreadable idle row comes before the readable one in rowid order.
    put(
        &place.f,
        place.task("idle-chat", &CODEX),
        place.record(&CODEX, "idle-chat"),
    )
    .await;
    place.chat("moved", &CODEX).await;
    let task = place.moves("moved").await.expect("moved").task;
    place.answers(&task, "hello").await;
    for id in ["running", "idle", "running-chat"] {
        let record = id.ends_with("chat").then(|| place.record(&CODEX, id));
        put(&place.f, place.task(id, &CODEX), record.flatten()).await;
    }
    let sql = "UPDATE agents_tasks SET body=CASE WHEN id LIKE '%-chat' THEN '{}' ELSE '{' END, \
        state=CASE WHEN id LIKE 'running%' THEN 'running' \
        ELSE 'idle' END WHERE id!='moved'";
    let written = place.f.svc.db.write(move |tx| tx.execute(sql, [])).await;
    assert_eq!(written.expect("owned write").0, 4);

    // Each of the four queries, once while the moved task runs and once while it waits.
    let followed = async || {
        let read = place.f.svc.db.read(|tx| {
            let ids = |tasks: Vec<AgentTask>| tasks.into_iter().map(|t| t.id).collect::<Vec<_>>();
            let open = ids(store::open_tasks(tx)?);
            let active = ids(store::active_watch_tasks(tx)?);
            let idle = store::IdleCursor::default().next(tx)?;
            Ok((open, active, idle.map(|(_, task)| task.id)))
        });
        read.await.expect("the readable rows")
    };
    let moved = || vec!["moved".to_owned()];
    assert_eq!(followed().await, (moved(), moved(), None));
    place.turn("moved", &CODEX).await;
    let idle = Some("moved".to_owned());
    assert_eq!(followed().await, (moved(), vec![], idle));
    place.types(&task, "exit");
    place.state("moved", AgentState::Review).await;
}
