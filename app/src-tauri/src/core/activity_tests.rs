use super::*;

fn obs(kind: ObservationKind, app: Option<&str>, title: Option<&str>, at: i64) -> Observation {
    Observation {
        seq: 0,
        at_ms: at,
        kind,
        app: app.map(Into::into),
        title: title.map(Into::into),
        last_input_ms: at,
    }
}
fn fg(app: &str, title: &str, at: i64) -> Observation {
    obs(ObservationKind::Foreground, Some(app), Some(title), at)
}
fn rules(processes: &[&str], redact: &[&str]) -> PrivacyRules {
    PrivacyRules {
        excluded_processes: processes.iter().map(|s| s.to_string()).collect(),
        redact_title_patterns: redact.iter().map(|s| s.to_string()).collect(),
        ..PrivacyRules::default()
    }
}

#[test]
fn missing_or_broken_rules_fail_closed_without_queuing_app_or_title() {
    let mut c = Collector::default(); // consent=false, rules=None
    assert!(
        c.accept(fg("KeePass.exe", "secret", 1_000)).is_none(),
        "no consent: nothing queued"
    );
    assert_eq!(c.pending(), 0);
    assert_eq!(c.set_consent(true), Hook::Start);
    assert!(
        c.accept(fg("KeePass.exe", "secret", 2_000)).is_none(),
        "rules missing: fail-closed drops unscreened app name and title"
    );
    assert_eq!(c.pending(), 0);

    c.configure(Some(&rules(&[], &["sec"])));
    assert_eq!(c.accept(fg("code.exe", "secret", 3_000)), Some(1));
    assert_eq!(
        c.drain(10).events[0].title.as_deref(),
        Some("[redacted]ret"),
        "rules apply"
    );

    // Broken rules clear compiled rules, close any open session with a nameless boundary,
    // and drop subsequent named observations until valid rules arrive.
    c.configure(Some(&rules(&[], &["(unclosed"])));
    assert!(c.accept(fg("KeePass.exe", "secret", 4_000)).is_none());
    let events = c.drain(10).events;
    assert_eq!(events.len(), 2);
    assert_eq!(
        (
            events[1].kind,
            events[1].app.as_deref(),
            events[1].title.as_deref()
        ),
        (ObservationKind::Idle, None, None),
        "broken rules emit only a nameless close boundary"
    );

    c.configure(Some(&rules(&[], &[])));
    c.configure(None);
    assert!(
        c.accept(fg("KeePass.exe", "secret", 5_000)).is_none(),
        "withdrawn rules drop unscreened observations"
    );

    let masked = PrivacyRules {
        mask_all_titles: true,
        ..PrivacyRules::default()
    };
    c.configure(Some(&masked));
    assert!(c.accept(fg("code.exe", "secret", 6_000)).is_some());
    assert_eq!(
        c.drain(10).events.last().expect("masked").title,
        None,
        "an emptied title is no title"
    );
    c.ack(c.drain(10).upto);
    assert_eq!(c.pending(), 0);
}

#[test]
fn excluded_process_never_reaches_the_buffer() {
    let mut c = Collector::default();
    c.set_consent(true);
    c.configure(Some(&rules(&["KeePass.exe"], &[])));
    c.accept(fg("code.exe", "notes", 1_000));
    c.accept(fg("keepass.EXE", "bank vault", 2_000));
    c.accept(fg("keepass.exe", "bank vault 2", 2_500));
    c.accept(obs(
        ObservationKind::Input,
        Some("keepass.exe"),
        Some("bank vault 2"),
        3_000,
    ));
    c.accept(fg("code.exe", "notes", 4_000));
    let batch = c.drain(10);
    let text = format!("{:?}", batch.events).to_lowercase();
    assert!(
        !text.contains("keepass") && !text.contains("bank"),
        "{text}"
    );
    let kinds: Vec<_> = batch
        .events
        .iter()
        .map(|e| (e.kind, e.at_ms, e.app.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (ObservationKind::Foreground, 1_000, Some("code.exe")),
            (ObservationKind::Idle, 2_000, None),
            (ObservationKind::Foreground, 4_000, Some("code.exe")),
        ]
    );
    assert_eq!(batch.events[1].title, None);
    c.accept(fg("keepass.exe", "vault", 5_000));
    c.accept(obs(ObservationKind::Input, None, None, 6_000));
    c.accept(obs(ObservationKind::Idle, None, Some("stray title"), 7_000));
    let tail: Vec<_> = c.drain(10).events[3..]
        .iter()
        .map(|e| (e.kind, e.title.clone()))
        .collect();
    assert_eq!(
        tail,
        vec![(ObservationKind::Idle, None), (ObservationKind::Idle, None)]
    );
}

fn daemon_sessions(events: &[Observation]) -> Vec<(String, i64, i64)> {
    use devbox_activity::model::sessionizer::Sessionizer;
    let mut s = Sessionizer::new();
    let mut open: Option<(String, String)> = None;
    let mut out = Vec::new();
    for e in events {
        let (at, last) = (e.at_ms, e.last_input_ms);
        match e.kind {
            ObservationKind::Foreground => {
                let named = (
                    e.app.clone().unwrap_or_else(|| "unknown".into()),
                    e.title.clone().unwrap_or_default(),
                );
                out.extend(s.observe_with_input(named.0.clone(), named.1.clone(), at, last));
                open = Some(named);
            }
            ObservationKind::Input => {
                let named = e
                    .app
                    .clone()
                    .map(|a| (a, e.title.clone().unwrap_or_default()));
                if let Some((a, t)) = open.clone().or(named) {
                    out.extend(s.observe_with_input(a, t, at, last));
                }
            }
            ObservationKind::Idle => {
                out.extend(s.close_at_last_input(last));
                open = None;
            }
            ObservationKind::Pause => {
                out.extend(s.finish_all(at));
                open = None;
            }
        }
    }
    out.into_iter()
        .filter(|c| c.end_ts > c.start_ts)
        .map(|c| (c.app, c.start_ts, c.end_ts))
        .collect()
}

#[test]
fn excluded_foreground_ends_the_previous_session_at_its_last_input() {
    let mut c = Collector::default();
    c.set_consent(true);
    c.configure(Some(&rules(&["LockApp.exe"], &[])));
    c.accept(fg("code.exe", "main.rs", 0));
    c.accept(obs(
        ObservationKind::Input,
        Some("code.exe"),
        Some("main.rs"),
        60_000,
    ));
    let mut lock = fg("LockApp.exe", "", 180_000);
    lock.last_input_ms = 60_000;
    c.accept(lock);
    let mut back = fg("code.exe", "main.rs", 360_000);
    back.last_input_ms = 359_000;
    c.accept(back);
    c.accept(obs(
        ObservationKind::Input,
        Some("code.exe"),
        Some("main.rs"),
        400_000,
    ));
    c.set_paused(true, 400_000);
    let events = c.drain(100).events;
    assert_eq!(events[2].last_input_ms, 60_000, "{events:?}");
    assert_eq!(
        daemon_sessions(&events),
        vec![
            ("code.exe".to_string(), 0, 60_000),
            ("code.exe".to_string(), 360_000, 400_000),
        ],
        "no idle tail, no locked time"
    );
}

#[test]
fn consent_withdrawal_clears_the_queue_and_pause_emits_one_pause() {
    let mut c = Collector::default();
    c.configure(Some(&PrivacyRules::default()));
    assert_eq!(
        c.set_paused(true, 500),
        Hook::Keep,
        "no consent: no hook, no pause"
    );
    assert_eq!(c.pending(), 0);
    assert_eq!(c.set_paused(false, 600), Hook::Keep);
    assert_eq!(c.set_consent(true), Hook::Start);
    c.accept(fg("code.exe", "a", 1_000));
    assert_eq!(c.set_paused(true, 2_000), Hook::Stop);
    assert_eq!(c.set_paused(true, 2_500), Hook::Keep);
    assert!(c.consent() && c.paused() && !c.running());
    assert!(
        c.accept(fg("code.exe", "b", 3_000)).is_none(),
        "paused: dropped"
    );
    let batch = c.drain(10);
    let kinds: Vec<_> = batch.events.iter().map(|e| (e.kind, e.at_ms)).collect();
    assert_eq!(
        kinds,
        vec![
            (ObservationKind::Foreground, 1_000),
            (ObservationKind::Pause, 2_000)
        ]
    );
    assert_eq!(
        (batch.events[1].app.clone(), batch.events[1].last_input_ms),
        (None, 1_000)
    );

    assert_eq!(c.set_paused(false, 4_000), Hook::Start);
    c.accept(fg("code.exe", "c", 4_000));
    assert_eq!(c.set_consent(false), Hook::Stop);
    assert_eq!(c.pending(), 1, "withdrawal keeps only a nameless boundary");
    assert!(c.accept(fg("code.exe", "d", 5_000)).is_none());
    assert_eq!(c.set_consent(true), Hook::Start);
    assert_eq!(c.accept(fg("code.exe", "e", 6_000)), Some(5));

    let (restored, hook) = Collector::restore(true, true);
    assert_eq!(
        (hook, restored.pending(), restored.running()),
        (Hook::Keep, 0, false)
    );
    let (restored, hook) = Collector::restore(true, false);
    assert_eq!((hook, restored.running()), (Hook::Start, true));
    assert_eq!(Collector::restore(false, false).1, Hook::Keep);
}

#[test]
fn failed_saves_keep_a_stop_and_never_start() {
    use std::sync::Mutex;
    let collector = Mutex::new(Collector::restore(true, false).0);
    lock(&collector).configure(Some(&PrivacyRules::default()));
    lock(&collector).accept(fg("code.exe", "a", 1_000));
    let (mut tries, mut hooks) = (0, Vec::new());
    let result = change(
        &collector,
        Some(false),
        None,
        2_000,
        || {
            tries += 1;
            Err(std::io::Error::other("disk full"))
        },
        |h| hooks.push(h),
    );
    assert!(result.is_err());
    assert_eq!((tries, hooks.clone()), (SAVE_ATTEMPTS, vec![Hook::Stop]));
    let c = lock(&collector);
    assert!(
        !c.consent() && !c.running() && c.pending() == 1,
        "stopped with only a nameless boundary"
    );
    drop(c);

    let (mut tries, mut hooks) = (0, Vec::new());
    let ok = change(
        &collector,
        Some(false),
        None,
        3_000,
        || {
            tries += 1;
            if tries < 2 {
                Err(std::io::Error::other("busy"))
            } else {
                Ok(())
            }
        },
        |h| hooks.push(h),
    );
    assert!(ok.is_ok() && tries == 2 && hooks == vec![Hook::Keep]);

    let (mut tries, mut hooks) = (0, Vec::new());
    let result = change(
        &collector,
        Some(true),
        Some(false),
        4_000,
        || {
            tries += 1;
            Err(std::io::Error::other("disk full"))
        },
        |h| hooks.push(h),
    );
    assert!(result.is_err() && tries == SAVE_ATTEMPTS && hooks.is_empty());
    assert!(!lock(&collector).running());
    let mut hooks = Vec::new();
    change(
        &collector,
        Some(true),
        None,
        5_000,
        || Ok(()),
        |h| hooks.push(h),
    )
    .unwrap();
    assert_eq!(hooks, vec![Hook::Start]);

    let mut hooks = Vec::new();
    let result = change(
        &collector,
        None,
        Some(true),
        6_000,
        || Err(std::io::Error::other("x")),
        |h| hooks.push(h),
    );
    assert!(result.is_err() && hooks == vec![Hook::Stop] && lock(&collector).paused());
}

#[test]
fn run_id_fits_the_daemon_charset() {
    let id = run_id(u128::MAX, u32::MAX, u64::MAX);
    assert!(!id.is_empty() && id.len() <= 64, "{id}");
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "{id}"
    );
    assert_ne!(run_id(1, 2, 3), run_id(1, 2, 4));
}

#[test]
fn legacy_knowledge_detects_any_suffixed_store() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mk = |name: &str| std::fs::create_dir_all(root.join(name)).unwrap();
    assert!(!legacy_knowledge(root), "empty");
    assert!(!legacy_knowledge(&root.join("missing")));
    mk("com.devbox.v08.knowledge.iabc");
    mk("com.devbox.v08.knowledge");
    std::fs::write(
        root.join("com.devbox.v08.knowledge/active-stores.json"),
        "{}",
    )
    .unwrap();
    mk("com.devbox.v08.knowledge.ixyz/active-stores.json");
    std::fs::write(root.join("com.devbox.v08.knowledge.i"), "").unwrap();
    assert!(
        !legacy_knowledge(root),
        "no file, no suffix, or a folder named like the file"
    );
    #[cfg(unix)]
    {
        let real = tempfile::tempdir().unwrap();
        std::fs::write(real.path().join("active-stores.json"), "{}").unwrap();
        std::os::unix::fs::symlink(real.path(), root.join("com.devbox.v08.knowledge.ilink"))
            .unwrap();
        mk("com.devbox.v08.knowledge.ifile");
        std::os::unix::fs::symlink(
            real.path().join("active-stores.json"),
            root.join("com.devbox.v08.knowledge.ifile/active-stores.json"),
        )
        .unwrap();
        assert!(!legacy_knowledge(root), "links are not followed");
    }
    std::fs::write(
        root.join("com.devbox.v08.knowledge.iabc/active-stores.json"),
        "{}",
    )
    .unwrap();
    assert!(legacy_knowledge(root), "one suffixed store is enough");
}
