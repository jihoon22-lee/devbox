//! The preview the app asks for before a cleanup.
use devbox_projects::{AddProject, TrustOperation, TrustPreviewParams};

#[tokio::test]
async fn an_unread_folder_user_is_not_answered_with_choose_again() {
    let home = tempfile::tempdir().expect("owned fixture home");
    let folder = home.path().join("plain");
    std::fs::create_dir(&folder).expect("project folder");
    let s = crate::build_services_for_test(home.path());
    let project = s
        .projects
        .add(AddProject {
            path: folder.to_string_lossy().into_owned(),
        })
        .await
        .expect("register");
    // A table of a shape devbox does not know: who uses a folder cannot be read.
    s.db.write(|tx| {
        tx.execute_batch(
            "DROP TABLE IF EXISTS runtime_runs; CREATE TABLE runtime_runs (id TEXT PRIMARY KEY);",
        )
    })
    .await
    .expect("owned table");
    let preview = super::preview(
        s,
        TrustPreviewParams {
            id: project.id,
            operation: TrustOperation::Cleanup,
            agent_id: None,
            worktrees: vec!["/unread".into()],
            worktree: None,
        },
    )
    .await;
    // The app reads the list next, and that says what went wrong.
    assert!(
        matches!(&preview, Ok(p) if !p.requires_approval),
        "{preview:?}"
    );
}
