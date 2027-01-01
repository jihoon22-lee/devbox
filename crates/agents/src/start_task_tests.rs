//! `agents.start`: one task for one request, and a title made from the instruction.
use super::*;
use crate::{StartAgentTask, StartTarget, profile::Hooks, title::auto_title};
use devbox_protocol::Fail;

pub(super) fn start(request_id: &str, target: StartTarget) -> StartAgentTask {
    StartAgentTask {
        request_id: request_id.into(),
        target,
        title: Some("owned".into()),
        profile: "claude".into(),
        prompt: String::new(),
        mode: Default::default(),
        settings: None,
        trust: None,
        handover: false,
        confirm_folder_settings: false,
        delegation: None,
    }
}

pub(super) fn worktree(project: &str) -> StartTarget {
    StartTarget::Worktree {
        project_id: project.into(),
        base_branch: Some("main".into()),
        branch: None,
    }
}

fn in_project(project: &str) -> StartTarget {
    StartTarget::Project {
        project_id: project.into(),
    }
}

/// A daemon started again on the same database, with these profiles.
fn restarted(f: &Fixture, profiles: Vec<ToolProfile>) -> Arc<AgentsService> {
    Arc::new(AgentsService::new(
        f.svc.db.clone(),
        f.svc.hub.clone(),
        f.svc.paths.clone(),
        f.svc.projects.clone(),
        f.svc.terminal.clone(),
        profiles,
        crate::AgentRuntime {
            mask: std::sync::Arc::new(|text| Box::pin(async move { Some(text) })),
            devbox_bin: "/owned/devbox".into(),
            use_scope: false,
            cleanup_after_close: false,
            shell: f.svc.shell.clone(),
            lookups: Arc::new(crate::command_path::LookupCache::stopped()),
            conversations: Default::default(),
        },
    ))
}

/// How many tasks (closed ones too) and terminals there are.
pub(super) async fn counts(f: &Fixture) -> (usize, usize) {
    let tasks = f
        .svc
        .db
        .read(|tx| store::list(tx, i64::MIN))
        .await
        .expect("tasks");
    let terminals = f.svc.terminal.tmux().list().await.expect("terminals");
    (tasks.len(), terminals.len())
}

/// Another registered project; a Git repository when `git_init`.
async fn register(f: &Fixture, name: &str, git_init: bool) -> (PathBuf, String) {
    let folder = f.root.path().join(name);
    fs::create_dir(&folder).expect("project folder");
    if git_init {
        git(&folder, &["init", "-b", "main"]);
    }
    let project = f
        .svc
        .projects
        .add(devbox_projects::AddProject {
            path: folder.to_string_lossy().into_owned(),
        })
        .await
        .expect("register")
        .id;
    (folder, project)
}

#[tokio::test]
async fn the_same_request_returns_the_same_task_after_a_restart_and_after_it_ended() {
    let mut f = Fixture::new().await;
    let request = start("req-1", worktree(&f.project));
    let lookup = request.clone();
    assert!(
        f.svc
            .started(lookup.clone())
            .await
            .expect("before")
            .is_none()
    );
    let first = f.svc.start(request.clone()).await.expect("start");
    assert_eq!(
        f.svc
            .started(lookup)
            .await
            .expect("committed")
            .map(|hit| hit.id),
        Some(first.id.clone())
    );
    f.drain().await;
    let made = counts(&f).await;

    f.svc = restarted(&f, vec![]);
    let again = f.svc.start(request.clone()).await.expect("after a restart");
    assert_eq!(again.id, first.id);
    assert_eq!(counts(&f).await, made);

    f.svc
        .update(&first.id, |task| {
            task.closed_ms = Some(now_ms());
            apply_event(
                task,
                &AgentEvent::Closed {
                    how: crate::state::CloseHow::Archived,
                },
                now_ms(),
            )
        })
        .await
        .expect("close");
    let closed = f.svc.start(request).await.expect("after it ended");
    assert_eq!(closed.id, first.id);
    assert_eq!(closed.state, AgentState::Closed);
    f.drain().await;
    assert_eq!(counts(&f).await, made);
}

#[tokio::test]
async fn the_same_request_with_other_content_is_refused_with_the_first_title() {
    let f = Fixture::new().await;
    let request = start("req-1", worktree(&f.project));
    let first = f.svc.start(request.clone()).await.expect("start");
    // The answer names the task as it is called now.
    f.svc
        .set_title(crate::SetAgentTitle {
            id: first.id,
            title: "renamed".into(),
            expect: crate::TitleExpect {
                title: "owned".into(),
            },
        })
        .await
        .expect("rename");
    let changed = [
        StartAgentTask {
            target: in_project(&f.project),
            ..request.clone()
        },
        StartAgentTask {
            title: None,
            ..request.clone()
        },
        StartAgentTask {
            profile: "codex".into(),
            ..request.clone()
        },
        StartAgentTask {
            prompt: "other".into(),
            ..request.clone()
        },
    ];
    for other in changed {
        let refused = f.svc.start(other).await;
        assert!(
            matches!(&refused, Err(Fail::Domain(AgentsError::RequestReused { title })) if title == "renamed"),
            "{refused:?}"
        );
    }
    f.drain().await;
    assert_eq!(counts(&f).await.0, 1);
}

#[tokio::test]
async fn two_connections_with_one_request_make_one_task() {
    let f = Fixture::new().await;
    let request = start("req-1", worktree(&f.project));
    let (a, b) = tokio::join!(f.svc.start(request.clone()), f.svc.start(request));
    let (a, b) = (a.expect("first"), b.expect("second"));
    assert_eq!(a.id, b.id);
    f.drain().await;
    assert_eq!(counts(&f).await, (1, 1));
    let folders = fs::read_dir(f.root.path().join("project-agents")).expect("work folders");
    assert_eq!(folders.count(), 1);
}

#[tokio::test]
async fn a_retry_needs_no_project_trust_or_profile() {
    let mut f = Fixture::new().await;
    let custom = ToolProfile {
        id: "mine".into(),
        label: "Mine".into(),
        command: "mine".into(),
        hooks: Hooks::None,
        waiting_patterns: vec![],
        prompt_arg: None,
        acp: None,
    };
    f.svc = restarted(&f, vec![custom]);
    let request = StartAgentTask {
        profile: "mine".into(),
        ..start("req-1", in_project(&f.project))
    };
    let first = f.svc.start(request.clone()).await.expect("start");
    f.drain().await;

    // A setup command nobody approved, and no such profile any more.
    fs::create_dir_all(f.repo.join(".devbox")).expect("config folder");
    fs::write(
        f.repo.join(".devbox/devbox.toml"),
        "[agent]\nsetup=['true']\n",
    )
    .expect("config");
    f.svc = restarted(&f, vec![]);
    let refused = f
        .svc
        .start(StartAgentTask {
            request_id: "req-2".into(),
            ..request.clone()
        })
        .await;
    assert!(
        matches!(
            &refused,
            Err(Fail::Domain(AgentsError::ProjectTrustRequired { .. }))
        ),
        "{refused:?}"
    );
    let again = f.svc.start(request).await.expect("retry");
    assert_eq!(again.id, first.id);
}

#[tokio::test]
async fn a_restart_during_preparation_answers_the_failed_task() {
    let mut f = Fixture::new().await;
    let request = start("req-1", in_project(&f.project));
    let first = f.svc.start(request.clone()).await.expect("start");
    f.drain().await;
    // As the first daemon left it: reserved, with no terminal published yet.
    let mut interrupted = f.svc.get(&first.id).await.expect("task");
    interrupted.state = AgentState::Preparing;
    interrupted.terminal_id = None;
    f.svc
        .db
        .write(move |tx| store::put(tx, &interrupted))
        .await
        .expect("interrupted preparation");

    f.svc = restarted(&f, vec![]);
    f.svc.reconcile().await.expect("restart reconcile");
    let again = f.svc.start(request).await.expect("retry");
    assert_eq!(again.id, first.id);
    assert_eq!(again.state, AgentState::Failed);
    f.drain().await;
    assert_eq!(counts(&f).await.0, 1);
}

#[tokio::test]
async fn a_project_without_git_or_without_a_commit_starts_without_a_base() {
    let f = Fixture::new().await;
    let (plain, without_git) = register(&f, "plain", false).await;
    let (_, unborn) = register(&f, "unborn", true).await;
    let mut started = vec![];
    for (request, project) in [("req-1", without_git), ("req-2", unborn)] {
        let task = f
            .svc
            .start(start(request, in_project(&project)))
            .await
            .expect("start");
        assert_eq!(task.base_branch, None);
        assert_eq!(task.branch, None);
        assert_eq!(task.location, TaskLocation::Project);
        assert_eq!(task.project_id.as_deref(), Some(project.as_str()));
        started.push(task.id);
    }
    f.drain().await;
    for id in started {
        let task = f.svc.get(&id).await.expect("task");
        assert_ne!(task.state, AgentState::Failed, "{:?}", task.reason);
    }
    assert!(!plain.join(".git").exists());
}

#[tokio::test]
async fn a_detached_project_is_still_refused() {
    let f = Fixture::new().await;
    git(&f.repo, &["checkout", "--detach"]);
    let refused = f.svc.start(start("req-1", in_project(&f.project))).await;
    assert!(
        matches!(&refused, Err(Fail::Domain(AgentsError::InvalidInput))),
        "{refused:?}"
    );
    assert_eq!(counts(&f).await.0, 0);
}

#[tokio::test]
async fn a_worktree_start_matches_create() {
    let f = Fixture::new().await;
    let (second, other) = register(&f, "second", true).await;
    for (key, value) in [
        ("user.name", "fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgSign", "false"),
    ] {
        git(&second, &["config", key, value]);
    }
    git(&second, &["commit", "--allow-empty", "-m", "fixture"]);
    let created = f.svc.create(f.request()).await.expect("create");
    let started = f
        .svc
        .start(start("req-1", worktree(&other)))
        .await
        .expect("start");
    let comparable = |task: &AgentTask| {
        let mut value = serde_json::to_value(task).expect("task");
        for key in [
            "id",
            "projectId",
            "port",
            "createdMs",
            "updatedMs",
            "workdir",
            "worktreePath",
        ] {
            value.as_object_mut().expect("record").remove(key);
        }
        value
    };
    assert_eq!(comparable(&started), comparable(&created));
    f.drain().await;
}

#[tokio::test]
async fn titles_come_from_the_instruction() {
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 23)
        .and_then(|day| day.and_hms_opt(14, 5, 0))
        .expect("time");
    let token = format!("ghp_{}", "a".repeat(36));
    let fallback = "Claude Code 2026-12-23 14:05";
    let long = "가".repeat(61);
    let cut = format!("{}…", "가".repeat(59));
    let sixty = "a".repeat(60);
    for (prompt, title) in [
        (
            "\n\n  로그인   오류를\t고쳐 줘  \n둘째 줄".to_owned(),
            "로그인 오류를 고쳐 줘",
        ),
        (format!("use {token} to deploy"), "use [REDACTED] to deploy"),
        (format!("{token}\n배포해 줘"), "배포해 줘"),
        (String::new(), fallback),
        ("---\n***".to_owned(), fallback),
        (
            "배포해 줘\n-----BEGIN RSA PRIVATE KEY-----\nabc".to_owned(),
            fallback,
        ),
        (long, cut.as_str()),
        (sixty.clone(), sixty.as_str()),
    ] {
        assert_eq!(auto_title(&prompt, "Claude Code", now), title, "{prompt:?}");
    }

    // A start without a title names the task and its branch this way.
    let f = Fixture::new().await;
    let task = f
        .svc
        .start(StartAgentTask {
            title: Some("  ".into()),
            prompt: format!("use {token} to deploy"),
            ..start("req-1", worktree(&f.project))
        })
        .await
        .expect("start");
    assert_eq!(task.title, "use [REDACTED] to deploy");
    assert_eq!(task.branch.as_deref(), Some("agent/use-redacted-to-deploy"));
    f.drain().await;
}

/// Two services have a lock each, so both pass the look-up before their checks and only the one
/// inside the write transaction can keep the request to one task.
#[tokio::test]
async fn one_request_to_two_services_leaves_one_task_and_one_folder() {
    let f = Fixture::new().await;
    let other = restarted(&f, vec![]);
    let request = start("req-1", StartTarget::Managed { project_id: None });
    let (a, b) = tokio::join!(f.svc.start(request.clone()), other.start(request));
    assert_eq!(a.expect("first").id, b.expect("second").id);
    f.drain().await;
    other.shutdown().await;
    assert_eq!(counts(&f).await.0, 1);
    let folders = fs::read_dir(&f.svc.paths.work_dir).expect("task folders");
    assert_eq!(folders.count(), 1);
}

/// No request can ask for this much: `start` refuses the instruction first. This calls past that
/// limit to reach the refusal that comes after the folder was made.
#[tokio::test]
async fn a_task_too_large_to_store_takes_its_folder_away() {
    let f = Fixture::new().await;
    let large = crate::start_task::Start {
        handover: false,
        trust: None,
        delegation: None,
        chat: None,
        title: Some("large".into()),
        prompt: "x".repeat(crate::limits::TASK_BYTES),
        profile_id: "claude".into(),
        request: ("req-1".into(), "hash".into()),
        carried: None,
    };
    let refused = f.svc.start_in_folder(large, None, None).await;
    assert!(
        matches!(
            &refused,
            Err(Fail::Domain(AgentsError::InputTooLarge { limit_bytes }))
                if *limit_bytes as usize == crate::limits::TASK_BYTES
        ),
        "{refused:?}"
    );
    assert_eq!(counts(&f).await.0, 0);
    let folders = fs::read_dir(&f.svc.paths.work_dir).expect("the root stays");
    assert_eq!(folders.count(), 0);
}

/// A request without a mode and settings is the same request as one an earlier version made.
#[test]
fn a_request_without_a_mode_hashes_as_before() {
    let request = start("r", StartTarget::Managed { project_id: None });
    let before = serde_json::to_vec(&(
        &request.target,
        &request.title,
        &request.profile,
        &request.prompt,
    ))
    .expect("encode");
    assert_eq!(
        crate::start_task::content_hash(&request).expect("hash"),
        format!(
            "{:x}",
            sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(before))
        )
    );
    let chat = StartAgentTask {
        mode: AgentMode::Chat,
        ..request.clone()
    };
    assert_ne!(
        crate::start_task::content_hash(&chat).expect("hash"),
        crate::start_task::content_hash(&request).expect("hash")
    );
}

#[tokio::test]
async fn handovers_refuse_redirects_and_require_separate_terminal_consent() {
    let f = Fixture::new().await;
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.command.push_str(" --resume previous");
    let svc = restarted(&f, vec![profile]);
    let profiles = svc.profiles();
    assert!(profiles.handover_blocked.contains(&"claude".to_owned()));
    assert!(
        profiles
            .terminal_folder_warning
            .contains(&"codex".to_owned())
    );
    let mut request = start("handover", StartTarget::Managed { project_id: None });
    request.handover = true;
    assert!(matches!(
        svc.start(request.clone()).await,
        Err(Fail::Domain(AgentsError::HandoverBlocked {}))
    ));
    request.profile = "codex".into();
    assert!(matches!(
        svc.start(request).await,
        Err(Fail::Domain(AgentsError::ConfirmFolderSettings {}))
    ));
    assert_eq!(counts(&f).await, (0, 0));
}

#[tokio::test]
async fn a_handover_rechecks_the_exact_folder() {
    let f = Fixture::new().await;
    let here = f.root.path().join("here");
    std::os::unix::fs::symlink(f.root.path(), &here).expect("link");
    let mut request = start(
        "handover",
        StartTarget::Directory {
            path: here.display().to_string(),
            project_id: None,
        },
    );
    request.handover = true;
    assert!(matches!(
        f.svc.start(request).await,
        Err(Fail::Domain(AgentsError::PastUnavailable {
            reason: crate::PastReason::FolderGone
        }))
    ));
    assert_eq!(counts(&f).await, (0, 0));
}

#[tokio::test]
async fn claude_cannot_exclude_a_named_project_mcp_file_in_a_terminal() {
    let f = Fixture::new().await;
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.command.push_str(" --mcp-config tools.json");
    let svc = restarted(&f, vec![profile]);
    assert!(
        svc.profiles()
            .terminal_folder_warning
            .contains(&"claude".to_owned())
    );
    let mut request = start("mcp", StartTarget::Managed { project_id: None });
    request.handover = true;
    assert!(matches!(
        svc.start(request).await,
        Err(Fail::Domain(AgentsError::ConfirmFolderSettings {}))
    ));
    assert_eq!(counts(&f).await, (0, 0));
}

#[tokio::test]
async fn a_damaged_closed_row_reserves_its_branch_without_stopping_other_starts() {
    let f = Fixture::new().await;
    let project = f.project.clone();
    f.svc
        .db
        .write(move |tx| {
            let mut task =
                crate::chat::test_fixture::task("broken", "cli", crate::state::AgentState::Closed);
            task.project_id = Some(project);
            task.closed_ms = Some(1);
            task.branch = Some("agent/occupied".into());
            store::put(tx, &task)?;
            tx.execute(
                "UPDATE agents_tasks SET body=json_set(body,'$.id','another') WHERE id='broken'",
                [],
            )
        })
        .await
        .expect("owned damage");
    assert!(f.svc.get("broken").await.is_err());
    f.svc
        .start(start("fresh", StartTarget::Managed { project_id: None }))
        .await
        .expect("unrelated start");
    let mut reserved = worktree(&f.project);
    if let StartTarget::Worktree { branch, .. } = &mut reserved {
        *branch = Some("occupied".into());
    }
    assert!(f.svc.start(start("occupied", reserved)).await.is_err());
    f.drain().await;
}

#[tokio::test]
async fn a_start_lookup_compares_the_exact_attempt_before_releasing_a_draft() {
    let f = Fixture::new().await;
    let first = start("lost", StartTarget::Managed { project_id: None });
    let task = f.svc.start(first.clone()).await.expect("start");
    for (prompt, same) in [("", true), ("edited", false)] {
        let mut submitted = first.clone();
        submitted.prompt = prompt.into();
        let params = serde_json::from_value(serde_json::to_value(submitted).expect("serialize"))
            .expect("lookup");
        let answer = f.svc.started(params).await.expect("read");
        assert_eq!(
            serde_json::to_value(answer).expect("result"),
            serde_json::json!({"id":task.id,"same":same})
        );
    }
    f.drain().await;
}

#[test]
fn a_chat_without_delegation_keeps_its_hash() {
    use sha2::{Digest, Sha256};
    let mut chat = start("same", StartTarget::Managed { project_id: None });
    chat.mode = AgentMode::Chat;
    let before = (&chat.target, &chat.title, &chat.profile, &chat.prompt);
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(before, chat.mode, &chat.settings)).expect("json"))
    );
    assert_eq!(crate::start_task::content_hash(&chat).expect("chat"), hash);
    let mut given = serde_json::to_value(&chat).expect("request");
    given["delegation"] = serde_json::json!([]);
    let with = serde_json::from_value(given).expect("start accepts the delegation field");
    assert_ne!(
        crate::start_task::content_hash(&with).expect("delegation"),
        hash
    );
}
