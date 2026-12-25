use super::*;
use futures::future::BoxFuture;
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

/// An owned executable that leaves `<path>.invoked` behind if anything ever runs it.
fn tool(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("owned fixture folder");
    let path = dir.join(name);
    devbox_test_support::write_executable(&path, "#!/bin/sh\n: > \"$0.invoked\"\n");
    path
}

/// Counts the shells it would start.
struct Counted {
    started: AtomicUsize,
    path: PathBuf,
}
impl ShellProbe for Counted {
    fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
        panic!("one shell answers for every program")
    }
    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        self.started.fetch_add(1, Ordering::SeqCst);
        let answers = programs
            .iter()
            .map(|_| ShellAnswer::Answered(Some(self.path.clone())))
            .collect();
        Box::pin(async move { answers })
    }
}

#[tokio::test]
async fn one_shell_answers_for_every_tool() {
    let root = tempfile::tempdir().expect("owned fixture");
    let pnpm = tool(&root.path().join("bin"), "pnpm");
    let probe = Arc::new(Counted {
        started: AtomicUsize::new(0),
        path: pnpm.clone(),
    });
    let shell: Arc<dyn ShellProbe> = probe.clone();
    let cache = LookupCache::stopped();
    let found = cache
        .look_all(&["claude", "git", "pnpm"], OsStr::new("/nowhere"), &shell)
        .await;
    assert_eq!(probe.started.load(Ordering::SeqCst), 1);
    assert_eq!(found.len(), 3);
    assert!(!pnpm.with_extension("invoked").exists());

    // A real shell, in an owned home whose startup file prints a marker before the script does.
    let home = root.path().join("home");
    let bin = home.join("bin");
    let first = tool(&bin, "fixture-first");
    let second = tool(&bin, "fixture-second");
    std::fs::write(
        home.join(".bash_profile"),
        format!(
            "export PATH={}:$PATH\nprintf 'motd \\036 text\\n'\nprintf '\\036/usr/bin/true\\036'\n",
            devbox_core::sh_quote(bin.to_str().expect("fixture path"))
        ),
    )
    .expect("owned startup file");
    let mut command = probe_command(&["fixture-first", "fixture-absent", "fixture-second"]);
    command
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin");
    assert_eq!(
        ask(command, 3).await,
        [
            ShellAnswer::Answered(Some(first.clone())),
            ShellAnswer::Answered(None),
            ShellAnswer::Answered(Some(second.clone())),
        ]
    );
    assert!(!first.with_extension("invoked").exists());
    assert!(!second.with_extension("invoked").exists());
}

#[test]
fn a_missing_pair_answers_for_no_program() {
    let none = [ShellAnswer::NoAnswer, ShellAnswer::NoAnswer];
    // One pair short, alone or behind what a startup file printed.
    for stdout in [
        "\x1e/a/one\x1e",
        "motd \x1e\x1e/a/one\x1e",
        "\x1e/x\x1e motd \x1e/a/one\x1e",
    ] {
        assert_eq!(answers(Some(stdout.into()), 2), none, "{stdout:?}");
    }
    assert_eq!(answers(None, 2), none);
}

#[tokio::test]
async fn the_answers_refresh_the_cache_and_silence_keeps_it() {
    struct Silent;
    impl ShellProbe for Silent {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(async { ShellAnswer::NoAnswer })
        }
    }
    let root = tempfile::tempdir().expect("owned fixture");
    let service = root.path().join("service");
    let login = tool(&service, "fixture-cli");
    let interactive = tool(&root.path().join("interactive"), "fixture-cli");
    let path = service.as_os_str();
    let cache = LookupCache::stopped();
    let shell = Counted {
        started: AtomicUsize::new(0),
        path: interactive.clone(),
    };
    let found = cache.look_all(&["fixture-cli"], path, &shell).await;
    assert_eq!(found[0].service, Ok(Some(login.clone())));
    let silent = cache.look_all(&["fixture-cli"], path, &Silent).await;
    assert!(silent[0].cached);
    assert_eq!(
        silent[0].shell,
        ShellAnswer::Answered(Some(interactive.clone()))
    );
    assert_eq!(
        silent[0].resolved().map(|found| found.program),
        Some(interactive.clone())
    );
    // The kept answer is the earlier shell's: `command_v` panics if a shell is asked for it.
    let kept = cache.resolve("fixture-cli", path, &shell).await;
    assert_eq!(kept.map(|found| found.program), Some(interactive));
}

#[tokio::test]
async fn a_shell_that_never_returns_leaves_the_service_path() {
    struct Hung;
    impl ShellProbe for Hung {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(std::future::pending())
        }
        fn command_v_all<'a>(&'a self, _: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
            Box::pin(std::future::pending())
        }
    }
    let root = tempfile::tempdir().expect("owned fixture");
    let login = tool(root.path(), "fixture-cli");
    let found = LookupCache::stopped()
        .look_all(&["fixture-cli"], root.path().as_os_str(), &Hung)
        .await;
    assert_eq!(found[0].shell, ShellAnswer::NoAnswer);
    assert_eq!(found[0].resolved().map(|found| found.program), Some(login));
}

#[tokio::test(start_paused = true)]
async fn a_path_not_searched_in_time_is_not_remembered_as_missing() {
    struct Nowhere;
    impl ShellProbe for Nowhere {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(async { ShellAnswer::Answered(None) })
        }
    }
    let root = tempfile::tempdir().expect("owned fixture");
    let login = tool(root.path(), "fixture-cli");
    let path = root.path().as_os_str();
    let cache = LookupCache::stopped();
    // Simulate a queue that never gets to start its work.
    let probes = Probes::new(0);
    let found = cache
        .look_all_in(&probes, &["fixture-cli"], path, &Nowhere)
        .await;
    assert_eq!(found[0].service, Err(Unseen));
    assert_eq!(found[0].resolved(), None);
    tokio::time::resume();
    let next = cache.resolve("fixture-cli", path, &Nowhere).await;
    assert_eq!(next.map(|found| found.program), Some(login));
}

#[tokio::test]
async fn review_unreadable_paths_are_unknown_and_never_cached_missing() {
    let root = tempfile::tempdir().expect("fixture");
    let looped = root.path().join("fixture-cli");
    std::os::unix::fs::symlink(&looped, &looped).expect("loop");
    let probe = Counted {
        started: AtomicUsize::new(0),
        path: looped.clone(),
    };
    let cache = LookupCache::stopped();
    let path = root.path().as_os_str();
    let answers = cache
        .look_all(&["fixture-cli", "other"], path, &probe)
        .await;
    assert_eq!(answers[0].service, Err(Unseen));
    assert_eq!(answers[0].shell, ShellAnswer::NoAnswer);
    assert_eq!(answers[1].service, Ok(None));
    std::fs::remove_file(&looped).expect("remove fixture");
    tool(root.path(), "fixture-cli");
    struct Empty;
    impl ShellProbe for Empty {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(async { ShellAnswer::Answered(None) })
        }
    }
    assert!(cache.resolve("fixture-cli", path, &Empty).await.is_some());
}

#[tokio::test]
async fn round2_two_stuck_directories_do_not_starve_a_healthy_tool() {
    let root = tempfile::tempdir().expect("fixture");
    let healthy = tool(&root.path().join("healthy"), "fixture-cli");
    let probes = Probes::new(2);
    let (release, block) = std::sync::mpsc::channel::<()>();
    let (more, other) = std::sync::mpsc::channel::<()>();
    let stuck = |name: &str, rx: std::sync::mpsc::Receiver<()>| {
        probes.check(root.path().join(name), move || {
            let _ = rx.recv_timeout(Duration::from_secs(15));
            Ok(())
        })
    };
    let (a, b) = tokio::join!(stuck("slow", block), stuck("other", other));
    assert_eq!((a, b), (Err(Unseen), Err(Unseen)));
    assert_eq!(probes.busy.lock().expect("registry").len(), 2);
    assert_eq!(probes.slots.available_permits(), 2);
    let calls = Arc::new(AtomicUsize::new(0));
    let called = calls.clone();
    assert_eq!(
        probes
            .check(root.path().join("slow"), move || {
                called.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
            .await,
        Err(Unseen)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        probes.file(healthy.clone(), usable).await,
        Ok(Some(healthy.clone()))
    );
    let path =
        std::env::join_paths(["slow", "healthy"].map(|name| root.path().join(name))).expect("PATH");
    assert_eq!(
        probes.search(&["fixture-cli", "absent"], &path).await,
        [Ok(Some(healthy)), Err(Unseen)]
    );
    drop((release, more));
}

#[test]
fn round2_hung_probes_are_bounded_and_do_not_block_runtime_shutdown() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let probes = Probes::new(2);
    let mut guards = vec![];
    for i in 0..MAX_WORKERS {
        let (guard, wait) = std::sync::mpsc::channel::<()>();
        guards.push(guard);
        let blocked = probes.check(PathBuf::from(format!("/owned-{i}")), move || {
            let _ = wait.recv_timeout(Duration::from_secs(30));
            Ok(())
        });
        assert_eq!(runtime.block_on(blocked), Err(Unseen));
    }
    assert_eq!(
        runtime.block_on(probes.check(PathBuf::from("/overflow"), || Ok(()))),
        Err(Unseen)
    );
    drop(runtime);
    // All eight workers are still blocked even after the runtime has shut down.
    assert_eq!(probes.busy.lock().expect("registry").len(), MAX_WORKERS);
    drop(guards);
}
