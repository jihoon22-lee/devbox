use crate::{
    host::ProcFs,
    processes::{ProcessSampler, parse_stat},
    *,
};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub(crate) fn stat(pid: u32, ticks: u64, start: u64) -> String {
    // Fields 3..24; comm contains both whitespace and closing parentheses.
    format!("{pid} (worker (a) b)) S 1 1 1 0 0 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 {start} 4096 3\n")
}
#[test]
fn process_stat_cpu_delta_priority_and_disappearing_entries() {
    let parsed = parse_stat(&stat(32, 100, 1234)).expect("fixture value");
    assert_eq!(parsed.name, "worker (a) b)");
    assert_eq!(parsed.start_ticks, 1234);
    assert_eq!(parsed.cpu_ticks, 100);
    assert_eq!(parsed.rss_pages, 3);
    let temp = tempfile::tempdir().expect("fixture result");
    fs::write(temp.path().join("stat"), "btime 1700000000\n").expect("fixture result");
    let now = Arc::new(AtomicU64::new(1000));
    let clock = now.clone();
    let proc = ProcFs::fixture(
        temp.path().into(),
        Arc::new(move || clock.load(Ordering::Relaxed)),
        100,
        4096,
    );
    for pid in 10..70 {
        let path = temp.path().join(pid.to_string());
        fs::create_dir(&path).expect("fixture result");
        fs::write(path.join("stat"), stat(pid, 100, 1234)).expect("fixture result");
        std::os::unix::fs::symlink(
            if pid == 69 {
                "/project/sub"
            } else {
                "/elsewhere"
            },
            path.join("cwd"),
        )
        .expect("fixture result");
    }
    fs::create_dir(temp.path().join("99")).expect("fixture result"); // exited before stat
    let mut sampler = ProcessSampler::default();
    let projects = vec![ProjectRoot {
        id: "p".into(),
        path: "/project".into(),
    }];
    let first = sampler
        .sample(&proc, &projects, &[], Some("p"))
        .expect("fixture result");
    assert_eq!(first.len(), 51);
    assert_eq!(first[0].pid, 69);
    assert_eq!(first[0].start_time_ms, 1_700_000_012_340);
    assert_eq!(first[0].rss_bytes, 12288);
    assert!(first.iter().all(|p| p.cpu_percent == 0.0));
    now.store(2000, Ordering::Relaxed);
    fs::write(temp.path().join("10/stat"), stat(10, 150, 1234)).expect("fixture result");
    let next = sampler
        .sample(&proc, &projects, &[], Some("p"))
        .expect("fixture result");
    assert_eq!(next[0].pid, 69);
    assert_eq!(next[1].pid, 10);
    assert_eq!(next[1].cpu_percent, 50.0);
    for pid in 10..70 {
        let cwd = temp.path().join(format!("{pid}/cwd"));
        fs::remove_file(&cwd).expect("fixture result");
        std::os::unix::fs::symlink("/project/sub", cwd).expect("fixture result");
    }
    assert_eq!(
        sampler
            .sample(&proc, &projects, &[], Some("p"))
            .expect("fixture result")
            .len(),
        60,
        "all project rows survive the 50 other-process limit"
    );
    assert!(
        crate::processes::project_for(Some(std::path::Path::new("/project-other")), &projects)
            .is_none()
    );
    // PID reuse resets the CPU sample, and prefix siblings are not project children.
    fs::write(temp.path().join("10/stat"), stat(10, 900, 2000)).expect("fixture result");
    now.store(3000, Ordering::Relaxed);
    assert_eq!(
        sampler
            .sample(&proc, &projects, &[], None)
            .expect("fixture result")
            .iter()
            .find(|p| p.pid == 10)
            .expect("fixture value")
            .cpu_percent,
        0.0
    );
}
/// An idle personal run has no project whose rows its pane could ask for.
#[test]
fn personal_runs_come_first_and_the_list_ends_at_fifty_rows() {
    let temp = tempfile::tempdir().expect("owned proc fixture");
    fs::write(temp.path().join("stat"), "btime 1700000000\n").expect("boot time");
    for pid in 10..72 {
        let path = temp.path().join(pid.to_string());
        fs::create_dir(&path).expect("process directory");
        fs::write(path.join("stat"), stat(pid, 100, 1234)).expect("process stat");
        if pid >= 70 {
            let unit = format!("0::/user.slice/devbox-run-{pid}.service\n");
            fs::write(path.join("cgroup"), unit).expect("owned run unit");
        }
    }
    let run = |pid: u32, project_id: Option<&str>| UnitRun {
        unit: format!("devbox-run-{pid}.service"),
        run_id: pid.to_string(),
        project_id: project_id.map(str::to_owned),
        def_id: "web".into(),
    };
    let proc = ProcFs::fixture(temp.path().into(), Arc::new(|| 0), 100, 4096);
    let pids = |selected| {
        ProcessSampler::default()
            .sample(
                &proc,
                &[ProjectRoot {
                    id: "p".into(),
                    path: "/project".into(),
                }],
                &[run(70, Some("p")), run(71, None)],
                selected,
            )
            .expect("process snapshot")
            .into_iter()
            .map(|row| row.pid)
            .collect::<Vec<_>>()
    };
    let busiest: Vec<u32> = (10..60).collect();
    assert_eq!(pids(None), [&[71], &busiest[..49]].concat());
    assert_eq!(pids(Some("p")), [&[70], &busiest[..]].concat());
    // One personal run may have any number of processes.
    for pid in 10..70 {
        let unit = "0::/user.slice/devbox-run-71.service\n";
        fs::write(temp.path().join(format!("{pid}/cgroup")), unit).expect("owned run unit");
    }
    assert_eq!(pids(None), busiest);
}
#[tokio::test]
async fn kill_refuses_a_reused_pid_and_signals_only_owned_children() {
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    for signal in [KillSignal::Term, KillSignal::Kill] {
        let mut owned = Child(
            std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("fixture result"),
        );
        let child = &mut owned.0;
        let pid = child.id();
        let current = crate::processes::identity(pid).expect("fixture result");
        let result = crate::processes::kill_process(KillProcess {
            pid,
            signal,
            expect: ProcessExpectation {
                listener: None,
                start_time_ms: current.start_time_ms + 1,
            },
        });
        assert!(matches!(
            result,
            Err(devbox_protocol::Fail::Domain(ObserveError::StateChanged))
        ));
        assert!(child.try_wait().expect("fixture result").is_none());
        crate::processes::kill_process(KillProcess {
            pid,
            signal,
            expect: ProcessExpectation {
                listener: None,
                start_time_ms: current.start_time_ms,
            },
        })
        .expect("fixture result");
        assert!(!child.wait().expect("fixture result").success());
    }
}
#[test]
fn kill_refuses_other_users_processes_and_invalid_pids() {
    for (pid, permission) in [(1, true), (0, false), (u32::MAX, false)] {
        let result = crate::processes::kill_process(KillProcess {
            pid,
            signal: KillSignal::Term,
            expect: ProcessExpectation {
                listener: None,
                start_time_ms: 0,
            },
        });
        assert!(matches!(
            (result, permission),
            (
                Err(devbox_protocol::Fail::Domain(
                    ObserveError::PermissionDenied
                )),
                true
            ) | (
                Err(devbox_protocol::Fail::Domain(ObserveError::InvalidInput)),
                false
            )
        ));
    }
}

#[test]
fn selected_project_keeps_unit_owned_processes_even_inside_another_project() {
    let temp = tempfile::tempdir().expect("owned proc fixture");
    fs::write(temp.path().join("stat"), "btime 1700000000\n").expect("boot time");
    for pid in 10..72 {
        let path = temp.path().join(pid.to_string());
        fs::create_dir(&path).expect("process directory");
        fs::write(path.join("stat"), stat(pid, 100, 1234)).expect("process stat");
        std::os::unix::fs::symlink(
            match pid {
                68 => "/project/web",
                69 => "/project/nested/task",
                70 => "/agent-worktrees/task",
                71 => "/project/nested/sub",
                _ => "/absolute-cwd",
            },
            path.join("cwd"),
        )
        .expect("process cwd");
        let run_unit = match pid {
            68 => Some("devbox-run-other.service"),
            70 | 71 => Some("devbox-run-selected.service"),
            _ => None,
        };
        if let Some(unit) = run_unit {
            fs::write(path.join("cgroup"), format!("0::/user.slice/{unit}\n"))
                .expect("owned run unit");
        }
    }
    let proc = ProcFs::fixture(temp.path().into(), Arc::new(|| 0), 100, 4096);
    let rows = ProcessSampler::default()
        .sample(
            &proc,
            &[
                ProjectRoot {
                    id: "selected".into(),
                    path: "/project".into(),
                },
                ProjectRoot {
                    id: "other".into(),
                    path: "/project/nested".into(),
                },
            ],
            &[
                UnitRun {
                    unit: "devbox-run-selected.service".into(),
                    run_id: "selected-run".into(),
                    project_id: Some("selected".into()),
                    def_id: "web".into(),
                },
                UnitRun {
                    unit: "devbox-run-other.service".into(),
                    run_id: "other-run".into(),
                    project_id: Some("other".into()),
                    def_id: "api".into(),
                },
            ],
            Some("selected"),
        )
        .expect("process snapshot");
    assert_eq!(
        rows.len(),
        52,
        "both unit-owned processes survive, including cwd inside another project, plus 50 global rows"
    );
    assert_eq!(
        rows[..2].iter().map(|row| row.pid).collect::<Vec<_>>(),
        [70, 71]
    );
    assert!(
        rows[..2]
            .iter()
            .all(|row| row.project_id.as_deref() == Some("selected"))
    );
    assert_eq!(rows[0].label.as_deref(), Some("web"));
    let unknown = serde_json::to_value(&rows[2]).expect("wire");
    assert!(unknown.get("label").is_none());
}
