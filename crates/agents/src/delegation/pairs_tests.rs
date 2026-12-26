use super::{
    store::{Stored, StoredPair, delegation},
    *,
};
use crate::{
    AgentsError, AgentsService, TrustAnswer, TrustChoice, chat::test_fixture::Fixture, profile,
    state::AgentState,
};
use devbox_protocol::Fail;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn choice(folder: &Path, profile: &str, permission: &str) -> PairChoice {
    PairChoice {
        id: None,
        name: "read".into(),
        profile: profile.into(),
        settings: ChosenSettings {
            permission: Some(permission.into()),
            ..Default::default()
        },
        place: PairPlace::Folder {
            path: folder.to_str().expect("path").into(),
        },
        shared: false,
        confirm: true,
        step: Some(match permission {
            "acceptEdits" | "workspace" => Rights::Edits,
            "unasked" | "accept-edits" => Rights::All,
            _ => Rights::Reads,
        }),
    }
}

pub(super) fn write(root: &Path, file: &str, contents: &str) -> PathBuf {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(&path, contents).expect("file");
    path
}

pub(super) fn git(repo: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .expect("git");
    assert!(output.status.success(), "{args:?}");
}

pub(super) fn commit(root: &Path) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "fixture"]);
}

pub(super) async fn project(svc: &AgentsService, root: &Path) -> PairChoice {
    git(root, &["init", "-b", "main"]);
    write(root, "readme", "hello");
    commit(root);
    git(root, &["branch", "base"]);
    let project = svc
        .projects
        .add(devbox_projects::AddProject {
            path: root.display().to_string(),
        })
        .await
        .expect("project");
    PairChoice {
        place: PairPlace::Project {
            project_id: project.id,
            base_branch: "base".into(),
        },
        ..choice(root, "claude", "default")
    }
}

pub(super) async fn confirm(
    svc: &AgentsService,
    choice: PairChoice,
    answer: TrustChoice,
) -> StoredPair {
    let (step, seen) = match svc.look(&choice, None).await {
        Err((Recheck::Settings, Fail::Domain(AgentsError::FolderTrust { digest, .. }))) => svc
            .look(&choice, Some(&TrustAnswer { digest, answer }))
            .await
            .expect("accepted"),
        other => other.expect("confirmed"),
    };
    let pair = DelegationPair {
        id: "t1".into(),
        name: choice.name,
        profile: choice.profile,
        settings: choice.settings,
        place: choice.place,
        shared: choice.shared,
        step,
        cap: step,
    };
    let stored = StoredPair::new(pair, seen);
    assert_eq!(svc.recheck(&stored).await, None);
    stored
}

#[tokio::test]
async fn each_change_has_its_own_reason() {
    use Recheck::*;
    let mut f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    let folder = root.join("here");
    fs::create_dir(&folder).expect("new");
    let saved = confirm(
        &f.svc,
        choice(&folder, "claude", "default"),
        TrustChoice::Use,
    )
    .await;
    let mut changed = profile::resolve(&[], "claude").expect("profile");
    changed.command.push_str(" --yolo");
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(changed);
    assert_eq!(f.svc.recheck(&saved).await, Some(Profile));
    Arc::get_mut(&mut f.svc).expect("service").profiles.pop();
    let mut invalid = saved.clone();
    invalid.pair.settings.permission = Some("auto".into());
    assert_eq!(f.svc.recheck(&invalid).await, Some(Permission));
    invalid.pair.settings.permission = None;
    assert_eq!(f.svc.recheck(&invalid).await, Some(Permission));
    write(&folder, ".claude/settings.json", "{}");
    assert_eq!(f.svc.recheck(&saved).await, Some(Settings));
    let held = fs::File::open(&folder).expect("keep the inode until after the test");
    fs::remove_dir_all(&folder).expect("remove");
    assert_eq!(f.svc.recheck(&saved).await, Some(Folder));
    fs::create_dir(&folder).expect("new");
    assert_eq!(f.svc.recheck(&saved).await, Some(Folder));
    drop(held);
    fs::remove_dir(&folder).expect("empty");
    symlink(root, &folder).expect("link");
    assert_eq!(f.svc.recheck(&saved).await, Some(Folder));
    fs::remove_file(&folder).expect("unlink");

    let target = project(&f.svc, root).await;
    let saved = confirm(&f.svc, target, TrustChoice::Use).await;
    let setup = write(root, ".devbox/devbox.toml", "[agent]\nsetup=['true']\n");
    assert_eq!(f.svc.recheck(&saved).await, Some(Project));
    fs::remove_file(setup).expect("config");
    assert_eq!(f.svc.recheck(&saved).await, None);
    git(root, &["branch", "-D", "base"]);
    assert_eq!(f.svc.recheck(&saved).await, Some(Project));
}

#[tokio::test]
async fn a_folder_put_back_is_the_same_one() {
    let f = Fixture::new();
    let root = tempfile::tempdir().expect("root");
    let (here, there) = (root.path().join("here"), root.path().join("there"));
    fs::create_dir(&here).expect("folder");
    let saved = confirm(
        &f.svc,
        choice(&here, "codex", "workspace"),
        TrustChoice::Use,
    )
    .await;
    fs::rename(&here, &there).expect("move");
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Folder));
    fs::rename(&there, &here).expect("put back");
    assert_eq!(f.svc.recheck(&saved).await, None);
}

const CLAUDE: &str = ".claude/settings.json";

#[tokio::test]
async fn a_changed_settings_file_asks_again() {
    let f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    let file = write(root, CLAUDE, "{}");
    let target = choice(root, "claude", "plan");
    let saved = confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    let check = || f.svc.recheck(&saved);
    let changed = Some(Recheck::Settings);
    write(root, CLAUDE, r#"{"hooks":{"event":[]}}"#);
    assert_eq!(check().await, changed);
    fs::remove_file(&file).expect("removed");
    assert_eq!(check().await, changed);
    fs::write(&file, vec![0; 1024 * 1024 + 1]).expect("big");
    assert_eq!(check().await, changed);
    assert!(f.svc.look(&target, None).await.is_err());
    write(root, CLAUDE, "{}");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).expect("deny");
    assert_eq!(check().await, changed);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("restore");
    assert_eq!(check().await, None);
    let extension = ".pi/extensions/mine/index.ts";
    write(root, extension, "first");
    let pi = confirm(&f.svc, choice(root, "pi", "unasked"), TrustChoice::Use).await;
    write(root, extension, "second");
    assert_eq!(f.svc.recheck(&pi).await, changed);
    write(root, extension, "first");
    assert_eq!(f.svc.recheck(&pi).await, None);

    let other = Fixture::new();
    let without = confirm(&other.svc, target, TrustChoice::Without).await;
    assert!(without.seen.files.is_empty());
    write(root, CLAUDE, "new text");
    assert_eq!(other.svc.recheck(&without).await, None);
}

#[tokio::test]
async fn a_branch_brings_its_own_settings() {
    let f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path().join("project");
    write(&root, CLAUDE, "{}");
    let target = project(&f.svc, &root).await;
    git(&root, &["worktree", "add", "../other", "base"]);
    let other = owned.path().join("other");
    let saved = confirm(&f.svc, target, TrustChoice::Use).await;
    assert!(
        saved
            .seen
            .files
            .iter()
            .any(|file| file.branch && file.name == CLAUDE)
    );
    write(&root, CLAUDE, "changed");
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Settings));
    write(&root, CLAUDE, "{}");
    write(&other, "other.txt", "other");
    commit(&other);
    assert_eq!(f.svc.recheck(&saved).await, None);
    write(&other, CLAUDE, "only on base");
    commit(&other);
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Settings));
}

#[tokio::test]
async fn a_secret_of_the_profile_is_not_stored() {
    let mut f = Fixture::new();
    let mut profile = profile::resolve(&[], "claude").expect("profile");
    let program = f.svc.paths.home.join("fixture-bin/agent-cli");
    profile.command = format!("TOKEN=s3cr3t {}", program.display());
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    let root = tempfile::tempdir().expect("folder");
    write(root.path(), CLAUDE, r#"{"private":"settings-fragment"}"#);
    let saved = confirm(
        &f.svc,
        choice(root.path(), "claude", "default"),
        TrustChoice::Use,
    )
    .await;
    assert_eq!(saved.seen.profile.len(), 64);
    assert_eq!(saved.seen.files[0].hash.len(), 64);
    let stored = Stored {
        next: 2,
        pairs: vec![saved.clone()],
        refused: None,
    };
    let body = serde_json::to_string(&stored).expect("json");
    f.chat("parent", AgentState::Running).await;
    let row = f
        .svc
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO agents_lines VALUES ('line',0)", [])?;
            tx.execute(
                "INSERT INTO agents_delegation VALUES ('parent','line',3,1,?1)",
                [body],
            )?;
            delegation(tx, "parent")
        })
        .await
        .expect("stored")
        .0
        .expect("row");
    assert_eq!(row.stored, stored);
    for suffix in ["", "-wal"] {
        let file = format!("{}{suffix}", f.svc.paths.db_path.display());
        let bytes = match fs::read(&file) {
            Err(e) if suffix == "-wal" && e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.expect("database"),
        };
        for text in ["s3cr3t", "settings-fragment"] {
            assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()));
        }
    }
    let profile = Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .last_mut()
        .expect("profile");
    profile.command = format!("TOKEN=another {}", program.display());
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Profile));
}

#[tokio::test]
async fn an_unknown_restriction_is_kept_and_cannot_be_used() {
    let f = Fixture::new();
    let root = tempfile::tempdir().expect("folder");
    let saved = confirm(
        &f.svc,
        choice(root.path(), "claude", "default"),
        TrustChoice::Use,
    )
    .await;
    for field in ["/pair", "/pair/settings", "/pair/place"] {
        let mut body = serde_json::to_value(&saved).expect("json");
        body.pointer_mut(field).expect("object")["restriction"] =
            serde_json::json!({"allow":false});
        let future: StoredPair = serde_json::from_value(body.clone()).expect("newer");
        assert_eq!(f.svc.recheck(&future).await, Some(Recheck::Permission));
        assert_eq!(serde_json::to_value(future).expect("kept"), body);
    }
}

#[tokio::test]
async fn no_chat_or_no_permission_means_no_target() {
    let mut f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    let mut plain = profile::resolve(&[], "claude").expect("profile");
    plain.hooks = profile::Hooks::None;
    let mut agy = profile::resolve(&[], "antigravity").expect("profile");
    agy.command.push_str(" --dangerously-skip-permissions");
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .extend([plain, agy]);
    for (profile, permission) in [
        ("claude", "default"),
        ("antigravity", "plan"),
        ("synth", "wild"),
        ("gone", "wide"),
    ] {
        assert!(
            f.svc
                .look(&choice(root, profile, permission), None)
                .await
                .is_err()
        );
    }
    let mut target = choice(root, "codex", "read-only");
    target.settings.permission = None;
    assert!(f.svc.look(&target, None).await.is_err());
}

#[tokio::test]
async fn a_directory_on_the_branch_has_the_checkout_hash() {
    use super::settings_hash::{at_branch, of_worktree, still};
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    git(root, &["init", "-b", "main"]);
    write(root, ".gitattributes", "*.ts text eol=crlf\n");
    write(root, ".pi/extensions/a/b.ts", "one\ntwo\n");
    write(root, ".pi/extensions/other", "x");
    write(root, ".pi/settings.json", "{}");
    commit(root);
    git(root, &["worktree", "add", "--detach", "work", "main"]);
    let name = ".pi/extensions".to_owned();
    let source = [(name.clone(), root.join(&name))];
    let seen = at_branch(root, "main", &source).await.expect("branch");
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0].hash, seen[1].hash);
    let work = root.join("work");
    let found = of_worktree(&work, root, &[work.join(&name)]).expect("worktree");
    assert_eq!(still(&seen, &found), Ok(()));
    let new = ".pi/settings.json";
    let extra = of_worktree(&work, root, &[work.join(new)]).expect("other file");
    assert_eq!(still(&seen, &extra), Err(new.into()));
    symlink("other", root.join(&name).join("link")).expect("link");
    git(root, &["add", ".pi/extensions/link"]);
    git(root, &["commit", "-qm", "link"]);
    assert!(at_branch(root, "main", &source).await.is_none());
}

#[tokio::test]
async fn a_profile_can_give_more_than_its_permission_name() {
    let owned = tempfile::tempdir().expect("folder");
    write(owned.path(), "x", "{}");
    for (args, expected) in [
        ("--allowedTools Edit", Rights::All),
        ("--settings x", Rights::All),
        ("--model y", Rights::Reads),
        ("--model=y --effort high", Rights::Reads),
        ("--model y --new-option", Rights::All),
        ("--model --allowedTools Edit", Rights::All),
    ] {
        let mut f = Fixture::new();
        let mut profile = profile::resolve(&[], "claude").expect("profile");
        profile.command = format!("claude {args}");
        Arc::get_mut(&mut f.svc)
            .expect("service")
            .profiles
            .push(profile);
        let mut saved = confirm(
            &f.svc,
            choice(owned.path(), "claude", "default"),
            TrustChoice::Use,
        )
        .await;
        assert_eq!(saved.pair.step, expected, "{args}");
        if expected == Rights::All {
            saved.pair.step = Rights::Reads;
            saved.pair.cap = Rights::Reads;
            assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Permission));
        }
    }
}

#[tokio::test]
async fn a_prefixed_command_identifies_the_program_it_will_run() {
    for prefix in [
        "TOKEN=private",
        "/usr/bin/env",
        "TOKEN=private /usr/bin/env",
        "/usr/bin/env A=1 /usr/bin/env",
    ] {
        check_prefix(prefix).await;
    }
}

async fn check_prefix(prefix: &str) {
    let mut f = Fixture::new();
    let root = tempfile::tempdir().expect("folder");
    let bin = root.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let program = bin.join("owned-agent");
    let mut profile = profile::resolve(&[], "claude").expect("profile");
    profile.command = format!("{prefix} PATH={} owned-agent", bin.display());
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    let target = choice(root.path(), "claude", "default");
    let first = bin.join("one");
    let second = bin.join("two");
    for file in [&first, &second] {
        devbox_test_support::write_executable(file, "#!/bin/sh\ntouch \"$0.invoked\"\n");
    }
    symlink(&first, &program).expect("first");
    let saved = confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    fs::remove_file(&program).expect("unlink");
    symlink(&second, &program).expect("second");
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Profile));
    fs::remove_file(&program).expect("gone");
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Profile));
    assert_eq!(
        f.svc
            .look(&target, None)
            .await
            .expect_err("missing program")
            .0,
        Recheck::Profile
    );
    assert!(!bin.join("owned-agent.invoked").exists());
}

#[tokio::test]
async fn unreadable_settings_and_a_missing_branch_have_different_reasons() {
    let f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    let target = project(&f.svc, root).await;
    let file = write(root, CLAUDE, "{}");
    confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    fs::write(file, vec![0; 1024 * 1024 + 1]).expect("big");
    let settings = f.svc.look(&target, None).await.expect_err("settings");
    git(root, &["branch", "-D", "base"]);
    let project = f.svc.look(&target, None).await.expect_err("project");
    assert_eq!(settings.0, Recheck::Settings);
    assert_eq!(project.0, Recheck::Project);
}

#[tokio::test]
async fn an_external_checkout_filter_refuses_the_settings_without_starting_it() {
    let f = Fixture::new();
    let owned = tempfile::tempdir().expect("folder");
    let root = owned.path();
    write(root, CLAUDE, "{}");
    write(
        root,
        ".gitattributes",
        ".claude/settings.json filter=fixture\n",
    );
    let target = project(&f.svc, root).await;
    let saved = confirm(&f.svc, target.clone(), TrustChoice::Use).await;
    git(
        root,
        &["config", "filter.fixture.smudge", "touch ran && cat"],
    );
    assert_eq!(
        f.svc.look(&target, None).await.expect_err("filter").0,
        Recheck::Settings
    );
    assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Settings));
    assert!(!root.join("ran").exists());
}

#[tokio::test]
async fn a_wrapper_is_never_the_tools_own_program() {
    let root = tempfile::tempdir().expect("folder");
    let wrapper = root.path().join("claude-with-edits");
    devbox_test_support::write_executable(&wrapper, "#!/bin/sh\ntouch \"$0.invoked\"\n");
    for args in ["", " --model y"] {
        let mut f = Fixture::new();
        let mut profile = profile::resolve(&[], "claude").expect("profile");
        profile.command = format!("{}{args}", wrapper.display());
        Arc::get_mut(&mut f.svc)
            .expect("service")
            .profiles
            .push(profile);
        let mut saved = confirm(
            &f.svc,
            choice(root.path(), "claude", "default"),
            TrustChoice::Use,
        )
        .await;
        assert_eq!(saved.pair.step, Rights::All);
        saved.pair.step = Rights::Reads;
        saved.pair.cap = Rights::Reads;
        assert_eq!(f.svc.recheck(&saved).await, Some(Recheck::Permission));
        assert!(!root.path().join("claude-with-edits.invoked").exists());
    }
}

#[tokio::test]
async fn the_tool_is_recognised_after_plain_prefixes() {
    for start in [
        "~/bin/claude",
        "TOKEN=private ~/bin/claude",
        "/usr/bin/env ~/bin/claude",
        "KEY=1 /usr/bin/env X=1 ~/bin/claude",
        "/usr/bin/env X=1 $HOME/bin/claude",
        "TOKEN=private /usr/bin/env ${HOME}/bin/claude",
    ] {
        let mut f = Fixture::new();
        let bin = f.svc.paths.home.join("bin");
        fs::create_dir(&bin).expect("bin");
        devbox_test_support::write_executable(&bin.join("claude"), "#!/bin/sh\nexit 1\n");
        let target = choice(&bin, "claude", "default");
        let mut profile = profile::resolve(&[], "claude").expect("profile");
        profile.command = format!("{start} --model y");
        Arc::get_mut(&mut f.svc)
            .expect("service")
            .profiles
            .push(profile);
        let saved = confirm(&f.svc, target, TrustChoice::Use).await;
        assert_eq!(saved.pair.step, Rights::Reads);
    }
}

#[tokio::test]
async fn an_uncertain_env_program_is_refused() {
    let root = tempfile::tempdir().expect("folder");
    for command in [
        "/usr/bin/env -i claude",
        "/usr/bin/env $TOOL",
        "A=1 /usr/bin/env",
        "/usr/bin/env PATH=.:/bin owned-agent",
    ] {
        let mut f = Fixture::new();
        let mut profile = profile::resolve(&[], "claude").expect("profile");
        profile.command = command.into();
        Arc::get_mut(&mut f.svc)
            .expect("service")
            .profiles
            .push(profile);
        let target = choice(root.path(), "claude", "default");
        assert_eq!(
            f.svc.look(&target, None).await.expect_err("uncertain").0,
            Recheck::Profile
        );
    }
}
