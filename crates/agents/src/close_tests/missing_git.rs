use super::*;

fn commit_outer_repo(f: &Fixture) {
    let outer = f.root.path();
    git(outer, &["init", "-q", "-b", "main"]);
    git(
        outer,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--no-gpg-sign",
            "--allow-empty",
            "-qm",
            "outer",
        ],
    );
}

async fn project_task(f: &Fixture) -> AgentTask {
    let mut task = seed(f, "project", &f.repo, "exit:0\n").await;
    task.base_branch = Some("main".into());
    let row = task.clone();
    f.svc
        .db
        .write(move |tx| store::put(tx, &row))
        .await
        .expect("project task");
    task
}

#[tokio::test]
async fn a_project_in_a_repository_subfolder_still_requires_review() {
    let f = Fixture::new().await;
    commit_outer_repo(&f);
    fs::rename(f.repo.join(".git"), f.root.path().join("old-git")).expect("move metadata");
    let task = project_task(&f).await;
    let review = f.svc.discard_check(&task.id).await.expect("project review");
    assert_eq!(
        review.head_oid,
        devbox_git::run::resolve(f.root.path(), "HEAD")
            .await
            .expect("outer HEAD")
    );
    assert!(matches!(
        end(&f, &task.id, false).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    assert_eq!(sessions(&f).await.len(), 1);
}

async fn cannot_compare(missing: bool) {
    let f = Fixture::new().await;
    let task = project_task(&f).await;
    // Preserve the whole fixture repository, including its branch and commit history.
    let original = f.root.path().join("previous-git");
    fs::rename(f.repo.join(".git"), &original).expect("move fixture metadata");
    if !missing {
        git(&f.repo, &["init", "-q", "-b", "main"]);
    }
    fs::write(f.repo.join("kept"), "unsaved work").expect("file");
    let asked = f.svc.discard_check(&task.id).await;
    assert!(
        matches!(&asked, Err(Fail::Domain(AgentsError::NoBaseBranch))),
        "{asked:?}"
    );
    assert_eq!(
        f.svc.get(&task.id).await.expect("still open").state,
        task.state
    );
    assert_ended(&end(&f, &task.id, false).await.expect("end session only"));
    assert_eq!(
        fs::read_to_string(f.repo.join("kept")).expect("surviving file"),
        "unsaved work"
    );
    assert_eq!(f.repo.join(".git").is_dir(), !missing);
    assert!(original.is_dir());
}

#[tokio::test]
async fn project_missing_git_ends_without_cleanup() {
    cannot_compare(true).await;
}

#[tokio::test]
async fn project_without_head_ends_without_cleanup() {
    cannot_compare(false).await;
}

async fn owned_checkout(f: &Fixture) -> PathBuf {
    let work = crate::plan::worktree_dir(&f.repo, "owned").expect("path");
    fs::create_dir_all(work.parent().expect("parent")).expect("folder");
    git(
        &f.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "agent/owned",
            work.to_str().expect("utf8"),
            "main",
        ],
    );
    let mut task = seed(f, "worktree", &work, "exit:0\n").await;
    task.project_id = Some(f.project.clone());
    task.branch = Some("agent/owned".into());
    task.worktree_path = Some(task.workdir.clone());
    task.base_branch = Some("main".into());
    f.svc
        .db
        .write(move |tx| {
            store::put(tx, &task)?;
            let mut binding = store::binding(tx, &task.id)?.expect("binding");
            binding.resources = crate::tracker::Resources::Owned;
            store::put_binding(tx, &task.id, &binding)
        })
        .await
        .expect("owner");
    fs::write(work.join("kept"), "offline edit").expect("edit");
    work
}

fn missing_git_confirmation() -> CloseAgent {
    serde_json::from_value(serde_json::json!({
        "id": SEEDED, "stopRunning": false, "missingGit": true
    }))
    .expect("confirmed missing history in an existing worktree")
}

#[tokio::test]
async fn missing_git_confirmation_does_not_cover_a_vanished_worktree() {
    let f = Fixture::new().await;
    let work = owned_checkout(&f).await;
    fs::rename(work.join(".git"), f.root.path().join("old-link")).expect("move marker");
    assert!(matches!(
        f.svc.discard_check(SEEDED).await,
        Err(Fail::Domain(AgentsError::NoBaseBranch))
    ));
    fs::rename(&work, f.root.path().join("moved")).expect("move folder");
    assert!(matches!(
        f.svc.discard_check(SEEDED).await,
        Err(Fail::Domain(AgentsError::WorktreeGone))
    ));
    assert!(matches!(
        f.svc.close(missing_git_confirmation()).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    assert_eq!(sessions(&f).await.len(), 1);
}

#[tokio::test]
async fn an_unborn_project_head_does_not_skip_review_of_a_healthy_checkout() {
    let f = Fixture::new().await;
    owned_checkout(&f).await;
    git(&f.repo, &["checkout", "--orphan", "empty", "-q"]);
    assert!(f.svc.discard_check(SEEDED).await.is_ok());
    assert!(matches!(
        f.svc.close(missing_git_confirmation()).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    assert_eq!(sessions(&f).await.len(), 1);
}

#[tokio::test]
async fn a_replacement_repository_does_not_prove_an_owned_unborn_worktree() {
    let f = Fixture::new().await;
    let work = owned_checkout(&f).await;
    fs::rename(work.join(".git"), f.root.path().join("original-link")).expect("relocate gitfile");
    git(&work, &["init", "-q", "-b", "unrelated"]);
    assert!(matches!(
        f.svc.close(missing_git_confirmation()).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    assert_eq!(sessions(&f).await.len(), 1);
    assert!(work.join("kept").is_file());
}

#[tokio::test]
async fn a_missing_gitfile_confirmation_expires_when_the_checkout_changes() {
    let f = Fixture::new().await;
    commit_outer_repo(&f);
    let work = owned_checkout(&f).await;
    let marker = work.join(".git");
    let saved = f.root.path().join("old-link");
    fs::rename(&marker, &saved).expect("move marker");
    assert!(matches!(
        f.svc.discard_check(SEEDED).await,
        Err(Fail::Domain(AgentsError::NoBaseBranch))
    ));
    let refused = async || {
        assert!(matches!(
            f.svc.close(missing_git_confirmation()).await,
            Err(Fail::Domain(AgentsError::CloseUnavailable))
        ));
        assert_eq!(sessions(&f).await.len(), 1);
        assert!(work.join("kept").is_file());
    };
    fs::rename(&saved, &marker).expect("restore marker");
    refused().await;
    fs::rename(&marker, &saved).expect("move marker again");
    std::os::unix::fs::symlink("absent", &marker).expect("dangling marker");
    refused().await;
    fs::remove_file(&marker).expect("unlink marker");
    // A bare repository occupies the checkout itself without a .git entry.
    git(&work, &["init", "--bare", "-q", "-b", "unrelated"]);
    refused().await;
}

async fn retained_worktree(f: Fixture, gone: &str) {
    let work = owned_checkout(&f).await;
    let before = f
        .svc
        .discard_check(SEEDED)
        .await
        .expect("valid discard snapshot");
    assert!(matches!(
        end(&f, SEEDED, true).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    match gone {
        "project" => fs::rename(f.repo.join(".git"), f.root.path().join("old-git"))
            .expect("missing metadata"),
        "worktree" => {
            fs::rename(work.join(".git"), f.root.path().join("old-link")).expect("missing marker")
        }
        "unborn" => git(&work, &["checkout", "--orphan", "empty", "-q"]),
        _ => unreachable!(),
    }
    let refusal = f
        .svc
        .discard(crate::model::DiscardAgent {
            id: SEEDED.into(),
            stop_running: true,
            confirmed: None,
            expect: crate::model::ReviewExpect {
                head_oid: before.head_oid,
                base_oid: None,
                unmerged_commits: Some(before.unmerged_commits),
                discard_fingerprint: before.fingerprint,
            },
        })
        .await;
    assert!(refusal.is_err(), "stale consent cannot delete the folder");
    assert_eq!(sessions(&f).await.len(), 1);
    let asked = f.svc.discard_check(SEEDED).await;
    assert!(
        matches!(&asked, Err(Fail::Domain(AgentsError::NoBaseBranch))),
        "{asked:?}"
    );
    // The old confirmation said the folder itself was gone.
    assert!(matches!(
        end(&f, SEEDED, true).await,
        Err(Fail::Domain(AgentsError::CloseUnavailable))
    ));
    assert_eq!(sessions(&f).await.len(), 1);
    let ended = f
        .svc
        .close(missing_git_confirmation())
        .await
        .expect("end only");
    assert_ended(&ended);
    assert_eq!(ended.branch.as_deref(), Some("agent/owned"));
    assert_eq!(ended.worktree_path.as_deref(), work.to_str());
    assert!(ended.base_branch.is_none());
    assert_eq!(
        fs::read_to_string(work.join("kept")).expect("surviving file"),
        "offline edit"
    );
}

#[tokio::test]
async fn a_worktree_with_missing_project_metadata_keeps_its_files() {
    retained_worktree(Fixture::new().await, "project").await;
}

#[tokio::test]
async fn a_worktree_with_missing_gitfile_keeps_its_files() {
    retained_worktree(Fixture::new().await, "worktree").await;
}

#[tokio::test]
async fn a_worktree_with_missing_gitfile_ignores_an_outer_repository_head() {
    let f = Fixture::new().await;
    commit_outer_repo(&f);
    retained_worktree(f, "worktree").await;
}

#[tokio::test]
async fn a_worktree_with_an_unborn_head_keeps_its_files() {
    retained_worktree(Fixture::new().await, "unborn").await;
}
