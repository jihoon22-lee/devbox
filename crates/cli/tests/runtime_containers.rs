mod support;
use devbox_cli::client::ClientError;
use devbox_runtime::*;
use support::TestDaemon;

#[tokio::test]
async fn runtime_containers_typed_rpc_fake_path_and_actions() {
    let mut daemon = TestDaemon::fixture();
    let bin = daemon.home.path().join("bin");
    std::fs::create_dir(&bin).expect("fixture result");
    let docker = bin.join("docker");
    devbox_test_support::write_executable(
        &docker,
        r##"#!/bin/sh
cd -- "${0%/*}" || exit 91
printf '%s\n' "$@" > args
printf '%s\n' "$*" >> calls
[ ! -e failed ] || { echo private-diagnostic >&2; exit 1; }
case "$*" in 'ps -a --no-trunc --filter id='*) exec /bin/cat target ;; esac
if [ "$1" = ps ]; then
  [ ! -e rows ] || exec /bin/cat rows
  printf '%s\n' '{"ID":"abc","Names":"owned","Image":"fake","State":"running","Status":"Up","Ports":"","Labels":"com.docker.compose.project=owned"}'
fi
"##,
    );
    // Only the child daemon PATH changes; every Docker invocation resolves to this fake.
    daemon
        .extra_env
        .push(("PATH".into(), format!("{}:/usr/bin:/bin", bin.display())));
    daemon.launch();
    let client = daemon.client().await;
    let result = client
        .call::<RuntimeContainers>(&ContainersQuery {})
        .await
        .expect("fixture result");
    assert!(result.available && result.reason.is_none());
    assert_eq!(result.items[0].compose_project.as_deref(), Some("owned"));
    assert_eq!(
        std::fs::read_to_string(bin.join("args")).expect("fixture result"),
        "ps\n-a\n--format\njson\n"
    );
    assert_eq!(result.items[0].project_id, None);
    // The route hands the registered project folders to the listing: a container whose Compose
    // working directory is inside one belongs to that project.
    let folder = daemon.home.path().join("app");
    std::fs::create_dir(&folder).expect("fixture result");
    let project = client
        .call::<devbox_projects::ProjectsAdd>(&devbox_projects::AddProject {
            path: folder.to_string_lossy().into_owned(),
        })
        .await
        .expect("fixture result");
    let row = |id: &str, dir: &str| {
        format!(
            r#"{{"ID":"{id}","Names":"{id}","Image":"fake","State":"running","Status":"Up","Ports":"","Labels":"com.docker.compose.project=app,com.docker.compose.project.working_dir={dir},com.docker.compose.service=web"}}"#
        )
    };
    std::fs::write(
        bin.join("rows"),
        format!(
            "{}\n{}\n",
            row("inside", &format!("{}/deploy", project.path)),
            row("sibling", &format!("{}2", project.path))
        ),
    )
    .expect("fixture result");
    // A successful answer serves the callers of the next two seconds.
    std::fs::remove_file(bin.join("calls")).expect("fixture result");
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    for _ in 0..2 {
        client
            .call::<RuntimeContainers>(&ContainersQuery {})
            .await
            .expect("fixture result");
    }
    assert_eq!(
        std::fs::read_to_string(bin.join("calls")).expect("fixture result"),
        "ps -a --format json\n"
    );
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    let result = client
        .call::<RuntimeContainers>(&ContainersQuery {})
        .await
        .expect("fixture result");
    assert_eq!(
        result.items[0].project_id.as_deref(),
        Some(project.id.as_str())
    );
    assert_eq!(result.items[1].project_id, None);
    std::fs::remove_file(bin.join("rows")).expect("fixture result");
    let full = "0123456789ab".repeat(5) + "0123";
    let target = |state: &str| {
        std::fs::write(
            bin.join("target"),
            format!(
                "{{\"ID\":\"{full}\",\"Names\":\"owned\",\"Image\":\"fake\",\"State\":\"{state}\",\"Status\":\"-\",\"Ports\":\"\",\"Labels\":\"\"}}\n"
            ),
        )
        .expect("fixture result");
    };
    let request = |id: &str, action| ContainerActionParams {
        id: id.into(),
        action,
        expect: ContainerExpectation {
            state: "running".into(),
        },
    };
    let shown = &full[..12];
    target("running");
    for action in [
        ContainerAction::Start,
        ContainerAction::Stop,
        ContainerAction::Restart,
    ] {
        std::fs::remove_file(bin.join("calls")).expect("fixture result");
        let result = client
            .call::<RuntimeContainerAction>(&request(shown, action))
            .await
            .expect("fixture result");
        assert_eq!(result.action, action);
        assert_eq!(result.id, shown);
        let verb = format!("{action:?}").to_lowercase();
        assert_eq!(
            std::fs::read_to_string(bin.join("calls")).expect("fixture result"),
            format!("ps -a --no-trunc --filter id={shown} --format json\n{verb} {full}\n")
        );
        assert_eq!(result.undo.is_some(), action == ContainerAction::Stop);
        if let Some(undo) = result.undo {
            assert_eq!(undo.action, ContainerAction::Start);
            assert_eq!(
                (undo.id.as_str(), undo.expect.state.as_str()),
                (full.as_str(), "exited")
            );
        }
    }
    let refused = |id: &str, action| {
        let params = request(id, action);
        let client = &client;
        async move {
            match client
                .call::<RuntimeContainerAction>(&params)
                .await
                .expect_err("expected failure")
            {
                ClientError::Rpc { code, .. } => code,
                other => panic!("expected a refusal: {other:?}"),
            }
        }
    };
    assert_eq!(
        refused("--help", ContainerAction::Start).await,
        "runtime.container_invalid_id"
    );
    target("exited");
    assert_eq!(
        refused(shown, ContainerAction::Stop).await,
        "runtime.container_changed"
    );
    std::fs::write(bin.join("target"), "").expect("fixture result");
    assert_eq!(
        refused(shown, ContainerAction::Stop).await,
        "runtime.container_gone"
    );
    std::fs::write(bin.join("failed"), "").expect("fixture result");
    assert!(
        !client
            .call::<RuntimeContainers>(&ContainersQuery {})
            .await
            .expect("fixture result")
            .available
    );
    // The check before the action fails first: nothing is done.
    assert_eq!(
        refused(shown, ContainerAction::Start).await,
        "runtime.container_unavailable"
    );
}
