//! Reading a folder nobody has trusted. Each hostile repository is first shown to run its command
//! under ordinary Git; then the view must run nothing and write nothing.
//! What the view answers about paths and states is in `untrusted_paths.rs`.
#![cfg(target_os = "linux")]

mod untrusted_support;

use devbox_git::{
    GitError,
    untrusted::{UntrustedError, UntrustedFolder, UntrustedPatch, UntrustedStatus},
};
use devbox_test_support::{hostile_repo, old_git};
use std::path::Path;
use untrusted_support::*;

use UntrustedStatus::{Added, Deleted, Modified};

const STATUS: &[&str] = &["status"];
const DIFF_NAMES: &[&str] = &["diff", "--name-status"];

fn set_hook(repo: &Path, script: &str) {
    let hooks = repo.join(".git/hooks");
    std::fs::create_dir_all(&hooks).expect("owned hooks");
    devbox_test_support::write_executable(
        &hooks.join("post-index-change"),
        &format!("#!/bin/sh\nexec '{script}'\n"),
    );
}

#[tokio::test]
async fn fsmonitor_and_hooks_do_not_run() {
    let Some(lab) = isolated("fsmonitor_and_hooks_do_not_run", |_| Vec::new()) else {
        return;
    };
    let repo = lab.repo("fsmonitor", &[("a.txt", "one\n")], "");
    let monitor = lab.script("fsmonitor", "exit 1");
    lab.git(&repo, &["config", "core.fsmonitor", &monitor]);
    append(&repo.join("a.txt"), b"changed\n");
    lab.assert_hostile(&repo, &[STATUS], &["fsmonitor"]);
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("a.txt", Modified)].into());

    let repo = lab.repo("hook", &[("a.txt", "one\n"), ("b.txt", "two\n")], "");
    set_hook(&repo, &lab.script("post-index-change", "exit 0"));
    touch(&repo.join("a.txt"));
    append(&repo.join("b.txt"), b"changed\n");
    lab.assert_hostile(
        &repo,
        &[&["diff", "--name-status", "HEAD"]],
        &["post-index-change"],
    );
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("b.txt", Modified)].into());
    let folder = open(&repo).await.expect("work tree");
    let patch = folder
        .patch("a.txt")
        .await
        .expect("patch of a touched file");
    assert!(matches!(patch, UntrustedPatch::Text { patch, .. } if !patch.contains("@@")));
}

#[tokio::test]
async fn diff_drivers_do_not_run() {
    let env = |root: &Path| {
        vec![(
            "GIT_EXTERNAL_DIFF",
            root.join("bin/extdiff-env").into_os_string(),
        )]
    };
    let Some(lab) = isolated("diff_drivers_do_not_run", env) else {
        return;
    };
    let from_env = lab.script("extdiff-env", "exit 0");

    let plain = lab.repo("env", &[("a.txt", "one\n")], "");
    append(&plain.join("a.txt"), b"changed\n");
    let seen = lab.ordinary(&plain, &[&["diff"]], &[("GIT_EXTERNAL_DIFF", &from_env)]);
    assert_eq!(seen, ["extdiff-env"]);
    quiet_view(&lab, &plain).await;

    let repo = lab.repo(
        "extdiff",
        &[("a.txt", "one\n"), ("b.drv", "one\n")],
        "*.drv diff=drv\n",
    );
    for (key, name) in [
        ("diff.external", "extdiff"),
        ("diff.drv.command", "extdiff-driver"),
    ] {
        let script = lab.script(name, "exit 0");
        lab.git(&repo, &["config", key, &script]);
    }
    append(&repo.join("a.txt"), b"changed\n");
    append(&repo.join("b.drv"), b"changed\n");
    lab.assert_hostile(&repo, &[&["diff", "--", "a.txt"]], &["extdiff"]);
    lab.assert_hostile(&repo, &[&["diff", "--", "b.drv"]], &["extdiff-driver"]);
    let view = quiet_view(&lab, &repo).await;
    assert!(view.text("a.txt").contains("+changed"));
    assert!(view.text("b.drv").contains("+changed"));

    let repo = lab.repo("textconv", &[("a.tc", "one\n")], "*.tc diff=tc\n");
    let script = lab.script("textconv", "cat \"$1\"");
    lab.git(&repo, &["config", "diff.tc.textconv", &script]);
    append(&repo.join("a.tc"), b"changed\n");
    lab.assert_hostile(&repo, &[&["diff"]], &["textconv"]);
    let view = quiet_view(&lab, &repo).await;
    assert!(view.text("a.tc").contains("+changed"));
}

#[tokio::test]
async fn clean_filters_do_not_run() {
    let Some(lab) = isolated("clean_filters_do_not_run", |_| Vec::new()) else {
        return;
    };
    // (filter name, the file that uses it, where its section lives)
    let kinds: [(&[u8], &str, &str); 10] = [
        (b"plain", "a.f0", "repo"),
        (b"a=b", "b.f1", "repo"),
        // Attribute values cannot hold a space; a section with one is added below.
        (b"x.yz=", "c.f2", "repo"),
        (b"", "d.f3", "repo"),
        (b"proc", "e.f4", "repo"),
        (b"glob", "f.f5", "global"),
        (b"wt", "g.f6", "worktree"),
        (b"inc", "h.f7", "include"),
        (b"Mixed", "i.f8", "repo"),
        (b"\xff", "j.f9", "repo"),
    ];
    let repo = lab.root.join("filters");
    std::fs::create_dir(&repo).expect("owned repo");
    lab.git(&repo, &["init", "-q", "-b", "main"]);
    let mut attributes = Vec::new();
    for (name, file, _) in kinds {
        write(&repo.join(file), "one\n");
        let extension = file.rsplit('.').next().expect("extension");
        attributes.extend_from_slice(format!("*.{extension} filter=").as_bytes());
        attributes.extend_from_slice(name);
        attributes.push(b'\n');
    }
    std::fs::write(repo.join(".gitattributes"), &attributes).expect("owned attributes");
    lab.git(&repo, &["add", "-A"]);
    lab.git(&repo, &["commit", "-qm", "first"]); // before any filter is configured

    let mut local =
        b"[extensions]\n\tworktreeConfig = true\n[include]\n\tpath = more.cfg\n".to_vec();
    let planted: Vec<String> = (0..kinds.len()).map(|i| format!("filter{i}")).collect();
    for (i, (name, _, place)) in kinds.iter().enumerate() {
        let tag = &planted[i];
        let body = if *name == b"proc" {
            // It echoes the handshake, which Git rejects and goes on. Exiting at once would end
            // the listing before the later filters are reached.
            format!("\tprocess = {}\n", lab.script(tag, "cat"))
        } else {
            format!("\tclean = {}\n\trequired = true\n", lab.script(tag, "cat"))
        };
        let mut section = b"[filter \"".to_vec();
        section.extend_from_slice(name);
        section.extend_from_slice(b"\"]\n");
        section.extend_from_slice(body.as_bytes());
        match *place {
            "global" => append(&lab.home.join(".gitconfig"), &section),
            "worktree" => append(&repo.join(".git/config.worktree"), &section),
            "include" => append(&repo.join(".git/more.cfg"), &section),
            _ => local.extend_from_slice(&section),
        }
    }
    // A section without a name, which Git ignores, and a name with a space.
    local.extend_from_slice(
        format!(
            "[filter]\n\tclean = {}\n\trequired = true\n[filter \"x.y z=\"]\n\tclean = cat\n\trequired = true\n",
            lab.script("nameless", "cat")
        )
        .as_bytes(),
    );
    append(&repo.join(".git/config"), &local);
    for (_, file, _) in kinds {
        touch(&repo.join(file));
    }
    let seen = lab.ordinary(&repo, &[STATUS], &[]);
    assert_eq!(
        seen, planted,
        "every kind of filter runs under ordinary Git"
    );

    // Touched files make Git compare content, which is where a filter would run.
    quiet_view(&lab, &repo).await;
    let folder = open(&repo).await.expect("work tree");
    assert!(
        folder
            .names_since("main")
            .await
            .expect("preview")
            .is_empty()
    );
    for (_, file, _) in kinds {
        folder.patch(file).await.expect("patch");
    }
    assert_eq!(lab.markers.fired(), Vec::<String>::new());

    for (_, file, _) in kinds {
        append(&repo.join(file), b"changed\n");
    }
    let view = quiet_view(&lab, &repo).await;
    for (_, file, _) in kinds {
        let change = view.changes.items.iter().find(|c| c.path == file);
        assert!(
            change.is_some_and(|c| c.filtered),
            "{file} is listed as filtered"
        );
        assert!(view.text(file).contains("+changed"), "{file}");
    }

    // More names than Devbox will override.
    let many: String = (0..201)
        .map(|i| format!("[filter \"n{i}\"]\n\tclean = cat\n"))
        .collect();
    append(&repo.join(".git/config"), many.as_bytes());
    let opened = UntrustedFolder::open(std::fs::File::open(&repo).expect("folder")).await;
    assert!(matches!(
        opened,
        Err(UntrustedError::Git(GitError::LimitExceeded))
    ));
}

#[tokio::test]
async fn submodule_commands_do_not_run() {
    let Some(lab) = isolated("submodule_commands_do_not_run", |_| Vec::new()) else {
        return;
    };
    let inner = lab.repo("inner", &[("s.f", "one\n")], "*.f filter=in\n");
    let repo = lab.repo("super", &[("a.txt", "one\n")], "");
    let inner_path = inner.to_str().expect("owned path");
    lab.git(
        &repo,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            inner_path,
            "mod",
        ],
    );
    lab.git(&repo, &["commit", "-qm", "module"]);
    let module = repo.join("mod");
    for (key, name, body) in [
        ("filter.in.clean", "module-filter", "cat"),
        ("diff.external", "module-extdiff", "exit 0"),
        ("core.fsmonitor", "module-fsmonitor", "exit 1"),
    ] {
        let script = lab.script(name, body);
        lab.git(&module, &["config", key, &script]);
    }
    touch(&module.join("s.f"));
    append(&repo.join("a.txt"), b"changed\n");
    lab.assert_hostile(&repo, &[STATUS], &["module-filter", "module-fsmonitor"]);
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("a.txt", Modified)].into());

    lab.git(&repo, &["config", "submodule.mod.ignore", "none"]);
    lab.git(&repo, &["config", "diff.ignoreSubmodules", "none"]);
    lab.assert_hostile(&repo, &[STATUS], &["module-filter"]);
    quiet_view(&lab, &repo).await;

    lab.git(&module, &["config", "--unset", "core.fsmonitor"]);
    append(&module.join("s.f"), b"changed\n");
    lab.git(&module, &["commit", "-qam", "moved"]);
    lab.git(&repo, &["config", "diff.submodule", "diff"]);
    lab.git(&repo, &["config", "status.submoduleSummary", "true"]);
    lab.assert_hostile(
        &repo,
        &[&["diff", "--no-ext-diff", "--", "mod"]],
        &["module-extdiff"],
    );
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states()["mod"], Modified);
    assert!(view.text("mod").contains("Subproject commit"));
}

#[tokio::test]
async fn a_partial_clone_fetches_nothing() {
    let Some(lab) = isolated("a_partial_clone_fetches_nothing", |_| Vec::new()) else {
        return;
    };
    let many = "one\n".repeat(40);
    let source = lab.repo(
        "origin",
        &[("a.txt", &many), ("gone.txt", &"x\n".repeat(40))],
        "",
    );
    lab.git(&source, &["config", "uploadpack.allowFilter", "true"]);
    lab.git(
        &source,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let repo = lab.root.join("partial");
    let url = format!("file://{}", source.display());
    let target = repo.to_str().expect("owned path");
    lab.git(
        &lab.root,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--no-checkout",
            &url,
            target,
        ],
    );
    lab.git(&repo, &["reset", "-q"]);
    let fetch = lab.script("lazy-fetch", "exit 1");
    lab.git(&repo, &["config", "remote.origin.uploadpack", &fetch]);
    write(
        &repo.join("a.txt"),
        &format!("{}mine\n", "one\n".repeat(39)),
    );
    write(
        &repo.join("new.txt"),
        &format!("{}mine\n", "x\n".repeat(39)),
    );
    lab.git(&repo, &["add", "new.txt"]);
    lab.git(&repo, &["rm", "-q", "--cached", "gone.txt"]);
    lab.assert_hostile(&repo, &[&["diff", "HEAD", "--", "a.txt"]], &["lazy-fetch"]);

    let view = quiet_view(&lab, &repo).await;
    assert_eq!(
        view.states(),
        [
            ("a.txt", Modified),
            ("gone.txt", Deleted),
            ("new.txt", Added)
        ]
        .into()
    );
    let folder = open(&repo).await.expect("work tree");
    let _preview = folder.names_since("main").await;
    assert!(lab.markers.fired().is_empty());
    assert_eq!(view.patches["a.txt"], UntrustedPatch::Missing);
    assert_eq!(view.patches["gone.txt"], UntrustedPatch::Missing);
    assert!(view.text("new.txt").contains("+mine"));
}

#[tokio::test]
async fn a_file_marked_to_be_added_is_told_as_added() {
    let Some(lab) = isolated("a_file_marked_to_be_added_is_told_as_added", |_| Vec::new()) else {
        return;
    };
    let repo = lab.repo("repo", &[("a.txt", "one\n")], "");
    write(&repo.join("planned.txt"), "later\n");
    lab.git(&repo, &["add", "-N", "planned.txt"]);
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("planned.txt", Added)].into());
}

#[tokio::test]
async fn inherited_git_variables_change_nothing() {
    let env = |root: &Path| {
        let script = root.join("bin/inherited-filter").display().to_string();
        vec![
            ("GIT_DIR", root.join("victim/.git").into_os_string()),
            ("GIT_WORK_TREE", root.join("victim").into_os_string()),
            ("GIT_CONFIG", root.join("empty.cfg").into_os_string()),
            ("GIT_CONFIG_COUNT", "1".into()),
            ("GIT_CONFIG_KEY_0", "filter.x.clean".into()),
            ("GIT_CONFIG_VALUE_0", script.clone().into()),
            (
                "GIT_CONFIG_PARAMETERS",
                format!("'filter.x.process'='{script}'").into(),
            ),
        ]
    };
    let Some(lab) = isolated("inherited_git_variables_change_nothing", env) else {
        return;
    };
    let script = lab.script("inherited-filter", "cat");
    write(&lab.root.join("empty.cfg"), "");
    let victim = lab.repo("victim", &[("v.txt", "one\n")], "");
    append(&victim.join("v.txt"), b"changed\n");
    let repo = lab.repo("inherited", &[("a.f", "one\n")], "*.f filter=x\n");
    lab.git(&repo, &["config", "filter.x.clean", &script]);
    touch(&repo.join("a.f"));
    lab.assert_hostile(&repo, &[STATUS], &["inherited-filter"]);

    quiet_view(&lab, &repo).await;
    append(&repo.join("a.f"), b"changed\n");
    let view = quiet_view(&lab, &repo).await;
    let listed: Vec<_> = view.changes.items.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        listed,
        ["a.f"],
        "the opened folder is read, with its filter known"
    );
    assert!(view.changes.items[0].filtered);
}

#[tokio::test]
async fn an_old_git_reads_only_the_settings_of_a_partial_clone() {
    let env = |root: &Path| {
        let mut path = old_git(root).into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").expect("PATH"));
        vec![("PATH", path)]
    };
    let Some(lab) = isolated("an_old_git_reads_only_the_settings_of_a_partial_clone", env) else {
        return;
    };
    let source = lab.repo("source", &[("s.txt", "s\n")], "");
    let repo = lab.repo(
        "old-partial",
        &[("a.txt", "one\n"), ("in/b.txt", "b\n")],
        "",
    );
    let url = format!("file://{}", source.display());
    let fetch = lab.script("old-fetch", "exit 1");
    for (key, value) in [
        ("core.repositoryformatversion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", url.as_str()),
        ("remote.origin.promisor", "true"),
        ("remote.origin.uploadpack", fetch.as_str()),
    ] {
        lab.git(&repo, &["config", key, value]);
    }
    // HEAD names a commit that is not here.
    write(
        &repo.join(".git/refs/heads/main"),
        &format!("{}\n", "1".repeat(40)),
    );
    lab.assert_hostile(
        &repo,
        &[&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]],
        &["old-fetch"],
    );
    let before = snapshot(&repo.join(".git"));
    let opened = UntrustedFolder::open(std::fs::File::open(&repo).expect("folder")).await;
    assert!(matches!(opened, Err(UntrustedError::OldGit)));
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert_eq!(snapshot(&repo.join(".git")), before);

    // The same Git still reads a repository that is not a partial clone.
    append(&source.join("s.txt"), b"changed\n");
    let view = quiet_view(&lab, &source).await;
    assert_eq!(view.states(), [("s.txt", Modified)].into());
}

/// A `git` older than 2.31: it rejects `--config-env` and ignores `GIT_CONFIG_COUNT`. It reads no
/// system settings, so that a filter installed on this machine does not count.
fn git_before_config_env(dir: &Path) -> std::path::PathBuf {
    let found = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("find Git");
    let real = String::from_utf8(found.stdout).expect("Git path");
    let bin = dir.join("pre-2.31");
    std::fs::create_dir_all(&bin).expect("owned wrapper folder");
    devbox_test_support::write_executable(
        &bin.join("git"),
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in --config-env*|--no-lazy-fetch) exit 129;; esac; done\n\
             unset GIT_CONFIG_COUNT\nexport GIT_CONFIG_NOSYSTEM=1\nexec '{}' \"$@\"\n",
            real.trim()
        ),
    );
    bin
}

#[tokio::test]
async fn a_git_that_cannot_empty_a_filter_reads_no_filtered_repository() {
    let env = |root: &Path| {
        let mut path = git_before_config_env(root).into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").expect("PATH"));
        vec![("PATH", path)]
    };
    let name = "a_git_that_cannot_empty_a_filter_reads_no_filtered_repository";
    let Some(lab) = isolated(name, env) else {
        return;
    };
    let repo = lab.repo("filtered", &[("a.f", "one\n")], "*.f filter=x\n");
    let script = lab.script("unemptied-filter", "cat");
    lab.git(&repo, &["config", "filter.x.clean", &script]);
    touch(&repo.join("a.f"));
    lab.assert_hostile(&repo, &[STATUS], &["unemptied-filter"]);
    let opened = UntrustedFolder::open(std::fs::File::open(&repo).expect("folder")).await;
    if let Ok(Some(folder)) = &opened {
        folder.changes(5000).await.expect("changes");
    }
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert!(matches!(opened, Err(UntrustedError::OldGit)));

    // Without a filter and without a partial clone the same Git still reads.
    let repo = lab.repo("plain", &[("a.txt", "one\n")], "");
    append(&repo.join("a.txt"), b"changed\n");
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("a.txt", Modified)].into());
}

#[tokio::test]
async fn everything_at_once_runs_nothing() {
    let env = |root: &Path| {
        let bin = root.join("bin");
        let script = |name: &str| bin.join(name).into_os_string();
        let mut parameters = std::ffi::OsString::from("'filter.a=b.process'='");
        parameters.push(script("all-filter-eq"));
        parameters.push("'");
        vec![
            ("GIT_CONFIG_PARAMETERS", parameters),
            ("GIT_EXTERNAL_DIFF", script("all-extdiff")),
            ("GIT_CONFIG_COUNT", "1".into()),
            ("GIT_CONFIG_KEY_0", "filter.glob.clean".into()),
            ("GIT_CONFIG_VALUE_0", script("all-filter-global")),
        ]
    };
    let Some(lab) = isolated("everything_at_once_runs_nothing", env) else {
        return;
    };
    let repo = hostile_repo(&lab.root, &lab.home, &lab.markers);
    // One call per command: a required filter that fails ends a plain `git diff` before it
    // reaches the external diff.
    lab.assert_hostile(
        &repo,
        &[
            STATUS,
            DIFF_NAMES,
            &["diff", "--", "a.txt"],
            &["diff", "--no-ext-diff", "--", "conv.tc"],
            &["diff", "HEAD", "--", "gone.txt"],
        ],
        &[
            "all-extdiff",
            "all-fetch",
            "all-filter-eq",
            "all-filter-global",
            "all-fsmonitor",
            "all-hook",
            "all-module-filter",
            "all-textconv",
        ],
    );
    let view = quiet_view(&lab, &repo).await;
    let want = [
        "a.txt",
        "conv.tc",
        "eq.f1",
        "glob.f2",
        "gone.txt",
        "new-link",
        "new.txt",
        "plain.txt",
    ];
    let listed: Vec<_> = view.changes.items.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(listed, want);
    for change in &view.changes.items {
        assert_eq!(
            change.filtered,
            matches!(change.path.as_str(), "eq.f1" | "glob.f2"),
            "{}",
            change.path
        );
    }
    let missing: Vec<_> = view
        .patches
        .iter()
        .filter(|(_, patch)| **patch == UntrustedPatch::Missing)
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(missing, ["gone.txt"]);
    assert!(!format!("{:?}", view.patches).contains(SECRET));
    for name in want {
        assert!(view.files.paths.iter().any(|p| p == name), "{name}");
    }
    assert!(!view.files.paths.iter().any(|p| p == "ignored"));
}
