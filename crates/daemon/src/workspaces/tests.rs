use super::*;
use devbox_core::Instance;
use devbox_protocol::message::ClientKind;
use std::{path::Path, sync::Arc};

#[test]
fn only_an_app_can_inspect_register_and_prepare_related_repositories() {
    let instance = Instance::parse("prod").expect("production channel");
    for client in [ClientKind::Cli, ClientKind::Mcp, ClientKind::Dev] {
        for name in [
            "workspaces.list",
            "workspaces.status",
            "workspaces.save",
            "workspaces.prepare",
            "workspaces.remove",
        ] {
            assert!(!crate::app_only::allowed(name, 1, Some(client), &instance));
            assert!(crate::app_only::allowed(
                name,
                1,
                Some(ClientKind::App),
                &instance
            ));
        }
        assert!(!crate::app_only::subscribes(
            "workspaces.changed",
            1,
            Some(client),
            &instance
        ));
    }
}

fn git(folder: &Path, args: &[&str]) {
    let command = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", folder.parent().expect("owned home"))
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .expect("git");
    assert!(command.status.success(), "{args:?}");
}
struct Sample {
    home: tempfile::TempDir,
    s: Arc<Services>,
    draft: WorkspaceDraft,
}
async fn fixture() -> Sample {
    let home = tempfile::tempdir().expect("owned home");
    let s = crate::build_services_for_test(home.path());
    let mut members = Vec::new();
    for name in ["backend", "frontend"] {
        let folder = home.path().join(name);
        std::fs::create_dir(&folder).expect("owned project");
        git(&folder, &["init", "--template=", "-q", "-b", "main"]);
        git(&folder, &["commit", "-qm", "base", "--allow-empty"]);
        let p = s
            .projects
            .add(devbox_projects::AddProject {
                path: folder.display().to_string(),
            })
            .await
            .expect("registration");
        members.push(WorkspaceAssignment {
            project_id: p.id,
            mode: WorkspaceMode::Chat,
            base_branch: "main".into(),
            role: name.into(),
            profile: "codex".into(),
            task: None,
        });
    }
    Sample {
        home,
        s,
        draft: WorkspaceDraft {
            id: uuid::Uuid::new_v4().to_string(),
            name: "feature".into(),
            expect: 0,
            members,
            plan: vec![WorkspaceStep {
                text: "contract".into(),
                done: false,
            }],
        },
    }
}

#[derive(Default)]
struct Fake {
    calls: Vec<(String, String)>,
    outcomes: Vec<Outcome>,
}
impl Starter for Fake {
    async fn start(
        &mut self,
        s: &Services,
        id: &str,
        request: StartAgentTask,
        bound: StartBinding,
    ) -> Outcome {
        let (ws, _) = s
            .projects
            .workspace(id)
            .await
            .expect("precommitted workspace");
        let member = ws
            .members
            .iter()
            .find(|m| m.request.as_ref() == Some(&request.request_id))
            .expect("durable claim before launch");
        assert_eq!(member.issue, Some(WorkspaceIssue::Unconfirmed));
        assert_eq!(bound.base().len(), 40);
        assert!(
            request.prompt.is_empty() && request.trust.is_none() && request.delegation.is_none()
        );
        assert!(
            matches!(request.target, StartTarget::Worktree{ref project_id,..} if project_id==&member.project_id)
        );
        let outcome = self.outcomes.remove(0);
        if let Outcome::Started(task) = &outcome {
            reserved(s, &request, task, true).await;
        }
        self.calls
            .push((member.project_id.clone(), request.request_id));
        outcome
    }
}
fn action(status: &WorkspaceStatus, projects: &[&str]) -> WorkspaceAction {
    WorkspaceAction {
        id: status.workspace.id.clone(),
        expect: status.expect.clone(),
        projects: projects.iter().map(|x| x.to_string()).collect(),
    }
}
#[tokio::test]
async fn partial_start_retains_the_first_receipt_and_retries_only_the_second() {
    let f = fixture().await;
    let ws = save(&f.s, f.draft).await.expect("workspace");
    let a = ws.members[0].project_id.clone();
    let b = ws.members[1].project_id.clone();
    let initial = status(&f.s, &ws.id).await.expect("preflight");
    let both = action(&initial, &[&a, &b]);
    let mut fake = Fake {
        outcomes: vec![
            Outcome::Started("owned-first".into()),
            Outcome::Refused(WorkspaceIssue::Rejected),
            Outcome::Unconfirmed,
        ],
        ..Fake::default()
    };
    let next = run(&f.s, both.clone(), &mut fake).await.expect("partial");
    assert_eq!(
        next.workspace.members[0].task.as_deref(),
        Some("owned-first")
    );
    assert_eq!(
        next.workspace.members[1].issue,
        Some(WorkspaceIssue::Rejected)
    );
    assert!(run(&f.s, both, &mut fake).await.is_err());
    assert!(run(&f.s, action(&next, &[&a]), &mut fake).await.is_err());
    let retry = run(&f.s, action(&next, &[&b]), &mut fake)
        .await
        .expect("retry");
    assert_eq!(retry.workspace.members[0], next.workspace.members[0]);
    assert_eq!(fake.calls.len(), 3);
    assert_eq!(fake.calls[2].0, b);
    assert_ne!(fake.calls[1].1, fake.calls[2].1);
    assert_eq!(retry.members[1].issue, Some(WorkspaceIssue::Unconfirmed));
    assert!(run(&f.s, action(&retry, &[&b]), &mut fake).await.is_err());
    assert_eq!(fake.calls.len(), 3);
    let before = f.home.path().join("backend/user.txt");
    std::fs::write(&before, "keep").expect("owned change");
    remove(
        &f.s,
        WorkspaceDelete {
            id: ws.id,
            expect: retry.workspace.version,
        },
    )
    .await
    .expect("detach");
    assert_eq!(std::fs::read_to_string(&before).expect("preserved"), "keep");
    assert!(f.s.projects.get(&a).await.expect("project").is_some());
}
#[tokio::test]
async fn any_moved_head_breaks_the_preview_even_before_the_first_start() {
    let f = fixture().await;
    let ws = save(&f.s, f.draft).await.expect("saved");
    let first = status(&f.s, &ws.id).await.expect("checked");
    let a = &ws.members[0].project_id;
    let mut fake = Fake::default();
    for invalid in [vec![], vec![a.as_str(), a], vec!["unknown"]] {
        assert!(
            run(&f.s, action(&first, &invalid), &mut fake)
                .await
                .is_err()
        );
    }
    let prepared = launch(&ws.members[1], "one".into());
    let old = f.s.agents.bind_start(&prepared).await.expect("preview");
    git(
        &f.home.path().join("frontend"),
        &["commit", "-qm", "changed", "--allow-empty"],
    );
    assert!(run(&f.s, action(&first, &[a]), &mut fake).await.is_err());
    assert!(!old.agrees(&f.s.agents, &prepared).await);
    assert!(fake.calls.is_empty());
    let checked = status(&f.s, &ws.id).await.expect("checked again");
    assert_ne!(first.expect, checked.expect);
    assert_eq!(checked.workspace.version, ws.version);
}
#[tokio::test]
async fn detached_tasks_foreign_profiles_and_untrusted_setup_are_not_implicitly_started() {
    let mut f = fixture().await;
    f.draft.members[1].task = Some("unrelated".into());
    assert!(save(&f.s, f.draft.clone()).await.is_err());
    f.draft.members[1].task = None;
    f.draft.members[1].profile = "unknown-tool".into();
    assert!(save(&f.s, f.draft.clone()).await.is_err());
    f.draft.members[1].profile = "codex".into();
    let ws = save(&f.s, f.draft).await.expect("saved");
    let checked = status(&f.s, &ws.id).await.expect("fresh");
    let p = launch(&ws.members[0], "one".into());
    let bound = f.s.agents.bind_start(&p).await.expect("exact");
    let mut other = p.clone();
    other.prompt = "never approved".into();
    assert!(!bound.agrees(&f.s.agents, &other).await);
    let project = f.home.path().join("backend");
    std::fs::create_dir_all(project.join(".devbox")).expect("config dir");
    std::fs::write(
        project.join(".devbox/devbox.toml"),
        "[agent]\nsetup = ['false']\n",
    )
    .expect("change");
    let latest = status(&f.s, &ws.id)
        .await
        .expect("preflight after setup change");
    assert_ne!(latest.expect, checked.expect);
    assert_eq!(latest.members[0].issue, Some(WorkspaceIssue::Untrusted));
    assert!(!bound.agrees(&f.s.agents, &p).await);
    let mut fake = Fake::default();
    assert!(
        run(
            &f.s,
            action(&latest, &[&ws.members[0].project_id]),
            &mut fake
        )
        .await
        .is_err()
    );
    assert!(fake.calls.is_empty());
}

#[tokio::test]
async fn a_folder_question_on_the_second_project_prevents_all_selected_reservations() {
    let f = fixture().await;
    let ws = save(&f.s, f.draft).await.expect("saved");
    let path = f.home.path().join("frontend/.codex");
    std::fs::create_dir_all(&path).expect("owned");
    std::fs::write(path.join("config.toml"), "[features]\n").expect("folder settings");
    let found = status(&f.s, &ws.id).await.expect("folder preview");
    assert_eq!(found.members[1].issue, Some(WorkspaceIssue::Untrusted));
    let mut fake = Fake::default();
    let action = action(
        &found,
        &[&ws.members[0].project_id, &ws.members[1].project_id],
    );
    assert!(run(&f.s, action, &mut fake).await.is_err());
    assert!(fake.calls.is_empty());
    let (row, _) = f.s.projects.workspace(&ws.id).await.expect("unchanged");
    assert_eq!(row, ws);
}

// Seed only a real task row and the exact ordinary agents.start receipt. Deliberately
// do not issue a new OS process: this is the interval after reservation and before reply.
async fn reserved(s: &Services, p: &StartAgentTask, task_id: &str, same: bool) {
    use sha2::{Digest, Sha256};
    let StartTarget::Worktree { project_id, .. } = &p.target else {
        panic!("worktree")
    };
    let before = (&p.target, &p.title, &p.profile, &p.prompt);
    let hash = if same {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(before, p.mode, &p.settings)).expect("hash"))
        )
    } else {
        "old-request".into()
    };
    let task: AgentTask = serde_json::from_value(serde_json::json!({
        "id":task_id,"projectId":project_id,"mode":"chat","profile":p.profile,
        "title":p.title,"baseBranch":"main","branch":"agent/one","location":"worktree",
        "worktreePath":"/absent/owned","workdir":"/absent/owned","state":"preparing","port":20001,
        "prompt":"","followUps":[],"createdMs":1,"updatedMs":1
    }))
    .expect("typed task fixture");
    let request = p.request_id.clone();
    s.db.write(move |tx| {
        devbox_agents::store::put(tx, &task)?;
        tx.execute(
            "UPDATE agents_tasks SET request_id=?2,request_hash=?3 WHERE id=?1",
            [task.id, request, hash],
        )?;
        Ok(())
    })
    .await
    .expect("task receipt");
}

#[tokio::test]
async fn reservation_survives_a_lost_workspace_reply_but_a_mismatched_hash_is_unconfirmed() {
    let f = fixture().await;
    let ws = save(&f.s, f.draft).await.expect("saved");
    let claims = ws
        .members
        .iter()
        .map(|m| (m.project_id.clone(), uuid::Uuid::new_v4().to_string()))
        .collect();
    let claimed =
        f.s.projects
            .workspace_claim(&ws.id, ws.version, claims)
            .await
            .expect("claims");
    for (i, member) in claimed.members.iter().enumerate() {
        let input = launch(member, member.request.clone().expect("pending"));
        reserved(&f.s, &input, &format!("owned-{i}"), i == 0).await;
    }
    let recovered = status(&f.s, &ws.id).await.expect("status");
    assert_eq!(recovered.members[0].task.as_deref(), Some("owned-0"));
    assert_eq!(recovered.members[0].issue, Some(WorkspaceIssue::Readying));
    assert_eq!(recovered.members[1].task, None);
    assert_eq!(
        recovered.members[1].issue,
        Some(WorkspaceIssue::Unconfirmed)
    );
    let mut fake = Fake::default();
    for m in &ws.members {
        assert!(
            run(&f.s, action(&recovered, &[&m.project_id]), &mut fake)
                .await
                .is_err()
        );
    }
    assert!(fake.calls.is_empty());
    assert_eq!(
        f.s.projects.workspace(&ws.id).await.expect("unchanged").0,
        claimed
    );
}

#[tokio::test]
async fn recovered_preparing_task_can_be_confirmed_but_not_replaced() {
    let f = fixture().await;
    let mut draft = f.draft;
    let ws = save(&f.s, draft.clone()).await.expect("saved");
    let key = uuid::Uuid::new_v4().to_string();
    let claim =
        f.s.projects
            .workspace_claim(
                &ws.id,
                ws.version,
                vec![(ws.members[0].project_id.clone(), key.clone())],
            )
            .await
            .expect("claimed");
    let input = launch(&claim.members[0], key);
    reserved(&f.s, &input, "reserved", true).await;
    draft.expect = claim.version;
    draft.members[0].task = Some("reserved".into());
    let saved = save(&f.s, draft.clone()).await.expect("acknowledge");
    draft.expect = saved.version;
    draft.members[0].task = None;
    assert!(matches!(
        save(&f.s, draft).await,
        Err(Fail::Domain(WorkspaceError::NotReady))
    ));
    assert_eq!(
        f.s.projects
            .workspace(&ws.id)
            .await
            .expect("still attached")
            .0,
        saved
    );
}

#[tokio::test]
async fn a_same_length_copy_list_change_is_bound_to_the_exact_trust_preview() {
    let f = fixture().await;
    let ws = save(&f.s, f.draft).await.expect("saved");
    let config = f.home.path().join("backend/.devbox");
    std::fs::create_dir_all(&config).expect("config dir");
    let write = |name: &str| {
        std::fs::write(
            config.join("devbox.toml"),
            format!("[agent]\ncopy=['{name}']\n"),
        )
        .expect("owned configuration")
    };
    write("one.txt");
    let before = status(&f.s, &ws.id).await.expect("preview");
    write("two.txt");
    let after = status(&f.s, &ws.id).await.expect("changed");
    assert_eq!(before.members[0].copy_count, 1);
    assert_eq!(after.members[0].copy_count, 1);
    assert_ne!(
        before.members[0].config_digest,
        after.members[0].config_digest
    );
    assert_ne!(before.expect, after.expect);
}
