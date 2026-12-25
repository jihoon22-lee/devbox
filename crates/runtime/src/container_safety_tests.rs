use super::*;

#[tokio::test]
async fn review_action_requires_one_full_hex_id() {
    let dir = tempfile::tempdir().expect("fixture");
    let adapter = actor(dir.path(), "running");
    let row = full_row("running");
    for reply in [
        row.replace(ID, SHORT),
        row.replace(ID, &format!("{SHORT}-other")),
        row.replace(ID, &format!("{SHORT}{}", "z".repeat(52))),
        format!("{row}\n{}", row.replace(ID, &"f".repeat(64))),
    ] {
        std::fs::write(dir.path().join("now"), reply).expect("rows");
        assert!(
            adapter
                .action(request(ContainerAction::Restart), CancellationToken::new())
                .await
                .is_err()
        );
        assert!(acted(dir.path()).is_empty());
    }
}
#[tokio::test]
async fn review_stderr_never_enters_keys_or_logs() {
    let dir = tempfile::tempdir().expect("fixture");
    let adapter = fake(dir.path(), "echo private-sentinel >&2; exit 1");
    let path = dir.path().join("warnings");
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::fs::File::create(&path).expect("capture"))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    adapter
        .list(&[], CancellationToken::new())
        .await
        .expect("unavailable");
    refusal(&adapter, request(ContainerAction::Stop)).await;
    let log = std::fs::read_to_string(path).expect("log");
    assert!(log.contains("container CLI failed"));
    assert!(!log.contains("private-sentinel"));
    assert_eq!(
        adapter.last_list_warn.lock().expect("key").as_deref(),
        Some("exit:Some(1)")
    );
}
#[tokio::test]
async fn review_container_helpers_end_with_wrapper() {
    for timeout in [false, true] {
        let dir = tempfile::tempdir().expect("fixture");
        let mut adapter = fake(
            dir.path(),
            "/bin/sleep 6 & echo $! > helper; echo $$ > pid; wait",
        );
        if timeout {
            adapter.list_timeout = std::time::Duration::from_millis(400);
        }
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let task = tokio::spawn(async move { adapter.list(&[], token).await });
        let wrapper = pid(dir.path()).await;
        let helper = std::fs::read_to_string(dir.path().join("helper")).expect("helper pid");
        if !timeout {
            cancel.cancel();
        }
        assert!(task.await.expect("join").is_err());
        reaped(wrapper).await;
        reaped(helper.trim().parse().expect("pid")).await;
    }
}
