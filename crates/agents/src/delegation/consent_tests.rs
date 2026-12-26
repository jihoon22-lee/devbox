//! Confirmation, identity and revocation races in the delegation switch.
use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};

#[tokio::test]
async fn the_answer_goes_to_the_profile_that_asked() {
    let mut f = Fixture::new();
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.id = "review".into();
    profile.command = "claude --settings review.json".into();
    std::sync::Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let dir = f.svc.paths.home.join("start");
    write(&dir, "review.json", "{}");
    let mut review = choice(&dir, "review", "default");
    review.step = Some(Rights::All);
    review.shared = true;
    review.name = "review".into();
    let mut p = start(&dir, vec![choice(&dir, "claude", "default"), review]);
    p.settings.as_mut().expect("settings").permission = Some("wide".into());
    let Err(Fail::Domain(AgentsError::FolderTrust { files, digest, .. })) =
        f.svc.start(p.clone()).await
    else {
        panic!("review question")
    };
    assert_eq!(&*files, ["review.json"]);
    p.trust = Some(TrustAnswer {
        digest,
        answer: TrustChoice::Use,
    });
    let task = f.svc.start(p).await.expect("one answer is enough");
    let saved = f
        .svc
        .delegation(GetAgent { id: task.id })
        .await
        .expect("settings");
    assert!(saved.enabled && saved.pairs.len() == 2);
    assert!(saved.pairs.iter().all(|target| target.recheck.is_none()));
}

#[tokio::test]
async fn round_two_a_stale_parent_answer_reasks_before_start() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let dir = f.svc.paths.home.join("start");
    write(&dir, ".synthetic/config.json", "{}");
    let mut p = start(&dir, vec![choice(&dir, "claude", "default")]);
    let Fail::Domain(first) = f.svc.start(p.clone()).await.expect_err("question") else {
        panic!("domain")
    };
    let original = answer(first, &mut vec![]);
    let open = ToOpen {
        location: crate::model::TaskLocation::Directory,
        family: Family::Synthetic,
        profile: "synth",
        acp: None,
        work: &dir,
        owner: &dir,
        command: "synthetic",
        permission: Some("narrow"),
    };
    f.svc
        .folder_trust(open, Some(original.clone()), false)
        .await
        .expect("save")
        .used()
        .expect("use");
    let extra = write(&dir, ".synthetic/rights.json", "{}");
    let Fail::Domain(second) = f.svc.start(p.clone()).await.expect_err("more files") else {
        panic!("domain")
    };
    let mut stale = answer(second, &mut vec![original.digest.clone()]);
    stale.answer = TrustChoice::Without;
    fs::remove_file(extra).expect("remove B");
    p.trust = Some(stale);
    let refused = f.svc.start(p).await;
    assert!(
        matches!(refused,Err(Fail::Domain(AgentsError::FolderTrust{digest,..})) if digest==original.digest)
    );
    assert_eq!(count(&f).await, 0);
}

#[tokio::test]
async fn round_three_a_stale_target_answer_reasks_the_same_of_two_saved_targets() {
    let (f, dir) = parent("narrow").await;
    let other = f.svc.paths.home.join("other");
    write(&dir, ".claude/settings.json", "{}");
    write(&other, ".claude/settings.json", "{}");
    let target = choice(&dir, "claude", "default");
    let second = choice(&other, "claude", "default");
    let mut p = request(vec![target.clone(), second.clone()]);
    let original = answer(refused(&f, p.clone()).await, &mut vec![]);
    confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    confirm(&f.svc, second, TrustChoice::Use).await;
    let extra = write(&dir, ".claude/settings.local.json", "{}");
    let mut stale = answer(
        refused(&f, p.clone()).await,
        &mut vec![original.digest.clone()],
    );
    stale.answer = TrustChoice::Without;
    fs::remove_file(extra).expect("remove B");
    p.trust = Some(stale);
    // If another question now comes first, it must not replace this reply.
    let intervening = write(&other, ".claude/settings.local.json", "{}");
    let mut reordered = p.clone();
    reordered.pairs.reverse();
    assert!(matches!(
        refused(&f, reordered).await,
        AgentsError::PairInvalid {
            why: PairProblem::Changed,
            ..
        }
    ));
    assert_eq!(read(&f).await.version, 0);
    fs::remove_file(intervening).expect("restore other target");
    let mut current = answer(refused(&f, p.clone()).await, &mut vec![]);
    assert_eq!(current.digest, original.digest);
    assert_eq!(read(&f).await.version, 0);
    current.answer = TrustChoice::Without;
    p.trust = Some(current);
    // Contradicting the saved choice requires explicit confirmation.
    let again = answer(refused(&f, p.clone()).await, &mut vec![]);
    assert_eq!(again.digest, original.digest);
    assert_eq!(read(&f).await.version, 0);
    assert!(f.svc.set_delegation(p).await.expect("confirmed").enabled);
    let (_, seen) = f.svc.look(&target, None).await.expect("first target");
    assert_eq!(
        seen.settings,
        devbox_harness::adapter::FolderSettings::Without
    );
}

#[tokio::test]
async fn round_three_an_unroutable_reply_cannot_select_another_question() {
    let (f, dir) = parent("narrow").await;
    write(&dir, ".claude/settings.json", "{}");
    let target = choice(&dir, "claude", "default");
    confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    let mut p = request(vec![target]);
    p.trust = Some(TrustAnswer {
        digest: "unknown".into(),
        answer: TrustChoice::Without,
    });
    assert!(matches!(refused(&f, p).await, AgentsError::InvalidInput));
    assert_eq!(read(&f).await.version, 0);
}

async fn superseded(disable: bool) {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![job("ongoing")]).await;
    let mut host = crate::chat::actor::idle_tests::scripted(&f, "p", true, true).await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let AgentsError::WorkRunning { state, .. } = refused(&f, p.clone()).await else {
        panic!("work")
    };
    p.stop_running = true;
    p.confirmed = Some(state);
    let saved = f.svc.gate.stop(Fault::DelegationSaved);
    let svc = f.svc.clone();
    let change = tokio::spawn(async move { svc.set_delegation(p).await });
    saved.reached().await;
    if disable {
        let mut off = request(vec![]);
        off.version = 1;
        off.enabled = false;
        assert!(!f.svc.set_delegation(off).await.expect("off").enabled);
    } else {
        f.write("p", |tx, _, _| {
            tx.execute_batch("UPDATE agents_delegation SET version=2 WHERE parent='p'")
        })
        .await;
    }
    saved.release();
    let result = change.await.expect("enable");
    let row = f.row("p").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.process, ChatProcess::On);
    assert_eq!(row.record.work.expect("work")[0].id, "ongoing");
    assert!(host.lines.try_recv().is_err());
    assert_eq!(read(&f).await.enabled, !disable);
    assert!(
        matches!(
            result,
            Err(Fail::Domain(AgentsError::DelegationChanged { version: 2 }))
        ) || result.is_ok_and(|view| view.version == 2)
    );
}

#[tokio::test]
async fn round_two_switching_off_withdraws_a_saved_reopen() {
    superseded(true).await;
}

#[tokio::test]
async fn round_two_a_new_version_withdraws_a_saved_reopen() {
    superseded(false).await;
}

#[tokio::test]
async fn round_two_an_old_name_can_point_to_a_different_directory() {
    let (f, dir) = parent("wide").await;
    switch(&f, &dir, true).await;
    opened(&f, "original", "1.0.0").await;
    // A fixture host and its direct child, with the invocation suffix of this generation.
    let mut host = Command::new("/bin/sh")
        .args([
            "-c",
            "sleep 180 & echo $!; wait",
            "fixture",
            "--instance",
            f.svc.paths.instance.as_str(),
            "agent-host",
            "--task",
            "p",
            "--generation",
            "1",
        ])
        .current_dir(&dir)
        .stdout(Stdio::piped())
        .spawn()
        .expect("fixture host");
    let mut pid = String::new();
    BufReader::new(host.stdout.take().expect("pipe"))
        .read_line(&mut pid)
        .expect("pid");
    let pid: i32 = pid.trim().parse().expect("pid");
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).expect("tool");
    let started = stat
        .rsplit_once(')')
        .expect("stat")
        .1
        .split_whitespace()
        .nth(19)
        .expect("start")
        .parse()
        .expect("time");
    f.write("p", move |_, row, _| {
        row.record.tool_process = Some((pid, started));
        row.record.started = true;
        Ok(())
    })
    .await;
    let other = f.svc.paths.home.join("elsewhere");
    fs::create_dir(&other).expect("disjoint");
    let before = f
        .svc
        .folder_workers(GetFolderWorkers {
            path: other.display().to_string(),
            id: None,
        })
        .await;
    let moved = f.svc.paths.home.join("moved");
    fs::rename(&dir, &moved).expect("rename");
    fs::create_dir(&dir).expect("replacement");
    let mut p = request(vec![choice(&moved, "claude", "acceptEdits")]);
    p.version = 1;
    let result = f.svc.set_delegation(p).await;
    let workers = f
        .svc
        .folder_workers(GetFolderWorkers {
            path: moved.display().to_string(),
            id: None,
        })
        .await;
    let _ = nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGTERM,
    );
    host.wait().expect("host");
    assert!(
        before.expect("before").is_empty(),
        "the proven host was elsewhere"
    );
    assert!(matches!(
        result,
        Err(Fail::Domain(AgentsError::PairInvalid {
            why: PairProblem::Shared,
            ..
        }))
    ));
    assert!(workers.expect("workers").iter().any(|task| task.id == "p"));
}

async fn targets(f: &Fixture, dir: &Path) -> Stored {
    let pair = confirm(
        &f.svc,
        choice(dir, "claude", "acceptEdits"),
        TrustChoice::Use,
    )
    .await;
    Stored {
        next: 2,
        pairs: vec![pair],
        refused: None,
    }
}

#[tokio::test]
async fn round_two_managed_folders_compare_the_planned_name() {
    let (f, dir) = parent("wide").await;
    let root = f.svc.work_root().await.expect("root");
    let overlapping = targets(&f, &root).await;
    let disjoint = targets(&f, &dir).await;
    assert!(matches!(
        f.svc
            .task_folder("test", "a12345678", Some(&overlapping))
            .await,
        Err(Fail::Domain(AgentsError::PairInvalid {
            why: PairProblem::Shared,
            ..
        }))
    ));
    let made = f
        .svc
        .task_folder("test", "a12345678", Some(&disjoint))
        .await
        .expect("create");
    disjoint.check_shared(&made).expect("actual path");
}

#[tokio::test]
async fn round_two_worktree_folders_compare_the_planned_suffix() {
    let (f, dir) = parent("wide").await;
    let repo = f.svc.paths.home.join("project");
    fs::create_dir(&repo).expect("project");
    let path = crate::plan::worktree_dir(&repo, "branch").expect("planned");
    let disjoint = targets(&f, &dir).await;
    disjoint
        .check_shared(&path)
        .expect("two missing components");
    let root = path.parent().expect("worktree root");
    fs::create_dir(root).expect("worktrees");
    let overlapping = targets(&f, root).await;
    assert!(matches!(
        overlapping.check_shared(&path),
        Err(AgentsError::PairInvalid {
            why: PairProblem::Shared,
            ..
        })
    ));
    let dangling = root.join("dangling");
    symlink(root.join("missing"), &dangling).expect("dangling");
    assert!(disjoint.check_shared(&dangling.join("branch")).is_err());
}
