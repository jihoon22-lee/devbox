use super::*;
#[cfg(unix)]
use crate::chat::model::{ChatProcess, ChatSummary};
#[cfg(unix)]
use devbox_core::agent_scope::AgentScope;

const SCOPE: &str = "devbox-test-agent-a0123456789abcdef0123456789abcdef-1.scope";
#[cfg(unix)]
const TASK: &str = "a0123456789abcdef0123456789abcdef";
const INVOCATION: &str = "11111111111111111111111111111111";

#[cfg(unix)]
#[test]
fn task_resources_are_bound_to_the_current_scope_generation() {
    let mut task = crate::chat::test_fixture::task(TASK, "chat", crate::state::AgentState::Running);
    task.chat = Some(ChatSummary {
        generation: 4,
        process: ChatProcess::On,
        waiting: 0,
        unknown: false,
    });
    let mut binding = crate::tracker::Binding::new(1);
    binding.generation = 9;
    binding.resources = crate::tracker::Resources::Owned;
    let active = target::eligible("test", &task, &binding);
    assert_eq!(active, Some(AgentScope::unit("test", TASK, 4)));
    task.chat.as_mut().expect("chat").process = ChatProcess::Off;
    assert!(target::eligible("test", &task, &binding).is_none());
    task.chat = None;
    task.terminal_id = Some("term".into());
    assert_eq!(
        target::eligible("test", &task, &binding),
        Some(AgentScope::unit("test", TASK, 9))
    );
    task.tool_exited = true;
    assert!(target::eligible("test", &task, &binding).is_none());
}

fn accounting(cpu: Option<u64>) -> Accounting {
    Accounting {
        invocation: Some(INVOCATION.into()),
        cpu_ns: cpu,
        memory: Some(123),
    }
}

#[test]
fn cpu_uses_elapsed_delta_and_resets_on_counter_restart_or_missing_accounting() {
    let mut sampler = ResourceSampler::default();
    let at = Instant::now();
    assert_eq!(
        sampler.record(SCOPE, accounting(Some(1_000_000_000)), at),
        (None, Some(123))
    );
    assert_eq!(
        sampler.record(
            SCOPE,
            accounting(Some(2_000_000_000)),
            at + Duration::from_secs(2)
        ),
        (Some(50.0), Some(123))
    );
    assert_eq!(
        sampler
            .record(SCOPE, accounting(Some(1)), at + Duration::from_secs(3))
            .0,
        None
    );
    assert_eq!(
        sampler
            .record(SCOPE, accounting(None), at + Duration::from_secs(4))
            .0,
        None
    );
    assert_eq!(
        sampler
            .record(SCOPE, accounting(Some(10)), at + Duration::from_secs(5))
            .0,
        None
    );
}

#[test]
fn same_timestamp_and_reused_or_departed_units_never_reuse_cpu_baseline() {
    let mut sampler = ResourceSampler::default();
    let at = Instant::now();
    sampler.record(SCOPE, accounting(Some(10)), at);
    assert_eq!(sampler.record(SCOPE, accounting(Some(20)), at).0, None);
    let mut reused = accounting(Some(1_000_000_000));
    reused.invocation = Some("22222222222222222222222222222222".into());
    assert_eq!(
        sampler.record(SCOPE, reused, at + Duration::from_secs(1)).0,
        None
    );
    sampler.retain(&[]);
    assert_eq!(
        sampler
            .record(SCOPE, accounting(Some(30)), at + Duration::from_secs(2))
            .0,
        None
    );
}

#[test]
fn named_properties_ignore_order_and_preserve_unavailable_values() {
    let parsed = parse(&format!("MemoryCurrent=123\nInvocationID={INVOCATION}\nActiveState=active\nCPUUsageNSec=456\nLoadState=loaded\n")).expect("named fields");
    assert_eq!((parsed.cpu_ns, parsed.memory), (Some(456), Some(123)));
    for unavailable in [
        "",
        "[not set]",
        "infinity",
        "18446744073709551615",
        "garbage",
    ] {
        let parsed = parse(&format!("LoadState=loaded\nActiveState=active\nCPUUsageNSec={unavailable}\nMemoryCurrent={unavailable}\n")).expect("unavailable counters");
        assert_eq!((parsed.cpu_ns, parsed.memory), (None, None));
    }
    assert!(
        parse("LoadState=not-found\nActiveState=inactive\nCPUUsageNSec=0\nMemoryCurrent=0\n")
            .is_err()
    );
    assert!(
        parse("LoadState=loaded\nActiveState=active\nMemoryCurrent=1\nMemoryCurrent=2\n").is_err()
    );
}

#[cfg(unix)]
fn provider(script: &str) -> (tempfile::TempDir, ResourceSampler) {
    let dir = tempfile::tempdir().expect("owned provider fixture");
    let path = dir.path().join("systemctl");
    devbox_test_support::write_executable(&path, &format!("#!/bin/sh\n{script}\n"));
    (
        dir,
        ResourceSampler {
            program: path,
            timeout: Duration::from_millis(100),
            previous: HashMap::new(),
            launches: HashMap::new(),
        },
    )
}

#[cfg(unix)]
#[tokio::test]
async fn fake_provider_queries_only_exact_named_properties_and_invalid_scopes_are_rejected() {
    let (_dir, mut sampler) = provider(
        "[ \"$*\" = '--user show --no-pager -p CPUUsageNSec -p MemoryCurrent -p LoadState -p ActiveState -p InvocationID -- devbox-test-agent-a0123456789abcdef0123456789abcdef-1.scope' ] || exit 2\nprintf 'MemoryCurrent=77\\nLoadState=loaded\\nActiveState=active\\nCPUUsageNSec=0\\n'",
    );
    assert_eq!(
        sampler
            .sample(
                "owned",
                SCOPE,
                1,
                &tokio_util::sync::CancellationToken::new()
            )
            .await,
        (None, Some(77))
    );
    assert!(matches!(
        sampler.query("--foreign.scope").await,
        Err(ResourceError::InvalidScope)
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn timeout_output_overflow_nonzero_and_missing_unit_clear_baselines() {
    for script in [
        "exec sleep 5",
        "head -c 20000 /dev/zero",
        "head -c 20000 /dev/zero >&2",
        "exit 3",
        "printf 'LoadState=not-found\\nActiveState=inactive\\nMemoryCurrent=0\\nCPUUsageNSec=0\\n'",
    ] {
        let (_dir, mut sampler) = provider(script);
        sampler.launches.insert(SCOPE.into(), 1);
        sampler.record(SCOPE, accounting(Some(5)), Instant::now());
        let started = Instant::now();
        assert_eq!(
            sampler
                .sample(
                    "owned",
                    SCOPE,
                    1,
                    &tokio_util::sync::CancellationToken::new()
                )
                .await,
            (None, None)
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(sampler.previous.is_empty());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn launch_change_resets_same_scope_even_when_provider_invocation_is_reused() {
    let (_dir, mut sampler) = provider(&format!(
        "printf 'LoadState=loaded\\nActiveState=active\\nInvocationID={INVOCATION}\\nCPUUsageNSec=1000000000\\nMemoryCurrent=9\\n'"
    ));
    let cancel = tokio_util::sync::CancellationToken::new();
    assert_eq!(sampler.sample("owned", SCOPE, 1, &cancel).await.0, None);
    assert_eq!(
        sampler.sample("owned", SCOPE, 1, &cancel).await.0,
        Some(0.0)
    );
    assert_eq!(sampler.sample("owned", SCOPE, 2, &cancel).await.0, None);
    cancel.cancel();
    assert_eq!(
        sampler.sample("owned", SCOPE, 2, &cancel).await,
        (None, None)
    );
    assert!(sampler.previous.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn canceled_query_kills_its_owned_subprocess_group() {
    let (dir, mut sampler) =
        provider("sleep 30 &\nprintf '%s %s' \"$$\" \"$!\" > \"$0.pid\"\nwait");
    sampler.timeout = Duration::from_secs(5);
    let pid_path = dir.path().join("systemctl.pid");
    let task = tokio::spawn(async move { sampler.query(SCOPE).await });
    let (pid, descendant) = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(contents) = std::fs::read_to_string(&pid_path) {
                let pids: Vec<i32> = contents
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if pids.len() == 2 {
                    break (pids[0], pids[1]);
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("provider entered");
    task.abort();
    assert!(task.await.expect_err("canceled").is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), async {
        while nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("owned provider killed and reaped");
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let stat = std::fs::read_to_string(format!("/proc/{descendant}/stat"));
            if stat.is_err()
                || stat.is_ok_and(|stat| {
                    stat.rsplit_once(')')
                        .is_some_and(|(_, fields)| fields.trim_start().starts_with('Z'))
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("owned pipe-inheriting descendant terminated");
}

/// A service with scopes on whose task `TASK` runs in the owned terminal `owned-term`.
#[cfg(unix)]
async fn live_task() -> LiveTask {
    use crate::{model::AgentTask, service::AgentsService, store, tracker::Binding};
    use devbox_core::{Db, Hub, Instance, Migration, Paths, paths::Env};
    use std::sync::Arc;
    struct TestEnv(PathBuf);
    impl Env for TestEnv {
        fn var(&self, key: &str) -> Option<String> {
            match key {
                "HOME" => Some(self.0.to_string_lossy().into_owned()),
                "XDG_RUNTIME_DIR" => Some(self.0.join("run").to_string_lossy().into_owned()),
                _ => None,
            }
        }
        fn uid(&self) -> u32 {
            1000
        }
    }
    let root = tempfile::tempdir().expect("owned fixture");
    let instance = Instance::parse(&format!(
        "test-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ))
    .expect("owned fixture");
    let _tmux = devbox_test_support::TmuxCleanup(format!("devbox-{}", instance.as_str()));
    let paths = Paths::resolve(instance, &TestEnv(root.path().into())).expect("owned fixture");
    paths.ensure_dirs().expect("owned fixture");
    std::fs::write(
        paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("owned fixture");
    let migrations: Vec<Migration> = crate::MIGRATIONS
        .iter()
        .chain(devbox_projects::MIGRATIONS)
        .chain(devbox_terminal::MIGRATIONS)
        .copied()
        .collect();
    let db =
        Db::open(&paths.db_path, &paths.backups_dir, "test", &migrations).expect("owned fixture");
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(devbox_projects::ProjectsService::new(
        db.clone(),
        hub.clone(),
        paths.home.clone(),
        vec![],
    ));
    let terminal = Arc::new(devbox_terminal::TerminalService::new(
        db.clone(),
        hub.clone(),
        paths.clone(),
        projects.clone(),
        devbox_core::config::TerminalConfig::default(),
    ));
    let shell = crate::command_path::fixture_shell(&paths.home);
    let svc = AgentsService::new(
        db,
        hub,
        paths,
        projects,
        terminal.clone(),
        vec![],
        crate::AgentRuntime {
            mask: std::sync::Arc::new(|text| Box::pin(async move { Some(text) })),
            devbox_bin: "/owned/devbox".into(),
            use_scope: true,
            cleanup_after_close: false,
            shell,
            lookups: Arc::new(crate::command_path::LookupCache::stopped()),
            conversations: Default::default(),
        },
    );
    let task: AgentTask = serde_json::from_str(r#"{"id":"a0123456789abcdef0123456789abcdef","projectId":"p","title":"inline","profile":"codex","baseBranch":"main","branch":null,"worktreePath":null,"location":"project","workdir":"/owned","sessionId":null,"terminalId":"owned-term","state":"running","reason":null,"attention":null,"port":20000,"prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,"updatedMs":0,"closedMs":null}"#).expect("owned fixture");
    svc.db
        .write(move |tx| {
            store::put(tx, &task)?;
            // Inline preparation retains Planned; this enum records Git worktree ownership.
            store::put_binding(tx, TASK, &Binding::new(0))
        })
        .await
        .expect("owned fixture");
    terminal.tmux().start_direct().await.expect("owned server");
    terminal
        .tmux()
        .new_session("owned-term", root.path(), Some("sleep 60"), &[])
        .await
        .expect("owned fixture");
    LiveTask { _tmux, root, svc }
}

#[cfg(unix)]
struct LiveTask {
    _tmux: devbox_test_support::TmuxCleanup,
    root: tempfile::TempDir,
    svc: crate::service::AgentsService,
}

#[cfg(unix)]
#[tokio::test]
async fn review_regression_live_review_agents_are_sampled_until_exit() {
    use crate::store;
    let LiveTask {
        _tmux,
        root: _root,
        svc,
    } = live_task().await;
    let unit = AgentScope::unit(svc.paths.instance.as_str(), TASK, 1);
    let (_provider_dir, sampler) = provider(&format!(
        "case \"$2\" in list-units) echo '[{{\"unit\":\"{unit}\",\"active\":\"active\"}}]';; *) printf 'LoadState=loaded\\nActiveState=active\\nInvocationID={INVOCATION}\\nCPUUsageNSec=1000000000\\nMemoryCurrent=77\\n';; esac"
    ));
    *svc.resource_samples.lock().await = sampler;
    let running = svc.resources().await.expect("live inline resources");
    assert_eq!(running.items.len(), 1);
    svc.review(TASK)
        .await
        .expect("user enters review without stopping the tool");
    let task = svc.get(TASK).await.expect("review task");
    assert_eq!(task.state, crate::state::AgentState::Review);
    assert!(!task.tool_exited);
    let result = svc.resources().await;
    let items = result.expect("owned fixture").items;
    assert_eq!(items.len(), 1, "live Review tool scope must remain sampled");
    assert_eq!(items[0].memory_bytes, Some(77));
    for mode in [
        "exited",
        "wrong-terminal",
        "unowned-worktree",
        "owned-worktree",
    ] {
        svc.db
            .write(move |tx| {
                let mut task = store::get(tx, TASK)?.expect("owned task");
                task.tool_exited = mode == "exited";
                task.terminal_id = Some(
                    if mode == "wrong-terminal" {
                        "absent-term"
                    } else {
                        "owned-term"
                    }
                    .into(),
                );
                task.worktree_path = (mode.ends_with("worktree")).then(|| "/owned/worktree".into());
                task.branch = (mode.ends_with("worktree")).then(|| "agent/owned".into());
                task.location = if mode.ends_with("worktree") {
                    crate::model::TaskLocation::Worktree
                } else {
                    crate::model::TaskLocation::Project
                };
                let mut binding = store::binding(tx, TASK)?.expect("owned binding");
                binding.resources = if mode == "owned-worktree" {
                    crate::tracker::Resources::Owned
                } else {
                    crate::tracker::Resources::Planned
                };
                store::put_binding(tx, TASK, &binding)?;
                store::put(tx, &task)
            })
            .await
            .expect("owned eligibility change");
        let sampled = svc.resources().await.expect("resources").items;
        assert_eq!(
            sampled.len(),
            usize::from(mode == "owned-worktree"),
            "{mode}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn resources_add_up_every_live_scope() {
    let live = live_task().await;
    let instance = live.svc.paths.instance.as_str();
    let unit = |generation| AgentScope::unit(instance, TASK, generation);
    let row = |generation, active| serde_json::json!({"unit": unit(generation), "active": active});
    let list = serde_json::json!([row(1, "active"), row(2, "active"), row(3, "failed")]);
    // Twenty seconds of CPU over the hundred since the baseline: 20 percent. Asking about the
    // failed third scope would fail and leave both sums unknown.
    for (second_cpu, expected) in [("[not set]", None), ("10000000000", Some(30.0))] {
        let (_dir, mut sampler) = provider(&format!(
            "case \"$*\" in *list-units*) echo '{list}';; \
             *-1.scope) printf 'LoadState=loaded\\nActiveState=active\\nInvocationID={INVOCATION}\\nCPUUsageNSec=20000000000\\nMemoryCurrent=104857600\\n';; \
             *-2.scope) printf 'LoadState=loaded\\nActiveState=active\\nInvocationID={INVOCATION}\\nCPUUsageNSec={second_cpu}\\nMemoryCurrent=52428800\\n';; \
             *) exit 1;; esac"
        ));
        sampler.timeout = Duration::from_secs(10);
        let past = Instant::now()
            .checked_sub(Duration::from_secs(100))
            .expect("the machine has run that long");
        for generation in [1, 2] {
            sampler.launches.insert(unit(generation), 0);
            sampler.record(&unit(generation), accounting(Some(0)), past);
        }
        *live.svc.resource_samples.lock().await = sampler;
        let items = live.svc.resources().await.expect("resources").items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].memory_bytes, Some(150 * 1024 * 1024));
        match expected {
            None => assert_eq!(items[0].cpu_percent, None),
            Some(expected) => {
                let sum = items[0].cpu_percent.expect("both were read");
                assert!((sum - expected).abs() < 3.0, "{sum}");
            }
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn scopes_are_listed_only_for_a_live_task() {
    use crate::{model::AgentMode, state::AgentState, store};
    let live = live_task().await;
    let unit = AgentScope::unit(live.svc.paths.instance.as_str(), TASK, 2);
    let (dir, mut sampler) = provider(&format!(
        "case \"$2\" in list-units) echo x >> \"$0.lists\"; echo '[{{\"unit\":\"{unit}\",\"active\":\"active\"}}]';; *) printf 'LoadState=loaded\\nActiveState=active\\nMemoryCurrent=77\\n';; esac"
    ));
    sampler.timeout = Duration::from_secs(10);
    *live.svc.resource_samples.lock().await = sampler;
    let lists = || std::fs::read_to_string(dir.path().join("systemctl.lists")).unwrap_or_default();
    let write = async |process: ChatProcess, state: AgentState| {
        let written = live.svc.db.write(move |tx| {
            let mut task = store::get(tx, TASK)?.expect("owned task");
            task.mode = AgentMode::Chat;
            task.terminal_id = None;
            task.state = state;
            task.chat = Some(ChatSummary {
                generation: 2,
                process,
                waiting: 0,
                unknown: false,
            });
            store::put(tx, &task)
        });
        written.await.expect("owned write");
    };
    for (process, state) in [
        (ChatProcess::Off, AgentState::Idle),
        (ChatProcess::Unknown, AgentState::Idle),
        (ChatProcess::On, AgentState::Closed),
    ] {
        write(process, state).await;
        let items = live.svc.resources().await.expect("resources").items;
        assert_eq!((items.len(), lists().as_str()), (0, ""), "{process:?}");
    }
    write(ChatProcess::On, AgentState::Idle).await;
    let items = live.svc.resources().await.expect("resources").items;
    assert_eq!((items.len(), lists().as_str()), (1, "x\n"));
    assert_eq!(items[0].memory_bytes, Some(77));
    let launches = &live.svc.resource_samples.lock().await.launches;
    assert_eq!(
        launches.get(&unit),
        Some(&2),
        "the generation is the launch"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn only_a_scopes_own_cgroup_is_taken() {
    let own = format!("/user.slice/app.slice/{SCOPE}");
    for (answer, taken) in [
        (own.as_str(), true),
        ("", false),
        ("/", false),
        ("/user.slice", false),
        (&own[1..], false),
        (&format!("/user.slice/../{SCOPE}"), false),
        (&format!("{own}/inner"), false),
    ] {
        let (_dir, sampler) = provider(&format!(
            "[ \"$*\" = '--user show -p ControlGroup --value -- {SCOPE}' ] || exit 2\necho '{answer}'"
        ));
        let group = control_group(&sampler.program, SCOPE, Duration::from_secs(10)).await;
        let expected = taken.then(|| PathBuf::from(&own[1..]));
        assert_eq!(group.ok(), expected, "{answer}");
    }
}
