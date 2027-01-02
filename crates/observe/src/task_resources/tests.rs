use super::*;
use crate::{ObserveService, ProcFs};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

fn query() -> TaskResourcesQuery {
    TaskResourcesQuery {
        kind: TaskResourceKind::Terminal,
        id: "terminal".into(),
    }
}

#[tokio::test]
async fn a_missing_owner_does_not_report_zero_or_reveal_other_processes() {
    let service = ObserveService::default();
    let result = service
        .task_resources(query(), ResourceOwner::Unavailable)
        .await
        .expect("read");
    assert_eq!(result.samples.len(), 1);
    assert_eq!(result.samples[0].status, ResourceStatus::Unavailable);
    assert_eq!(result.samples[0].process_count, None);
    assert!(result.processes.is_empty() && !result.ports_complete);
}

#[test]
fn no_client_supplied_process_scope_or_command_can_choose_a_target() {
    for key in [
        "pid",
        "unit",
        "session",
        "cwd",
        "command",
        "controlGroup",
        "invocation",
    ] {
        let mut input = serde_json::json!({"kind":"agent","id":"a"});
        input[key] = serde_json::json!("other");
        assert!(serde_json::from_value::<TaskResourcesQuery>(input).is_err());
    }
}

const SCOPE: &str = "devbox-test-agent-a0123456789abcdef0123456789abcdef-1.scope";
const INVOCATION: &str = "11111111111111111111111111111111";

fn scope() -> ResourceOwner {
    ResourceOwner::Scope(ResourceAccounting {
        unit: SCOPE.into(),
        control_group: format!("/user.slice/{SCOPE}"),
        invocation: INVOCATION.into(),
        cpu_ns: Some(1_000_000),
        memory_bytes: Some(2048),
    })
}
fn agent() -> TaskResourcesQuery {
    TaskResourcesQuery {
        kind: TaskResourceKind::Agent,
        id: "a0123456789abcdef0123456789abcdef".into(),
    }
}

struct Tree {
    folder: tempfile::TempDir,
    service: ObserveService,
    clock: Arc<AtomicU64>,
}

impl Tree {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("owned");
        let root = folder.path();
        fs::write(root.join("stat"), "btime 1700000000\n").expect("boot");
        fs::create_dir_all(root.join("net")).expect("net");
        let heading = "sl local_address rem_address st tx_queue rx_queue tr tm->when retrnsmt uid timeout inode\n";
        let tcp = format!(
            "{heading}0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 77\n"
        );
        fs::write(root.join("net/tcp"), tcp).expect("tcp");
        fs::write(root.join("net/tcp6"), heading).expect("tcp6");
        let clock = Arc::new(AtomicU64::new(1000));
        let now = clock.clone();
        let proc = ProcFs::fixture(
            root.to_owned(),
            Arc::new(move || now.load(Ordering::Relaxed)),
            100,
            4096,
        );
        let manager = root.join("systemctl");
        Self {
            folder,
            service: ObserveService::default()
                .with_proc(proc)
                .with_systemctl(manager),
            clock,
        }
    }

    fn manager(&self, control_group: &str, invocation: &str, cpu: Option<u64>, memory: u64) {
        let cpu = cpu
            .map(|n| n.to_string())
            .unwrap_or_else(|| "[not set]".into());
        devbox_test_support::write_executable(
            &self.folder.path().join("systemctl"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' 'Id={SCOPE}' 'LoadState=loaded' 'ActiveState=active' 'ControlGroup={control_group}' 'InvocationID={invocation}' 'CPUUsageNSec={cpu}' 'MemoryCurrent={memory}'\n"
            ),
        );
    }

    fn process(&self, pid: u32, name: &str, session: u32, start: u64, ticks: u64, group: &str) {
        let path = self.folder.path().join(pid.to_string());
        fs::create_dir_all(path.join("fd")).expect("fd");
        let parent = if pid == session { 1 } else { session };
        let stat = format!(
            "{pid} ({name}) S {parent} 1 {session} 113 0 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 {start} 4096 3\n"
        );
        fs::write(path.join("stat"), stat).expect("stat");
        fs::write(path.join("cgroup"), format!("0::/user.slice/{group}\n")).expect("cgroup");
    }

    async fn session(&self) -> TaskResources {
        self.service
            .task_resources(
                query(),
                ResourceOwner::Session {
                    pane_pid: 10,
                    confirm: Box::pin(async { true }),
                },
            )
            .await
            .expect("session")
    }
}

#[tokio::test]
async fn the_terminal_uses_the_live_session_and_never_a_command_line() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 100, 1, "unrelated");
    tree.process(12, "cargo", 10, 150, 0, "unrelated");
    tree.process(13, "secret name)", 10, 150, 0, "unrelated");
    tree.process(14, "cargo", 14, 100, 200, "unrelated");
    std::os::unix::fs::symlink("socket:[77]", tree.folder.path().join("12/fd/3")).expect("socket");
    let report = tree.session().await;
    assert_eq!(report.attribution, ResourceAttribution::Session);
    assert_eq!(report.samples[0].cpu_percent, None);
    assert_eq!(report.samples[0].memory_bytes, Some(3 * 3 * 4096));
    assert_eq!(report.processes.len(), 3);
    assert_eq!(
        report
            .processes
            .iter()
            .find(|p| p.pid == 12)
            .expect("child")
            .name
            .as_deref(),
        Some("cargo")
    );
    assert!(
        !serde_json::to_string(&report)
            .expect("output")
            .contains("secret")
    );
    assert_eq!(report.ports, [8080]);
    assert!(report.ports_complete);
    tree.clock.store(2000, Ordering::Relaxed);
    tree.process(12, "cargo", 10, 150, 50, "unrelated");
    let next = tree.session().await;
    assert_eq!(next.samples[1].cpu_percent, Some(50.0));
    tree.clock.store(3000, Ordering::Relaxed);
    tree.process(12, "cargo", 10, 200, 60, "unrelated");
    let replaced = tree.session().await;
    assert_eq!(
        replaced
            .processes
            .iter()
            .find(|p| p.pid == 12)
            .expect("child")
            .cpu_percent,
        None
    );
    tree.process(10, "bash", 42, 500, 9, "unrelated");
    let gone = tree.session().await;
    assert_eq!(
        gone.samples.last().expect("current").status,
        ResourceStatus::Unavailable
    );
    assert!(gone.processes.is_empty() && !gone.ports_complete);
}

#[tokio::test]
async fn only_the_owned_scope_and_its_descendants_contribute_and_counters_reset() {
    let tree = Tree::new();
    tree.process(10, "node", 10, 100, 0, SCOPE);
    tree.process(11, "rustc", 10, 120, 0, &format!("{SCOPE}/child"));
    tree.process(12, "cargo", 10, 150, 0, &format!("{SCOPE}-other"));
    let path = format!("/user.slice/{SCOPE}");
    tree.manager(&path, INVOCATION, Some(1_000_000), 2048);
    let read = tree
        .service
        .task_resources(agent(), scope())
        .await
        .expect("scope");
    assert_eq!(read.samples[0].process_count, Some(2));
    assert_eq!(read.samples[0].memory_bytes, Some(2048));
    tree.clock.store(2000, Ordering::Relaxed);
    let ResourceOwner::Scope(mut next) = scope() else {
        unreachable!()
    };
    // The original counter is stale by the time the process scan finishes.
    tree.manager(&path, INVOCATION, Some(501_000_000), 4096);
    let second = tree
        .service
        .task_resources(agent(), ResourceOwner::Scope(next.clone()))
        .await
        .expect("next");
    assert_eq!(second.samples[1].cpu_percent, Some(50.0));
    assert_eq!(second.samples[1].memory_bytes, Some(4096));
    next.invocation = "22222222222222222222222222222222".into();
    tree.manager(&path, &next.invocation, Some(601_000_000), 4096);
    tree.clock.store(3000, Ordering::Relaxed);
    let new = tree
        .service
        .task_resources(agent(), ResourceOwner::Scope(next))
        .await
        .expect("restart");
    assert_eq!(new.samples.last().expect("current").cpu_percent, None);
}

#[tokio::test]
async fn a_different_or_missing_pane_never_contributes_the_reused_session() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 120, 0, "term");
    let report = tree
        .service
        .task_resources(
            query(),
            ResourceOwner::Session {
                pane_pid: 10,
                confirm: Box::pin(async { false }),
            },
        )
        .await
        .expect("observe");
    assert!(report.processes.is_empty());
    assert_eq!(report.samples[0].status, ResourceStatus::Unavailable);
    assert_eq!(report.samples[0].memory_bytes, None);
    let next = tree.session().await;
    assert_eq!(next.samples.last().expect("current").cpu_percent, None);
}

#[tokio::test]
async fn late_ownership_checks_never_hold_history_or_replace_newer_samples() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 100, 0, "term");
    let (arrived, waiting) = tokio::sync::oneshot::channel();
    let (permit, released) = tokio::sync::oneshot::channel();
    let slow = tree.service.task_resources(
        query(),
        ResourceOwner::Session {
            pane_pid: 10,
            confirm: Box::pin(async move {
                let _ = arrived.send(());
                released.await.unwrap_or(false)
            }),
        },
    );
    let faster = async {
        waiting.await.expect("checking pane");
        let stopped = tree
            .service
            .task_resources(query(), ResourceOwner::Inactive)
            .await
            .expect("newer state");
        assert_eq!(
            stopped.samples.last().expect("sample").status,
            ResourceStatus::Inactive
        );
        let _ = permit.send(true);
    };
    let (late, ()) = tokio::join!(slow, faster);
    assert!(matches!(
        late,
        Err(devbox_protocol::Fail::Domain(
            crate::ObserveError::StateChanged
        ))
    ));
}

#[tokio::test]
async fn group_cpu_uses_the_counter_interval_not_the_scan_interval() {
    let mut tree = Tree::new();
    tree.process(10, "node", 10, 100, 0, SCOPE);
    let clock = AtomicU64::new(0);
    tree.service.proc.clock = Arc::new(move || match clock.fetch_add(1, Ordering::Relaxed) {
        0 => 100,
        1 => 1000,
        2 => 1100,
        _ => 3000,
    });
    let path = format!("/user.slice/{SCOPE}");
    tree.manager(&path, INVOCATION, Some(1_000_000), 2048);
    tree.service
        .task_resources(agent(), scope())
        .await
        .expect("first");
    tree.process(10, "node", 10, 100, 50, SCOPE);
    tree.manager(&path, INVOCATION, Some(501_000_000), 2048);
    let output = tree
        .service
        .task_resources(agent(), scope())
        .await
        .expect("second");
    assert_eq!(output.samples[1].cpu_percent, Some(25.0));
    assert_eq!(output.processes[0].cpu_percent, Some(50.0));
}

#[tokio::test]
async fn losing_the_unit_or_replacing_its_invocation_or_group_discards_the_whole_result() {
    let tree = Tree::new();
    tree.process(10, "node", 10, 100, 0, SCOPE);
    std::os::unix::fs::symlink("socket:[77]", tree.folder.path().join("10/fd/3")).expect("socket");
    let group = format!("/user.slice/{SCOPE}");
    for change in 0..3 {
        match change {
            1 => tree.manager(&group, "22222222222222222222222222222222", Some(5), 7),
            2 => tree.manager(&format!("/other.slice/{SCOPE}"), INVOCATION, Some(5), 7),
            _ => {}
        }
        let result = tree
            .service
            .task_resources(agent(), scope())
            .await
            .expect("read");
        assert!(result.processes.is_empty() && result.ports.is_empty() && !result.ports_complete);
        assert_eq!(
            result.samples.last().expect("sample").status,
            ResourceStatus::Unavailable
        );
    }
    tree.manager(&group, INVOCATION, None, 7);
    let active = tree
        .service
        .task_resources(agent(), scope())
        .await
        .expect("accounting unavailable");
    let sample = active.samples.last().expect("sample");
    assert_eq!(sample.status, ResourceStatus::Partial);
    assert_eq!(sample.cpu_percent, None);
    assert_eq!(sample.port_count, Some(1));
    assert!(active.ports_complete);
}

#[tokio::test]
async fn an_unreadable_session_candidate_cannot_disappear_into_complete_totals() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 100, 0, "term");
    tree.process(11, "node", 10, 130, 0, "term");
    std::os::unix::fs::symlink("socket:[77]", tree.folder.path().join("11/fd/3")).expect("socket");
    let file = tree.folder.path().join("11/stat");
    let stat = fs::read_to_string(&file).expect("stat");
    for malformed in [&b"bad"[..], &[0xff]] {
        fs::write(&file, malformed).expect("damage");
        let report = tree.session().await;
        let sample = report.samples.last().expect("sample");
        assert_eq!(sample.status, ResourceStatus::Partial);
        assert_eq!(
            (sample.process_count, sample.port_count, sample.memory_bytes),
            (None, None, None)
        );
        assert!(!report.ports_complete);
    }
    fs::write(&file, stat.replace(") S ", ") Z ")).expect("zombie");
    let report = tree.session().await;
    assert_eq!(
        report.samples.last().expect("sample").status,
        ResourceStatus::Observed
    );
    assert!(report.ports_complete && report.ports.is_empty());
}

#[tokio::test]
async fn parent_links_exclude_recycled_pids_and_self() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 100, 0, "term");
    tree.process(11, "cargo", 10, 120, 0, "term");
    tree.process(12, "node", 10, 150, 0, "term");
    for pid in [11, 12] {
        let file = tree.folder.path().join(format!("{pid}/stat"));
        let stat = fs::read_to_string(&file).expect("stat");
        fs::write(file, stat.replace(") S 10 ", ") S 12 ")).expect("ppid");
    }
    let report = tree.session().await;
    assert_eq!(report.processes.len(), 3);
    assert!(report.processes.iter().all(|p| p.parent_pid.is_none()));
}

#[tokio::test]
async fn limits_or_unreadable_ports_do_not_report_a_verified_empty_list() {
    let tree = Tree::new();
    tree.process(10, "bash", 10, 100, 1, "term");
    fs::remove_file(tree.folder.path().join("net/tcp6")).expect("missing");
    let result = tree.session().await;
    assert!(!result.ports_complete);
    assert_eq!(result.samples[0].port_count, None);
    assert_eq!(result.samples[0].status, ResourceStatus::Partial);
    for pid in 11..145 {
        tree.process(pid, "test", 10, 200, 1, "term");
    }
    let many = tree.session().await;
    assert!(many.limited && !many.ports_complete);
    assert_eq!(many.processes.len(), 128);
}

#[tokio::test]
async fn history_is_bounded_and_never_crosses_targets() {
    let service = ObserveService::default();
    for _ in 0..65 {
        service
            .task_resources(query(), ResourceOwner::Inactive)
            .await
            .expect("inactive");
    }
    let current = service
        .task_resources(query(), ResourceOwner::Inactive)
        .await
        .expect("current");
    assert_eq!(current.samples.len(), 60);
    let mut target = query();
    target.id = "other".into();
    let other = service
        .task_resources(target, ResourceOwner::Unavailable)
        .await
        .expect("other");
    assert_eq!(other.samples.len(), 1);
    assert_eq!(other.samples[0].status, ResourceStatus::Unavailable);
}

#[test]
fn a_unit_requires_its_real_group_and_the_same_invocation_or_an_owned_file() {
    let fields = format!(
        "Id=worker.service\nLoadState=loaded\nActiveState=active\nInvocationID={INVOCATION}\nControlGroup=/user.slice/worker.service\nFragmentPath=/mine/worker.service\n"
    );
    let unit_dir = std::path::Path::new("/mine");
    assert!(owner::from_show("worker.service", &fields, None, Some((unit_dir, None))).is_ok());
    assert!(owner::from_show("worker.service", &fields, Some(INVOCATION), None).is_ok());
    for wrong in [
        fields.replace("/mine/", "/elsewhere/"),
        fields.replace("/user.slice/", "/user.slice/../"),
        fields.replace("/worker.service\nFragment", "/other.service\nFragment"),
        fields.replace("Id=worker", "Id=foreign"),
    ] {
        assert!(owner::from_show("worker.service", &wrong, None, Some((unit_dir, None))).is_err());
    }
    assert!(owner::from_show("worker.service", &fields, Some("old"), None).is_err());
}
