use super::*;

#[tokio::test]
async fn a_job_can_replace_workers_but_an_independent_job_needs_consent() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let f = conversations().await;
    let start = |command: &[&str]| {
        tokio::process::Command::new(command[0])
            .args(&command[1..])
            .env("DEVBOX_AGENT_ID", "a")
            .env("DEVBOX_INSTANCE", f.svc.paths.instance.as_str())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("owned job")
    };
    let mut job = start(&[
        "/bin/sh",
        "-c",
        "for n in 1 2; do sleep 60 & echo $!; wait $!; done; exit 0",
    ]);
    let mut children = BufReader::new(job.stdout.take().expect("workers")).lines();
    let finish = |pid: String| {
        use nix::{
            sys::signal::{Signal, kill},
            unistd::Pid,
        };
        kill(
            Pid::from_raw(pid.parse().expect("worker pid")),
            Signal::SIGTERM,
        )
        .expect("end worker");
    };
    let mut ready = async || {
        let pid = children
            .next_line()
            .await
            .expect("read")
            .expect("worker pid");
        let exe = format!("/proc/{pid}/exe");
        while !std::fs::read_link(&exe).is_ok_and(|path| path.ends_with("sleep")) {
            tokio::task::yield_now().await;
        }
        pid
    };
    let first = timeout(SOON, ready()).await.expect("first worker");
    let task = f.task("a").await;
    let mut other = start(&["sleep", "60"]);
    let shown = f.svc.still_running(&task).await;
    assert_eq!(shown.total, 3);
    finish(first);
    let second = timeout(SOON, ready()).await.expect("second worker");
    let changed = f.svc.check_work(&task, Some(&shown.state)).await;
    other.kill().await.expect("ended by itself");
    let fewer = f.svc.check_work(&task, Some(&shown.state)).await;
    let mut independent = start(&["sleep", "60"]);
    let more = f.svc.check_work(&task, Some(&shown.state)).await;
    independent.kill().await.expect("cleanup");
    finish(second);
    job.wait().await.expect("job ended");
    changed.expect("the same job has a new worker");
    fewer.expect("a job disappeared");
    assert!(matches!(
        more,
        Err(Fail::Domain(AgentsError::WorkRunning { .. }))
    ));
}

#[tokio::test]
async fn closing_covers_a_finished_turn_but_not_its_successor() {
    use super::super::apply_fixture::{closed_request, completed};
    let f = conversations().await;
    let task = f.task("a").await;
    let mut job = tokio::process::Command::new("sleep")
        .arg("60")
        .env("DEVBOX_AGENT_ID", "a")
        .env("DEVBOX_INSTANCE", f.svc.paths.instance.as_str())
        .kill_on_drop(true)
        .spawn()
        .expect("owned job");
    f.apply(
        "a",
        vec![started("first"), approval("one", Some("first"), "test")],
    )
    .await;
    let shown = f.svc.still_running(&task).await;
    f.apply("a", vec![closed_request("one"), completed("first")])
        .await;
    let fewer = f.svc.check_work(&task, Some(&shown.state)).await;
    f.apply("a", vec![started("second")]).await;
    let next = f.svc.check_work(&task, Some(&shown.state)).await;
    job.kill().await.expect("cleanup");
    fewer.expect("only the same background job remains");
    assert!(matches!(
        next,
        Err(Fail::Domain(AgentsError::WorkRunning { .. }))
    ));
}
