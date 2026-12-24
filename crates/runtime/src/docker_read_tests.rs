use super::*;
use std::{path::Path, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const ID: &str = "0123456789ab0123456789ab0123456789ab0123456789ab0123456789ab0123";

fn row(state: &str) -> String {
    format!(
        r#"{{"ID":"{ID}","Names":"app-web-1","Image":"nginx","State":"{state}","Status":"-","Ports":"0.0.0.0:4321->80/tcp","Labels":"com.docker.compose.project.working_dir=/home/u/projects/app/deploy"}}"#
    )
}
/// A fake `docker` that appends the arguments of each call to `calls`, one line per call.
fn fake(dir: &Path, body: &str) -> DockerContainers {
    let path = dir.join("docker");
    devbox_test_support::write_executable(
        &path,
        &format!(
            "#!/bin/sh\ncd -- \"${{0%/*}}\" || exit 91\nprintf '%s\\n' \"$*\" >> calls\n{body}\n"
        ),
    );
    std::fs::write(dir.join("rows"), row("running")).expect("fixture rows");
    DockerContainers::new(path)
}
fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}
async fn until(what: &str, ready: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out: {what}"));
}
/// How many callers wait for the read in flight.
fn waiting(docker: &DockerContainers) -> usize {
    let cache = docker.cache.lock().expect("cache");
    cache.flight.as_ref().map_or(0, |f| f.waiters())
}
/// Makes the kept answer older, in place of waiting.
fn age(docker: &DockerContainers, seconds: u64) {
    let mut cache = docker.cache.lock().expect("cache");
    let last = cache.last.as_mut().expect("a kept answer");
    last.at -= Duration::from_secs(seconds);
}
fn state_of(read: &DockerRead) -> Result<String, DockerUnread> {
    read.containers(&[]).map(|rows| rows[0].state.clone())
}

const HELD: &str =
    "echo $$ > pid; while [ ! -e release ]; do /bin/sleep 0.02; done; exec /bin/cat rows";

#[tokio::test]
async fn two_readers_share_one_docker_process() {
    let dir = tempfile::tempdir().expect("fixture result");
    let docker = fake(dir.path(), HELD);
    let both = |token: CancellationToken| {
        let (one, two) = (docker.clone(), docker.clone());
        (
            tokio::spawn(async move { one.list(&[], token).await }),
            tokio::spawn(async move { two.read(ReadAge::Recent).await }),
        )
    };
    let cancel = CancellationToken::new();
    let (list, ports) = both(cancel.clone());
    until("both wait", || waiting(&docker) == 2).await;
    until("docker runs", || !calls(dir.path()).is_empty()).await;
    cancel.cancel();
    assert!(matches!(
        list.await.expect("task"),
        Err(devbox_protocol::Fail::Domain(ContainerError::Cancelled))
    ));
    assert!(!ports.is_finished(), "the other caller still waits");
    std::fs::write(dir.path().join("release"), "").expect("release");
    assert_eq!(state_of(&ports.await.expect("task")), Ok("running".into()));
    assert_eq!(calls(dir.path()), ["ps -a --format json"]);

    std::fs::remove_file(dir.path().join("release")).expect("hold again");
    std::fs::remove_file(dir.path().join("pid")).expect("old pid");
    age(&docker, 31);
    let cancel = CancellationToken::new();
    let (list, ports) = both(cancel.clone());
    until("both wait", || waiting(&docker) == 2).await;
    until("docker runs", || {
        std::fs::read_to_string(dir.path().join("pid")).is_ok_and(|p| p.ends_with('\n'))
    })
    .await;
    let pid = std::fs::read_to_string(dir.path().join("pid")).expect("pid");
    cancel.cancel();
    ports.abort();
    assert!(list.await.expect("task").is_err());
    until("the process is gone", || {
        !Path::new("/proc").join(pid.trim()).exists()
    })
    .await;
}

#[tokio::test]
async fn recent_reads_reuse_an_answer_for_thirty_seconds_and_failures_too() {
    let dir = tempfile::tempdir().expect("fixture result");
    let docker = fake(dir.path(), "[ ! -e failed ] || exit 1; exec /bin/cat rows");
    let recent = || docker.read(ReadAge::Recent);
    let first = recent().await;
    assert!(first.read_ms.is_some());
    age(&docker, 29);
    assert_eq!(recent().await.read_ms, first.read_ms);
    assert_eq!(calls(dir.path()).len(), 1);
    age(&docker, 2);
    recent().await;
    assert_eq!(calls(dir.path()).len(), 2);

    std::fs::write(dir.path().join("failed"), "").expect("fail from now");
    age(&docker, 31);
    let failed = recent().await;
    assert_eq!(state_of(&failed), Err(DockerUnread::NotAnswering));
    assert!(failed.read_ms.is_some(), "the last good read is still told");
    age(&docker, 29);
    recent().await;
    assert_eq!(calls(dir.path()).len(), 3);
    age(&docker, 2);
    recent().await;
    assert_eq!(calls(dir.path()).len(), 4);
    docker.read(ReadAge::Now).await;
    assert_eq!(calls(dir.path()).len(), 5, "now never reuses a failure");

    std::fs::remove_file(dir.path().join("failed")).expect("works again");
    docker.read(ReadAge::Now).await;
    docker.read(ReadAge::Now).await;
    assert_eq!(calls(dir.path()).len(), 6);
    age(&docker, 3);
    docker.read(ReadAge::Now).await;
    assert_eq!(calls(dir.path()).len(), 7);
}

#[tokio::test]
async fn an_action_forgets_the_last_read() {
    let dir = tempfile::tempdir().expect("fixture result");
    let docker = fake(
        dir.path(),
        r#"case "$*" in
  'stop '*) while [ ! -e finish ]; do /bin/sleep 0.02; done; : > stopped ;;
  'ps -a --no-trunc '*) exec /bin/cat rows ;;
  *) [ ! -e stopped ] || exec /bin/cat after
     while [ ! -e release ]; do /bin/sleep 0.02; done; exec /bin/cat rows ;;
esac"#,
    );
    std::fs::write(dir.path().join("after"), row("exited")).expect("fixture rows");
    let actor = docker.clone();
    let action = tokio::spawn(async move {
        actor
            .action(
                ContainerActionParams {
                    id: ID.into(),
                    action: ContainerAction::Stop,
                    expect: ContainerExpectation {
                        state: "running".into(),
                    },
                },
                CancellationToken::new(),
            )
            .await
    });
    until("stop runs", || calls(dir.path()).len() == 2).await;
    let reader = docker.clone();
    let held = tokio::spawn(async move { reader.read(ReadAge::Recent).await });
    until("the read runs", || calls(dir.path()).len() == 3).await;
    std::fs::write(dir.path().join("finish"), "").expect("finish");
    action.await.expect("task").expect("stopped");
    let listed = docker
        .list(&[], CancellationToken::new())
        .await
        .expect("listed without waiting for the held read");
    assert_eq!(listed.items[0].state, "exited");
    assert_eq!(calls(dir.path()).len(), 4);
    assert!(!held.is_finished());
    std::fs::write(dir.path().join("release"), "").expect("release");
    assert_eq!(state_of(&held.await.expect("task")), Ok("running".into()));
    let recent = docker.read(ReadAge::Recent).await;
    assert_eq!(state_of(&recent), Ok("exited".into()));
    assert_eq!(calls(dir.path()).len(), 4);
}

#[tokio::test]
async fn docker_ports_fake_cli_checks_argv_and_unavailable() {
    let dir = tempfile::tempdir().expect("fixture result");
    let docker = fake(
        dir.path(),
        "[ \"$*\" = 'ps -a --format json' ] || exit 9; exec /bin/cat rows",
    );
    let roots = [devbox_core::project_root::ProjectRoot {
        id: "app".into(),
        path: "/home/u/projects/app".into(),
    }];
    let rows = docker
        .read(ReadAge::Now)
        .await
        .containers(&roots)
        .expect("read");
    assert_eq!(rows[0].ports, "0.0.0.0:4321->80/tcp");
    assert_eq!(rows[0].project_id.as_deref(), Some("app"));
    let missing = DockerContainers::new(dir.path().join("missing"))
        .read(ReadAge::Now)
        .await;
    assert_eq!(state_of(&missing), Err(DockerUnread::NotInstalled));
    assert_eq!(missing.read_ms, None);
}

#[tokio::test]
async fn a_read_whose_process_does_not_end_is_let_go() {
    let dir = tempfile::tempdir().expect("fixture result");
    let mut docker = fake(dir.path(), "exec /bin/cat rows");
    docker.list_timeout = Duration::from_millis(300);
    // A process that cannot be killed cannot be made: a read that never answers stands for it.
    let (_never, done) = tokio::sync::watch::channel(None);
    docker.cache.lock().expect("cache").flight =
        Some(Arc::new(Flight::new(done, docker.list_timeout)));
    let stuck = tokio::time::timeout(
        Duration::from_secs(2),
        docker.list(&[], CancellationToken::new()),
    )
    .await
    .expect("a caller does not wait for ever");
    assert!(matches!(
        stuck,
        Err(devbox_protocol::Fail::Domain(ContainerError::Timeout))
    ));
    let recent = docker.read(ReadAge::Recent).await;
    assert_eq!(state_of(&recent), Err(DockerUnread::TooSlow));
    assert!(calls(dir.path()).is_empty(), "recent reuses the failure");
    let next = docker.read(ReadAge::Now).await;
    assert_eq!(state_of(&next), Ok("running".into()));
    assert_eq!(calls(dir.path()).len(), 1);
}
