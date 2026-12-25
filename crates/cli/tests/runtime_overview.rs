//! `runtime.overview` over the daemon socket.
mod support;
use devbox_cli::client::{Client, ClientError};
use devbox_protocol::message::ClientKind;
use devbox_runtime::*;
use support::{TestDaemon, bounded};

fn query(scope: OverviewScope) -> OverviewQuery {
    OverviewQuery {
        scope,
        text: None,
        kinds: vec![],
        states: vec![],
        cursor: None,
    }
}

#[tokio::test]
async fn an_overview_of_no_projects_is_empty() {
    let daemon = TestDaemon::start();
    let client = daemon.client().await;
    let overview = bounded(client.call::<RuntimeOverview>(&query(OverviewScope::All)))
        .await
        .expect("overview");
    assert!(overview.rows.is_empty());
    assert!(overview.unavailable.is_empty());
    assert!(overview.next_cursor.is_none());

    let missing = query(OverviewScope::Project {
        id: "missing".into(),
    });
    let error = bounded(client.call::<RuntimeOverview>(&missing))
        .await
        .expect_err("unknown project");
    assert!(matches!(
        error,
        ClientError::Rpc { code, .. } if code == "runtime.project_not_found"
    ));
}

#[tokio::test]
async fn a_command_line_client_reads_definitions_of_every_project() {
    let daemon = TestDaemon::start();
    let client = daemon.client().await;
    let repo = daemon.git_repo("projects/overview");
    let project = daemon.add_project(&client, &repo).await;
    let definition = RunDef::Task(TaskDef {
        id: "build".into(),
        command: "true".into(),
        ..Default::default()
    });
    let nightly = RunDef::Schedule(ScheduleDef {
        id: "nightly".into(),
        task: "build".into(),
        cron: "0 3 * * *".into(),
        ..Default::default()
    });
    for def in [definition, nightly] {
        bounded(client.call::<RuntimeDefine>(&DefineRun {
            expected: None,
            owner: None,
            project_id: Some(project.clone()),
            def,
            expect: None,
            save_to: SaveTo::ThisPc,
        }))
        .await
        .expect("define");
    }

    let shell = bounded(Client::connect(
        &daemon.socket,
        ClientKind::Cli,
        &daemon.instance,
    ))
    .await
    .expect("command line client");
    let overview = bounded(shell.call::<RuntimeOverview>(&query(OverviewScope::All)))
        .await
        .expect("overview");
    assert_eq!(overview.rows.len(), 2);
    assert_eq!(overview.rows[0].id, "build");
    assert_eq!(
        overview.rows[0].owner,
        RunOwner::Project {
            id: project.clone()
        }
    );

    // The calls of one project answer as before.
    let list = bounded(client.call::<RuntimeList>(&ListRuns {
        owner: None,
        project_id: Some(project.clone()),
        cursor: None,
    }))
    .await
    .expect("list");
    assert_eq!(list.defs.len(), 2);
    let schedules = bounded(client.call::<RuntimeSchedules>(&SchedulesQuery {
        owner: None,
        project_id: Some(project),
    }))
    .await
    .expect("schedules");
    let [status] = schedules.items.as_slice() else {
        panic!("one schedule");
    };
    assert_eq!(
        (status.id.as_str(), status.cron.as_str()),
        ("nightly", "0 3 * * *")
    );
    assert!(status.next.is_some());
    assert!(status.last.is_none());
}
