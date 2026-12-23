//! Repositories that carry commands Git would run while merely reading them. Every planted command
//! only leaves a marker file, so a test can tell whether anything ran.

use crate::write_executable;
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// The text of the file that [`hostile_repo`] keeps outside the repository. No view may show it.
pub const OUTSIDE_SECRET: &str = "TOP-SECRET-OUTSIDE";

/// Scripts that leave a marker, under `<dir>/bin`, with the markers in `<dir>/markers`.
pub struct Markers {
    bin: PathBuf,
    marks: PathBuf,
}

impl Markers {
    pub fn new(dir: &Path) -> Self {
        let (bin, marks) = (dir.join("bin"), dir.join("markers"));
        for path in [&bin, &marks] {
            fs::create_dir_all(path).expect("owned marker folder");
        }
        Self { bin, marks }
    }

    /// A command that leaves the marker `name` and then runs `body`.
    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin.join(name);
        let mark = self.marks.join(name);
        write_executable(
            &path,
            &format!("#!/bin/sh\n: > '{}'\n{body}\n", mark.display()),
        );
        path
    }

    /// The markers left since the last call, by name.
    pub fn fired(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.marks)
            .expect("owned marker folder")
            .map(|entry| {
                let entry = entry.expect("owned marker");
                fs::remove_file(entry.path()).expect("owned marker");
                entry.file_name().to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

/// Setup Git with its own HOME and nothing inherited that could redirect it.
fn git(dir: &Path, home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args);
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid");
    let output = command.output().expect("start fixture Git");
    assert!(
        output.status.success(),
        "fixture git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).expect("owned fixture file");
}

fn append(path: &Path, text: &str) {
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .expect("owned fixture file");
}

/// Makes a file look modified to Git's stat cache without changing its content.
fn touch(path: &Path) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("owned fixture file");
    let modified = file
        .metadata()
        .and_then(|meta| meta.modified())
        .expect("owned fixture time");
    file.set_modified(modified + std::time::Duration::from_secs(5))
        .expect("owned fixture time");
}

/// One partial clone below `root` that carries every command at once: fsmonitor, a
/// `post-index-change` hook, an external diff, a textconv, clean filters (repository and
/// `home/.gitconfig`), a submodule's filter and a lazy fetch. `gone.txt` needs an object that is
/// not there, and `plain.txt` and `new-link` point to a file outside the repository.
pub fn hostile_repo(root: &Path, home: &Path, markers: &Markers) -> PathBuf {
    let outside = root.join("outside");
    for dir in [&outside, &root.join("all-inner"), &root.join("all-origin")] {
        fs::create_dir_all(dir).expect("owned fixture folder");
    }
    fs::create_dir_all(home).expect("owned home");
    write(&outside.join("secret.txt"), &format!("{OUTSIDE_SECRET}\n"));

    let inner = root.join("all-inner");
    git(&inner, home, &["init", "-q", "-b", "main"]);
    write(&inner.join("s.f"), "one\n");
    write(&inner.join(".gitattributes"), "*.f filter=in\n");
    git(&inner, home, &["add", "-A"]);
    git(&inner, home, &["commit", "-q", "-m", "first"]);

    let source = root.join("all-origin");
    git(&source, home, &["init", "-q", "-b", "main"]);
    for name in ["a.txt", "eq.f1", "glob.f2", "conv.tc"] {
        write(&source.join(name), "one\n");
    }
    write(&source.join("gone.txt"), &"x\n".repeat(40));
    write(&source.join("plain.txt"), "inside\n");
    write(&source.join(".gitignore"), "ignored\n");
    write(
        &source.join(".gitattributes"),
        "*.f1 filter=a=b\n*.f2 filter=glob\n*.tc diff=tc\n",
    );
    git(&source, home, &["add", "-A"]);
    git(&source, home, &["commit", "-q", "-m", "first"]);
    let allow = ["-c", "protocol.file.allow=always"];
    let inner_path = inner.to_str().expect("owned fixture path");
    git(
        &source,
        home,
        &[
            &allow[..],
            &["submodule", "add", "-q", inner_path, "mod"][..],
        ]
        .concat(),
    );
    git(&source, home, &["commit", "-q", "-m", "module"]);
    for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        git(&source, home, &["config", key, "true"]);
    }

    let repo = root.join("all");
    let url = format!("file://{}", source.display());
    let target = repo.to_str().expect("owned fixture path");
    git(
        root,
        home,
        &["clone", "-q", "--filter=blob:none", &url, target],
    );
    git(
        &repo,
        home,
        &[&allow[..], &["submodule", "update", "-q", "--init"][..]].concat(),
    );
    write(&source.join("gone.txt"), &"y\n".repeat(40));
    git(&source, home, &["commit", "-q", "-am", "second"]);
    git(&repo, home, &["fetch", "-q", "origin"]);
    // HEAD now names a blob that was never downloaded.
    git(&repo, home, &["reset", "-q", "--soft", "origin/main"]);

    let script = |name: &str, body: &str| {
        markers
            .script(name, body)
            .to_str()
            .expect("owned fixture path")
            .to_owned()
    };
    for (key, value) in [
        ("diff.external", script("all-extdiff", "exit 0")),
        ("diff.tc.textconv", script("all-textconv", "cat \"$1\"")),
        ("remote.origin.uploadpack", script("all-fetch", "exit 1")),
    ] {
        git(&repo, home, &["config", key, &value]);
    }
    append(
        &repo.join(".git/config"),
        &format!(
            "[filter \"a=b\"]\n\tclean = {}\n\trequired = true\n",
            script("all-filter-eq", "cat")
        ),
    );
    write(
        &home.join(".gitconfig"),
        &format!(
            "[filter \"glob\"]\n\tprocess = {}\n\trequired = true\n",
            script("all-filter-global", "exit 1")
        ),
    );
    let module_filter = script("all-module-filter", "cat");
    git(
        &repo.join("mod"),
        home,
        &["config", "filter.in.clean", &module_filter],
    );
    let hooks = repo.join(".git/hooks");
    fs::create_dir_all(&hooks).expect("owned hooks");
    let hook = hooks.join("post-index-change");
    write_executable(
        &hook,
        &format!("#!/bin/sh\nexec '{}'\n", script("all-hook", "exit 0")),
    );
    // Last, so that no setup command above runs it.
    let fsmonitor = script("all-fsmonitor", "exit 1");
    git(&repo, home, &["config", "core.fsmonitor", &fsmonitor]);

    for name in ["a.txt", "eq.f1", "glob.f2", "conv.tc"] {
        append(&repo.join(name), "changed\n");
    }
    write(&repo.join("new.txt"), "n\n");
    write(&repo.join("ignored"), "i\n");
    fs::remove_file(repo.join("plain.txt")).expect("owned fixture file");
    for link in ["plain.txt", "new-link"] {
        symlink(outside.join("secret.txt"), repo.join(link)).expect("owned link");
    }
    touch(&repo.join("mod/s.f"));
    markers.fired();
    repo
}

/// A folder holding a `git` that behaves like one older than 2.45: it rejects `--no-lazy-fetch`
/// and does not know `GIT_NO_LAZY_FETCH`. Put it first in PATH.
pub fn old_git(dir: &Path) -> PathBuf {
    // Found now, by absolute path: a lookup at run time would find the wrapper itself.
    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("find Git");
    assert!(found.status.success(), "Git is not in PATH");
    let real = String::from_utf8(found.stdout).expect("Git path");
    let bin = dir.join("old-git");
    fs::create_dir_all(&bin).expect("owned wrapper folder");
    write_executable(
        &bin.join("git"),
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = --no-lazy-fetch ] && exit 129; done\n\
             unset GIT_NO_LAZY_FETCH\nexec '{}' \"$@\"\n",
            real.trim()
        ),
    );
    bin
}
