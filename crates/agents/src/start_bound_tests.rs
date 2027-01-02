//! Only the fixture's own CLI, shell, project, checkout and tmux socket.
use super::{
    Fixture, git,
    start_task_tests::{counts, start, worktree},
};
use std::path::Path;

#[tokio::test]
async fn an_approved_worktree_uses_one_request_and_exactly_the_reviewed_commit() {
    let f = Fixture::new().await;
    let input = start("prepared", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("snapshot");
    assert_eq!(counts(&f).await, (0, 0));
    let task = f
        .svc
        .start_bound(input.clone(), guard.clone())
        .await
        .expect("reservation");
    let repeat = f
        .svc
        .start_bound(input.clone(), guard.clone())
        .await
        .expect("same reservation");
    assert_eq!(repeat.id, task.id);
    let result = f
        .svc
        .started(input)
        .await
        .expect("lookup")
        .expect("receipt");
    assert!(result.same);
    assert_eq!(task.id, result.id);
    f.drain().await;
    assert_eq!(counts(&f).await.0, 1);
    let folder = Path::new(&task.workdir);
    assert_ne!(folder, f.repo);
    assert!(folder.join(".git").is_file());
    let actual =
        devbox_git::checked_out::branch_commit(folder, task.branch.as_deref().expect("branch"))
            .await
            .expect("revision");
    assert_eq!(actual, guard.base());
}

#[tokio::test]
async fn input_profile_and_branch_drift_are_refused_before_the_reservation() {
    let f = Fixture::new().await;
    let input = start("drift", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("snapshot");
    let mut changed = input.clone();
    changed.prompt = "different".into();
    assert!(f.svc.start_bound(changed, guard.clone()).await.is_err());
    let mut changed = input.clone();
    changed.profile = "codex".into();
    assert!(f.svc.start_bound(changed, guard.clone()).await.is_err());
    git(&f.repo, &["commit", "--allow-empty", "-m", "next"]);
    assert!(f.svc.start_bound(input.clone(), guard).await.is_err());
    assert_eq!(counts(&f).await, (0, 0));
    assert!(f.svc.started(input).await.expect("lookup").is_none());
    f.drain().await;
}

#[tokio::test]
async fn a_configuration_change_after_checkout_stops_before_copy_or_terminal_and_keeps_files() {
    use crate::chat::fault::Fault;
    let f = Fixture::new().await;
    let conf = f.repo.join(".devbox");
    std::fs::create_dir_all(&conf).expect("config folder");
    std::fs::write(conf.join("devbox.toml"), "[agent]\ncopy=['local.txt']\n").expect("copy list");
    std::fs::write(f.repo.join("local.txt"), "read only").expect("input");
    let input = start("changed-after-add", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("preview");
    let hold = f.svc.gate.stop(Fault::BoundCheckout);
    let task = f.svc.start_bound(input, guard).await.expect("reserved");
    hold.reached().await;
    let path = Path::new(&task.workdir);
    std::fs::write(path.join("keep"), "kept").expect("user change");
    std::fs::write(conf.join("devbox.toml"), "[agent]\nsetup=['false']\n")
        .expect("no longer authorized");
    hold.release();
    f.drain().await;
    let failed = f.svc.get(&task.id).await.expect("preserved task");
    assert_eq!(failed.state, crate::state::AgentState::Failed);
    assert_eq!(counts(&f).await, (1, 0));
    assert!(!path.join("local.txt").exists());
    assert_eq!(
        std::fs::read_to_string(path.join("keep")).expect("owned file"),
        "kept"
    );
}

#[tokio::test]
async fn another_branch_or_revision_in_the_new_checkout_cannot_inherit_the_launch() {
    use crate::chat::fault::Fault;
    for args in [
        &["switch", "-c", "other"][..],
        &["switch", "--detach", "HEAD"][..],
        &["commit", "--allow-empty", "-m", "unexpected"][..],
    ] {
        let f = Fixture::new().await;
        let conf = f.repo.join(".devbox");
        std::fs::create_dir_all(&conf).expect("config folder");
        std::fs::write(conf.join("devbox.toml"), "[agent]\ncopy=['local.txt']\n")
            .expect("copy list");
        std::fs::write(f.repo.join("local.txt"), "project input").expect("input");
        let input = start("edited-copy", worktree(&f.project));
        let guard = f.svc.bind_start(&input).await.expect("preview");
        let hold = f.svc.gate.stop(Fault::BoundCheckout);
        let task = f.svc.start_bound(input, guard).await.expect("reserved");
        hold.reached().await;
        let path = Path::new(&task.workdir);
        git(path, args);
        std::fs::write(path.join("keep"), "kept").expect("user change");
        hold.release();
        f.drain().await;
        assert_eq!(
            f.svc.get(&task.id).await.expect("task").state,
            crate::state::AgentState::Failed
        );
        assert_eq!(counts(&f).await, (1, 0));
        assert!(!path.join("local.txt").exists());
        assert_eq!(
            std::fs::read_to_string(path.join("keep")).expect("owned file"),
            "kept"
        );
    }
}

#[tokio::test]
async fn the_registered_checkout_is_bound_even_when_the_requested_base_is_another_branch() {
    use crate::chat::fault::Fault;
    for args in [
        &["switch", "-c", "other"][..],
        &["commit", "--allow-empty", "-m", "local files changed"][..],
    ] {
        let f = Fixture::new().await;
        git(&f.repo, &["switch", "-c", "local"]);
        std::fs::create_dir_all(f.repo.join(".devbox")).expect("config");
        std::fs::write(
            f.repo.join(".devbox/devbox.toml"),
            "[agent]\ncopy=['local.txt']\n",
        )
        .expect("copy list");
        std::fs::write(f.repo.join("local.txt"), "owned").expect("local file");
        let input = start("source-changed", worktree(&f.project));
        let guard = f
            .svc
            .bind_start(&input)
            .await
            .expect("main as base, local as source");
        let hold = f.svc.gate.stop(Fault::BoundCheckout);
        let task = f
            .svc
            .start_bound(input.clone(), guard.clone())
            .await
            .expect("reserved");
        hold.reached().await;
        git(&f.repo, args);
        assert!(!guard.agrees(&f.svc, &input).await);
        hold.release();
        f.drain().await;
        let failed = f.svc.get(&task.id).await.expect("task");
        assert_eq!(failed.state, crate::state::AgentState::Failed);
        assert_eq!(counts(&f).await, (1, 0));
        assert!(!Path::new(&task.workdir).join("local.txt").exists());
    }
}

#[tokio::test]
async fn same_git_root_cannot_hide_a_replaced_registered_subdirectory() {
    let f = Fixture::new().await;
    let inner = f.repo.join("package");
    std::fs::create_dir(&inner).expect("package");
    let project = f
        .svc
        .projects
        .add(devbox_projects::AddProject {
            path: inner.display().to_string(),
        })
        .await
        .expect("registered");
    let p = start("moved-project", worktree(&project.id));
    let preview = f.svc.bind_start(&p).await.expect("preview");
    std::fs::rename(&inner, f.repo.join("previous")).expect("moved aside");
    std::fs::create_dir(&inner).expect("replaced");
    assert!(!preview.agrees(&f.svc, &p).await);
    assert!(f.svc.start_bound(p, preview).await.is_err());
    assert_eq!(counts(&f).await, (0, 0));
    f.drain().await;
}

#[tokio::test]
async fn workflow_start_requires_the_matching_claim_at_reservation_even_after_resume() {
    let f = Fixture::new().await;
    let permit = crate::chat::workflow_tests::claim(
        &f.svc,
        devbox_workflows::WorkflowAction::Agent {
            project_id: f.project.clone(),
            base_branch: Some("main".into()),
            profile: "claude".into(),
            instruction: "fixed".into(),
            share: vec![],
        },
    )
    .await;
    let mut input = start(&permit.request().to_string(), worktree(&f.project));
    input.mode = crate::AgentMode::Chat;
    input.prompt = "fixed".into();
    let initial = f.svc.bind_start(&input).await.expect("review");
    let bound = initial.clone().with_delivery(permit);
    assert!(bound.agrees(&f.svc, &input).await);
    assert_eq!(
        bound.marker().expect("bound"),
        initial.marker().expect("initial")
    );
    let mut other = input.clone();
    other.request_id = uuid::Uuid::new_v4().to_string();
    assert!(f.svc.start_bound(other, bound.clone()).await.is_err());
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(
                "UPDATE workflow_runs SET state='paused',epoch=epoch+1;
        UPDATE workflow_runs SET state='active';",
            )
        })
        .await
        .expect("pause and resume");
    assert!(f.svc.start_bound(input.clone(), bound).await.is_err());
    f.drain().await;
    assert!(f.svc.started(input).await.expect("lookup").is_none());
    assert_eq!(counts(&f).await, (0, 0));
}

fn synthetic(f: &mut Fixture, command: String) {
    let svc = std::sync::Arc::get_mut(&mut f.svc).expect("owned service");
    svc.profiles = vec![crate::profile::ToolProfile {
        id: "chat".into(),
        label: "Fixture".into(),
        command,
        hooks: crate::profile::Hooks::Synthetic,
        waiting_patterns: vec![],
        prompt_arg: None,
        acp: None,
    }];
}

async fn approve_setup(f: &Fixture, worktree: bool) {
    let folder = f.repo.join(".devbox");
    std::fs::create_dir_all(&folder).expect("config folder");
    std::fs::write(folder.join("devbox.toml"), "[agent]\nsetup=['true']\n").expect("setup");
    let preview = f
        .svc
        .projects
        .trust_preview(
            devbox_projects::TrustPreviewParams {
                id: f.project.clone(),
                operation: devbox_projects::TrustOperation::Create,
                agent_id: None,
                worktrees: vec![],
                worktree: Some(worktree),
            },
            true,
            vec![],
        )
        .await
        .expect("review setup");
    f.svc
        .projects
        .trust_approve(devbox_projects::TrustApprove {
            id: f.project.clone(),
            expected_canonical_path: preview.canonical_path,
            expected_digest: preview.digest.expect("digest"),
            expected_scope_version: preview.scope_version,
        })
        .await
        .expect("approve setup");
}

async fn pending_first_start(f: &Fixture, id: &str, failed: bool) -> crate::ChatRecord {
    use crate::chat::store::{ReadChat, read};
    let chat = f
        .svc
        .conversation(crate::GetAgent { id: id.into() })
        .await
        .expect("conversation");
    assert_eq!(chat.generation, 1);
    assert_eq!(chat.needs_new_task, failed);
    let id = id.to_owned();
    let ReadChat::Found(saved) = f
        .svc
        .db
        .read(move |tx| read(tx, &id))
        .await
        .expect("persisted")
    else {
        panic!("missing chat");
    };
    assert_eq!(saved.generation, 1);
    assert!(saved.record.bound_start_pending);
    assert_eq!(saved.record.prepare, ["true"]);
    saved.record
}

fn owned_host(f: &mut Fixture) {
    // The owned host leaves only a marker and exits immediately. It never
    // starts a real tool or needs a socket, even on the failing path.
    let host = f.root.path().join("owned-host");
    devbox_test_support::write_executable(
        &host,
        "#!/bin/sh\n[ \"$3\" = agent-host ] && : > host-started\nexit 1\n",
    );
    std::sync::Arc::get_mut(&mut f.svc)
        .expect("owned")
        .devbox_bin = host.display().to_string();
    f.svc.chats.connect(&f.svc);
}

async fn host_off(f: &Fixture, id: &str) -> crate::AgentTask {
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            let current = f.svc.get(id).await.expect("task");
            if current
                .chat
                .as_ref()
                .is_some_and(|c| c.process == crate::ChatProcess::Off)
            {
                break current;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("host ended")
}

#[tokio::test]
async fn a_bound_chat_uses_the_permission_chosen_before_omp_recalls_its_profile_mode() {
    let mut f = Fixture::new().await;
    let mut profile = crate::profile::resolve(&[], "omp").expect("omp profile");
    profile.command = "omp --approval-mode always-ask-cached".into();
    std::sync::Arc::get_mut(&mut f.svc).expect("owned").profiles = vec![profile];
    approve_setup(&f, true).await;
    owned_host(&mut f);
    let mut input = start("bound-omp", worktree(&f.project));
    input.mode = crate::AgentMode::Chat;
    input.profile = "omp".into();
    input.prompt = "review the fixture".into();
    let guard = f.svc.bind_start(&input).await.expect("reviewed");
    let hold = f.svc.gate.stop(crate::chat::fault::Fault::BoundChatLaunch);
    let task = f.svc.start_bound(input, guard).await.expect("reserved");
    hold.reached().await;
    let record = pending_first_start(&f, &task.id, false).await;
    hold.release();
    host_off(&f, &task.id).await;
    f.drain().await;
    assert_eq!(record.opening.permission, None);
    let open = record.open.expect("recalled profile");
    assert_eq!(
        open.settings.permission.as_deref(),
        Some("always-ask-cached")
    );
    assert!(Path::new(&task.workdir).join("host-started").exists());
    assert!(!f.root.path().join("fixture-bin/agent-cli.invoked").exists());
    assert!(!f.svc.paths.host_start_file(&task.id, 1).exists());
}

#[tokio::test]
async fn a_bound_chat_rechecks_the_checkout_after_opening_before_starting_its_host() {
    use crate::chat::fault::Fault;
    #[derive(Debug)]
    enum Change {
        None,
        Branch,
        Commit,
        ReplaceFolder,
        Configuration,
        ToolSettings,
    }
    for (project, change) in [
        (false, Change::None),
        (false, Change::Branch),
        (false, Change::Commit),
        (false, Change::ReplaceFolder),
        (false, Change::Configuration),
        (false, Change::ToolSettings),
        (true, Change::None),
        (true, Change::Branch),
        (true, Change::ReplaceFolder),
    ] {
        let mut f = Fixture::new().await;
        synthetic(&mut f, "synthetic".into());
        approve_setup(&f, !project).await;
        owned_host(&mut f);
        let target = if project {
            crate::StartTarget::Project {
                project_id: f.project.clone(),
            }
        } else {
            worktree(&f.project)
        };
        let mut input = start("bound-chat-launch", target);
        input.mode = crate::AgentMode::Chat;
        input.profile = "chat".into();
        input.prompt = "review the fixture".into();
        let guard = f.svc.bind_start(&input).await.expect("reviewed");
        let hold = f.svc.gate.stop(Fault::BoundChatLaunch);
        let task = f.svc.start_bound(input, guard).await.expect("reserved");
        hold.reached().await;
        pending_first_start(&f, &task.id, false).await;
        let path = Path::new(&task.workdir);
        let start_file = f.svc.paths.host_start_file(&task.id, 1);
        assert!(!start_file.exists());
        match change {
            Change::None => {}
            Change::Branch => git(path, &["switch", "-c", "other"]),
            Change::Commit => git(path, &["commit", "--allow-empty", "-m", "later"]),
            Change::ToolSettings => {
                let dir = path.join(".synthetic");
                std::fs::create_dir_all(&dir).expect("local settings folder");
                std::fs::write(dir.join("config.json"), "{}").expect("new worktree settings");
            }
            Change::ReplaceFolder => {
                // Same path, Git data, worktree registration and HEAD, different folder.
                let previous = f.root.path().join("previous-folder");
                std::fs::rename(path, &previous).expect("hold the old folder");
                std::fs::create_dir(path).expect("replacement");
                for entry in std::fs::read_dir(&previous).expect("contents") {
                    let entry = entry.expect("entry");
                    std::fs::rename(entry.path(), path.join(entry.file_name()))
                        .expect("restore files");
                }
            }
            Change::Configuration => {
                let conf = f.repo.join(".devbox");
                std::fs::create_dir_all(&conf).expect("config");
                std::fs::write(conf.join("devbox.toml"), "[agent]\nsetup=['false']\n")
                    .expect("changed setup");
            }
        }
        std::fs::write(path.join("keep"), "owned").expect("user file");
        hold.release();
        let settled = host_off(&f, &task.id).await;
        // Even the control host exits before reporting that a tool started.
        pending_first_start(&f, &task.id, true).await;
        let mut blocked = true;
        // A new generation must not silently inherit the rejected first launch's setup.
        if !matches!(change, Change::None) {
            for ask_again in [false, true] {
                let response = f
                    .svc
                    .reopen(crate::ReopenChat {
                        id: task.id.clone(),
                        generation: 1,
                        stop_running: false,
                        confirmed: None,
                        trust: None,
                        ask_again,
                    })
                    .await;
                blocked &= matches!(
                    response,
                    Err(devbox_protocol::Fail::Domain(
                        crate::AgentsError::ResumeUnavailable
                    ))
                );
                if !blocked {
                    break;
                }
                pending_first_start(&f, &task.id, true).await;
            }
        }
        f.drain().await;
        assert!(
            blocked,
            "reopening an unapproved start must require a new task"
        );
        assert_eq!(
            path.join("host-started").exists(),
            matches!(change, Change::None),
            "host launch, project={project}, {change:?}"
        );
        assert_eq!(
            std::fs::read_to_string(path.join("keep")).expect("kept"),
            "owned"
        );
        if matches!(change, Change::ToolSettings) {
            assert_eq!(
                std::fs::read_to_string(path.join(".synthetic/config.json")).expect("settings"),
                "{}"
            );
        }
        assert!(!start_file.exists());
        assert!(!f.svc.paths.host_start_file(&task.id, 2).exists());
        assert_eq!(settled.state, crate::state::AgentState::Failed);
    }
}

#[tokio::test]
async fn quoted_absolute_program_is_display_only_and_the_original_profile_stays_pinned() {
    let mut f = Fixture::new().await;
    let mut input = start(
        "review",
        crate::StartTarget::Project {
            project_id: f.project.clone(),
        },
    );
    input.mode = crate::AgentMode::Chat;
    input.profile = "chat".into();
    input.prompt = "review the fixture".into();
    // A preflight cannot require or execute a file at this path.
    let path = f.root.path().join("owned tools").join("synthetic");
    let path = path.to_str().expect("path");
    synthetic(&mut f, devbox_core::sh_quote(path));
    assert_eq!(f.svc.profiles[0].lookup_program(), None);
    let approved = f.svc.bind_start(&input).await.expect("single quoted path");
    assert_eq!(approved.program(), "synthetic");
    assert!(approved.agrees(&f.svc, &input).await);

    synthetic(&mut f, format!(r#""{path}""#));
    assert_eq!(f.svc.profiles[0].lookup_program(), None);
    let changed = f.svc.bind_start(&input).await.expect("double quoted path");
    assert_eq!(changed.program(), approved.program());
    assert!(!approved.same_environment(&changed));
    assert_ne!(
        approved.marker().expect("original"),
        changed.marker().expect("changed")
    );
    assert!(!approved.agrees(&f.svc, &input).await);
    assert_eq!(counts(&f).await, (0, 0));
    f.drain().await;
}

#[tokio::test]
async fn quoted_preview_does_not_admit_shell_syntax_arguments_or_relative_programs() {
    let mut f = Fixture::new().await;
    let mut input = start("review", worktree(&f.project));
    input.mode = crate::AgentMode::Chat;
    input.profile = "chat".into();
    input.prompt = "review the fixture".into();
    for command in [
        "'synthetic'",
        "'./synthetic'",
        "'~/bin/synthetic'",
        "PATH=/owned '/owned/synthetic'",
        r#""$HOME/synthetic""#,
        r#""/owned/$TOOL""#,
        r#""/owned/$(tool)""#,
        r#""/owned/`tool`""#,
        "'/owned/synthetic' --flag",
        "'/owned/synthetic' '/extra'",
        "'/owned/synthetic' | '/second'",
        "'/owned/synthetic'; '/second'",
        "'/owned/'synthetic",
        "'/owned/''synthetic'",
        "'/owned/synthetic",
    ] {
        synthetic(&mut f, command.into());
        assert!(f.svc.bind_start(&input).await.is_err(), "{command}");
    }
    assert_eq!(counts(&f).await, (0, 0));
    f.drain().await;
}
