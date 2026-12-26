use super::*;

#[tokio::test]
async fn review_never_redirect_an_edit() {
    let (f, _) = fixture().await;
    let cwd = folder(&f, "here ");
    let original = save(&f, task_in("t", "true", &cwd), None)
        .await
        .expect("save");
    std::fs::rename(&cwd, format!("{cwd}-old")).expect("move");
    std::os::unix::fs::symlink(folder(&f, "elsewhere"), &cwd).expect("link");
    let edited = save(&f, task_in("t", "false", &cwd), Some(&original)).await;
    assert!(matches!(edited, Err(RuntimeError::FolderChanged { .. })));
    assert_eq!(defs(&f, RunOwner::Personal).await, [original]);
}

#[tokio::test]
async fn review_one_source_per_variable() {
    let (f, _) = fixture().await;
    for value in ["literal", "{{secret:OTHER}}"] {
        let def = RunDef::Task(TaskDef {
            id: "a".into(),
            command: "true".into(),
            cwd: Some(folder(&f, "work")),
            env: [("DEST".into(), value.into())].into(),
            secrets: vec!["DEST".into()],
            ..Default::default()
        });
        assert!(save(&f, def, None).await.is_err());
    }
}

#[tokio::test]
async fn review_port_is_normalized_at_save() {
    let (f, _) = fixture().await;
    let def = RunDef::Task(TaskDef {
        id: "a".into(),
        command: "true".into(),
        cwd: Some(folder(&f, "work")),
        env: [("DEVBOX_PORT".into(), "08080".into())].into(),
        ..Default::default()
    });
    let RunDef::Task(saved) = save(&f, def, None).await.expect("save").def else {
        panic!("task")
    };
    assert_eq!(saved.env["DEVBOX_PORT"], "8080");
}
