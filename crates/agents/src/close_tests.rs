//! `agents.close` ends a task that has no work folder of its own and keeps its files; `resume`
//! starts such a task again in the same folder.
use super::*;
use crate::{CloseAgent, StartAgentTask, StartTarget, state::CloseHow};
use devbox_protocol::Fail;

#[path = "close_tests/missing_git.rs"]
mod missing_git;

const SEEDED: &str = "a00000000000000000000000000000e4d";

/// An open task in `folder` whose terminal runs `cat` and whose launch recorded `phase`.
async fn seed(f: &Fixture, location: &str, folder: &Path, phase: &str) -> AgentTask {
    let terminal = f
        .svc
        .terminal
        .create_internal(
            devbox_terminal::SessionKind::Agent,
            None,
            f.root.path().into(),
            "Owned close".into(),
            "cat".into(),
            &[],
        )
        .await
        .expect("owned terminal");
    let link = (location == "project").then(|| f.project.clone());
    let task: AgentTask = serde_json::from_value(serde_json::json!({
        "id":SEEDED,"projectId":link,"title":"Owned end","profile":"claude","baseBranch":null,
        "branch":null,"worktreePath":null,"location":location,"workdir":folder,"sessionId":null,
        "terminalId":terminal.id,"state":"running","reason":null,"attention":null,"port":20000,
        "prompt":"","followUps":[],"tokens":{"input":5,"output":7,"cacheRead":0,"cacheWrite":0},
        "prUrl":null,"closedHow":null,"createdMs":0,"updatedMs":0,"closedMs":null
    }))
    .expect("owned task");
    let row = task.clone();
    f.svc
        .db
        .write(move |tx| {
            store::put(tx, &row)?;
            let mut binding = Binding::new(0);
            binding.launch_id = Some("current".into());
            store::put_binding(tx, &row.id, &binding)
        })
        .await
        .expect("owned launch");
    let file = f.svc.phase_path(&task, "current");
    crate::prepare::private_dir(file.parent().expect("data directory")).expect("owned data");
    fs::write(file, phase).expect("owned phase");
    task
}

/// A folder with one file, outside every project.
fn owned_folder(f: &Fixture, name: &str) -> PathBuf {
    let folder = f.root.path().join(name);
    fs::create_dir(&folder).expect("task folder");
    fs::write(folder.join("kept"), "user data").expect("task file");
    folder.canonicalize().expect("real path")
}

async fn end(f: &Fixture, id: &str, stop_running: bool) -> crate::service::Result<AgentTask> {
    f.svc
        .close(CloseAgent {
            id: id.into(),
            stop_running,
            confirmed: None,
            missing_git: false,
        })
        .await
}

async fn sessions(f: &Fixture) -> Vec<String> {
    let mut names: Vec<String> = f
        .svc
        .terminal
        .tmux()
        .list()
        .await
        .expect("sessions")
        .into_iter()
        .map(|session| session.name)
        .collect();
    names.sort();
    names
}

fn pane_pid(f: &Fixture, terminal: &str) -> String {
    let output = Command::new("tmux")
        .args(["-L", f.svc.terminal.tmux().socket()])
        .args(["list-panes", "-t", terminal, "-F", "#{pane_pid}"])
        .output()
        .expect("list panes");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("pid")
}

fn assert_ended(task: &AgentTask) {
    assert_eq!(task.state, AgentState::Closed);
    assert_eq!(task.closed_how, Some(CloseHow::Ended));
    assert!(task.closed_ms.is_some());
    assert_eq!(task.terminal_id, None);
}

/// Runs `test` in a child process whose `systemctl` is an owned fake that writes down each unit it
/// was told to stop. Scopes are on only for closing: a launch would call the real `systemd-run`.
fn with_fake_systemctl<F: std::future::Future<Output = ()>>(
    test: &str,
    body: impl FnOnce(PathBuf) -> F,
) {
    const STOPPED: &str = "DEVBOX_END_STOPPED";
    if let Some(stopped) = std::env::var_os(STOPPED) {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("owned runtime")
            .block_on(body(stopped.into()));
        return;
    }
    let root = tempfile::tempdir().expect("owned systemctl");
    devbox_test_support::write_executable(
        &root.path().join("systemctl"),
        // The scope of a task seeded without a number. It is unloaded once it was stopped.
        r#"#!/bin/sh
for last in "$@"; do :; done
case "$2" in
 list-units) if [ -e "$DEVBOX_END_STOPPED" ]; then echo '[]'
   else printf '[{"unit":"%s","active":"active"}]\n' "${last%\*.scope}.scope"; fi;;
 stop) printf '%s\n' "$3" >> "$DEVBOX_END_STOPPED";;
 *) exit 24;;
esac
"#,
    );
    let path = std::env::join_paths(std::iter::once(root.path().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").expect("PATH")),
    ))
    .expect("owned PATH");
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            &format!("service::resource_tests::close_tests::{test}"),
            "--nocapture",
        ])
        .env(STOPPED, root.path().join("stopped"))
        .env("PATH", path)
        .output()
        .expect("owned child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A filter that matches nothing exits 0 after running no test.
    assert!(
        output.status.success() && stdout.contains("running 1 test\n"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn scoped_fixture() -> Fixture {
    let mut f = Fixture::new().await;
    Arc::get_mut(&mut f.svc).expect("owned service").use_scope = true;
    f
}

fn assert_scope_stopped(f: &Fixture, id: &str, stopped: &Path) {
    assert_eq!(
        fs::read_to_string(stopped).expect("scope stop"),
        format!(
            "devbox-{}-agent-{id}.scope\n",
            f.svc.paths.instance.as_str()
        ),
        "the task's scope and no other"
    );
}

#[test]
fn ending_a_folder_task_keeps_its_files() {
    with_fake_systemctl(
        "ending_a_folder_task_keeps_its_files",
        |stopped| async move {
            let f = scoped_fixture().await;
            let folder = owned_folder(&f, "managed");
            let task = seed(&f, "managed", &folder, "tool\n").await;
            let closed = end(&f, &task.id, true).await.expect("end");
            assert_ended(&closed);
            assert_eq!(closed.tokens, task.tokens);
            assert_eq!(
                fs::read_to_string(folder.join("kept")).expect("kept file"),
                "user data"
            );
            assert_eq!(sessions(&f).await, Vec::<String>::new());
            assert_scope_stopped(&f, &task.id, &stopped);
            let again = end(&f, &task.id, true).await;
            assert!(
                matches!(&again, Err(Fail::Domain(AgentsError::BadState { .. }))),
                "{again:?}"
            );
        },
    );
}

#[tokio::test]
async fn a_running_tool_needs_confirmation() {
    let f = Fixture::new().await;
    let folder = owned_folder(&f, "directory");
    let task = seed(&f, "directory", &folder, "tool\n").await;
    let terminal = task.terminal_id.clone().expect("terminal");
    let pid = pane_pid(&f, &terminal);
    // A phase that cannot be read is no proof that the tool ended.
    for readable in [true, false] {
        if !readable {
            fs::remove_file(f.svc.phase_path(&task, "current")).expect("lose the phase");
        }
        let refused = end(&f, &task.id, false).await;
        assert!(
            matches!(&refused, Err(Fail::Domain(AgentsError::ToolRunning))),
            "{refused:?}"
        );
        assert_eq!(pane_pid(&f, &terminal), pid);
        assert_eq!(f.svc.get(&task.id).await.expect("task"), task);
    }
    assert_ended(&end(&f, &task.id, true).await.expect("confirmed end"));
}

#[test]
fn an_exited_tool_closes_without_asking() {
    with_fake_systemctl(
        "an_exited_tool_closes_without_asking",
        |stopped| async move {
            let f = scoped_fixture().await;
            let folder = owned_folder(&f, "managed");
            // The tool ended and its shell stays in the terminal.
            let task = seed(&f, "managed", &folder, "exit:0\n").await;
            assert_ended(&end(&f, &task.id, false).await.expect("end"));
            assert_eq!(sessions(&f).await, Vec::<String>::new());
            assert_scope_stopped(&f, &task.id, &stopped);
        },
    );
}

#[tokio::test]
async fn a_project_without_git_closes() {
    let f = Fixture::new().await;
    let folder = owned_folder(&f, "plain");
    let project = f
        .svc
        .projects
        .add(devbox_projects::AddProject {
            path: folder.to_string_lossy().into_owned(),
        })
        .await
        .expect("register")
        .id;
    let mut task = seed(&f, "project", &folder, "exit:0\n").await;
    task.project_id = Some(project);
    f.svc
        .db
        .write(move |tx| store::put(tx, &task))
        .await
        .expect("task of the plain project");
    assert_ended(&end(&f, SEEDED, false).await.expect("end"));
    assert_eq!(
        fs::read_to_string(folder.join("kept")).expect("kept file"),
        "user data"
    );
}

#[tokio::test]
async fn a_vanished_folder_does_not_block_ending() {
    let f = Fixture::new().await;
    let folder = owned_folder(&f, "gone");
    let task = seed(&f, "directory", &folder, "exit:0\n").await;
    fs::remove_dir_all(&folder).expect("the folder goes away");
    assert_ended(&end(&f, &task.id, false).await.expect("end"));
}

#[tokio::test]
async fn git_tasks_are_not_closed_this_way() {
    let f = Fixture::new().await;
    let task = seed(&f, "project", &f.repo.clone(), "exit:0\n").await;
    let worktree = |task: &mut AgentTask| {
        task.location = TaskLocation::Worktree;
        task.worktree_path = Some("/owned/worktree".into());
        task.branch = Some("agent/owned".into());
        task.base_branch = Some("main".into());
    };
    let based = |task: &mut AgentTask| task.base_branch = Some("main".into());
    for change in [&worktree as &dyn Fn(&mut AgentTask), &based] {
        let mut row = task.clone();
        change(&mut row);
        let stored = row.clone();
        f.svc
            .db
            .write(move |tx| store::put(tx, &stored))
            .await
            .expect("git task");
        for stop_running in [false, true] {
            let refused = end(&f, &task.id, stop_running).await;
            assert!(
                matches!(&refused, Err(Fail::Domain(AgentsError::CloseUnavailable))),
                "{refused:?}"
            );
        }
        assert_eq!(f.svc.get(&task.id).await.expect("task"), row);
        assert_eq!(sessions(&f).await.len(), 1);
    }
}

#[tokio::test]
async fn a_task_whose_terminal_is_gone_ends() {
    let f = Fixture::new().await;
    let folder = owned_folder(&f, "directory");
    let task = seed(&f, "directory", &folder, "tool\n").await;
    let terminal = task.terminal_id.clone().expect("terminal");
    // Behind the service's back, so its record of the terminal stays.
    f.svc
        .terminal
        .tmux()
        .kill_session(&terminal)
        .await
        .expect("the tmux session goes away");
    assert_ended(&end(&f, &task.id, false).await.expect("end"));
}

#[tokio::test]
async fn a_project_task_whose_base_branch_was_deleted_ends() {
    let f = Fixture::new().await;
    let git = |args: &[&str]| {
        let mut command = std::process::Command::new("git");
        command.arg("-C").arg(&f.repo).args(args);
        assert!(command.status().expect("fixture Git").success(), "{args:?}");
    };
    git(&["branch", "feat-x"]);
    let mut task = seed(&f, "project", &f.repo.clone(), "exit:0\n").await;
    task.base_branch = Some("feat-x".into());
    let row = task.clone();
    f.svc
        .db
        .write(move |tx| store::put(tx, &row))
        .await
        .expect("task on a branch");
    let refused = end(&f, &task.id, false).await;
    assert!(
        matches!(&refused, Err(Fail::Domain(AgentsError::CloseUnavailable))),
        "{refused:?}"
    );
    git(&["branch", "-q", "-D", "feat-x"]);
    // The app asks what a discard would lose first, and is told to end the task instead.
    let asked = f.svc.discard_check(&task.id).await;
    assert!(
        matches!(&asked, Err(Fail::Domain(AgentsError::NoBaseBranch))),
        "{asked:?}"
    );
    let ended = end(&f, &task.id, false).await.expect("end");
    assert_ended(&ended);
    assert!(f.repo.join(".git").is_dir());
    // It has no review record, so both answer as for a task that never had a base.
    let changes = f.svc.changes(&task.id).await;
    assert!(matches!(changes, Ok(None)), "{changes:?}");
    let commits = f.svc.commits(&task.id).await.expect("commits");
    assert!(commits.items.is_empty());
}

/// An owned `claude` that writes down where and how it started, then fails.
fn fake_claude(f: &Fixture) -> PathBuf {
    let bin = f.root.path().join("fixture-bin");
    let log = bin.join("claude.log");
    devbox_test_support::write_executable(
        &bin.join("claude"),
        "#!/bin/sh\nprintf '%s|%s\\n' \"$PWD\" \"$*\" >> \"$(dirname \"$0\")/claude.log\"\nexit 2\n",
    );
    log
}

/// The `launches`th line of the fake's log, once it is there.
async fn launch(log: &Path, launches: usize) -> String {
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            if let Ok(text) = fs::read_to_string(log)
                && let Some(line) = text.lines().nth(launches - 1)
            {
                return line.to_owned();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the tool starts")
}

/// A `managed` task whose first launch of the fake tool ended.
async fn ended_launch(f: &Fixture, log: &Path, link: Option<String>) -> AgentTask {
    let task = f
        .svc
        .start(StartAgentTask {
            mode: Default::default(),
            settings: None,
            request_id: "req-1".into(),
            target: StartTarget::Managed { project_id: link },
            title: Some("owned".into()),
            profile: "claude".into(),
            prompt: String::new(),
            trust: None,
            handover: false,
            confirm_folder_settings: false,
            delegation: None,
        })
        .await
        .expect("start");
    launch(log, 1).await;
    f.drain().await;
    // No hook reaches the daemon here: the poll reads the exit from the phase file.
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while !f.svc.get(&task.id).await.expect("task").tool_exited {
            f.svc.recover_tool_exit(&task.id).await.expect("poll");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the tool ends");
    f.svc.get(&task.id).await.expect("task")
}

/// The conversation the tool reported, as a hook would have stored it.
async fn with_conversation(f: &Fixture, id: &str) {
    f.svc
        .update(id, |task| {
            task.session_id = Some("recorded-id".into());
            true
        })
        .await
        .expect("conversation");
}

#[tokio::test]
async fn a_linked_task_holds_its_project_until_it_ends() {
    let f = Fixture::new().await;
    let log = fake_claude(&f);
    let task = ended_launch(&f, &log, Some(f.project.clone())).await;
    let remove = || devbox_projects::RemoveProject {
        id: f.project.clone(),
    };
    let refused = f.svc.projects.remove(remove()).await;
    assert!(
        matches!(
            refused,
            Err(Fail::Domain(devbox_projects::ProjectsError::InUse { .. }))
        ),
        "{refused:?}"
    );
    end(&f, &task.id, false).await.expect("end");
    f.svc.projects.remove(remove()).await.expect("removal");
    let kept = f.svc.get(&task.id).await.expect("task");
    assert_eq!(kept.project_id.as_deref(), Some(f.project.as_str()));
}

#[tokio::test]
async fn a_folder_task_resumes_where_it_was() {
    let f = Fixture::new().await;
    let log = fake_claude(&f);
    // A linked folder task starts again in its own folder, not in the project's.
    let task = ended_launch(&f, &log, Some(f.project.clone())).await;
    with_conversation(&f, &task.id).await;
    fs::write(Path::new(&task.workdir).join("kept"), "user data").expect("task file");
    let resumed = f.svc.resume(&task.id).await.expect("resume");
    assert_eq!(resumed.id, task.id);
    assert_eq!(resumed.workdir, task.workdir);
    assert_eq!(resumed.session_id.as_deref(), Some("recorded-id"));
    assert_ne!(resumed.terminal_id, task.terminal_id);
    let line = launch(&log, 2).await;
    assert!(line.starts_with(&format!("{}|", task.workdir)), "{line}");
    assert!(line.contains("--resume recorded-id"), "{line}");
    assert_eq!(
        fs::read_to_string(Path::new(&task.workdir).join("kept")).expect("kept file"),
        "user data"
    );
}

#[tokio::test]
async fn resume_refuses_a_missing_or_replaced_folder() {
    let f = Fixture::new().await;
    let log = fake_claude(&f);
    let task = ended_launch(&f, &log, None).await;
    with_conversation(&f, &task.id).await;
    let before = f.svc.get(&task.id).await.expect("task");
    let terminals = sessions(&f).await;
    let folder = PathBuf::from(&task.workdir);
    let other = owned_folder(&f, "other");
    for replaced in [false, true] {
        if replaced {
            std::os::unix::fs::symlink(&other, &folder).expect("link in its place");
        } else {
            fs::remove_dir(&folder).expect("the folder goes away");
        }
        let refused = f.svc.resume(&task.id).await;
        assert!(
            matches!(&refused, Err(Fail::Domain(AgentsError::FolderInvalid { path })) if *path == task.workdir),
            "{refused:?}"
        );
        assert_eq!(f.svc.get(&task.id).await.expect("task"), before);
        assert_eq!(sessions(&f).await, terminals);
    }
    fs::remove_file(&folder).expect("remove the link");
    fs::create_dir(&folder).expect("a new folder of the same name");
    f.svc.resume(&task.id).await.expect("resume");
    let line = launch(&log, 2).await;
    assert!(line.starts_with(&format!("{}|", task.workdir)), "{line}");
}

#[tokio::test]
async fn a_failed_conversation_resume_keeps_the_task_and_files() {
    let f = Fixture::new().await;
    let log = fake_claude(&f);
    let task = ended_launch(&f, &log, None).await;
    let file = Path::new(&task.workdir).join("kept");
    fs::write(&file, "user data").expect("task file");
    let refused = f.svc.resume(&task.id).await;
    assert!(
        matches!(
            &refused,
            Err(Fail::Domain(AgentsError::ClaudeConversationUnavailable))
        ),
        "{refused:?}"
    );
    let kept = f.svc.get(&task.id).await.expect("task");
    assert_ne!(kept.state, AgentState::Closed);
    assert_eq!(fs::read_to_string(&file).expect("kept file"), "user data");
    // [새 대화로 시작] takes the same way, without a project.
    f.svc
        .recover_conversation(RecoverConversation {
            id: kept.id,
            updated_ms: kept.updated_ms,
            action: ConversationAction::StartNew,
            plan: None,
        })
        .await
        .expect("new conversation");
    let line = launch(&log, 2).await;
    assert!(line.starts_with(&format!("{}|", task.workdir)), "{line}");
    assert!(!line.contains("--resume"), "{line}");
    assert_eq!(fs::read_to_string(&file).expect("kept file"), "user data");
}
