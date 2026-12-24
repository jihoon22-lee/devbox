//! An isolated child process, fixture Git and the "nothing ran, nothing was written" check.
// Each test binary uses its own part of these.
#![allow(dead_code)]

use devbox_git::untrusted::{
    UntrustedChanges, UntrustedFiles, UntrustedFolder, UntrustedPatch, UntrustedStatus,
};
use devbox_test_support::Markers;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::SystemTime,
};

const ROOT: &str = "DEVBOX_UNTRUSTED_ROOT";
pub use devbox_test_support::OUTSIDE_SECRET as SECRET;

pub struct Lab {
    pub root: PathBuf,
    pub home: PathBuf,
    pub markers: Markers,
}

/// The daemon's HOME, PATH and `GIT_*` are process state, so each test runs again in a child of
/// its own. The parent answers `None` once the child passed; the child answers its lab.
pub fn isolated(
    name: &str,
    env: impl FnOnce(&Path) -> Vec<(&'static str, OsString)>,
) -> Option<Lab> {
    if let Some(root) = std::env::var_os(ROOT) {
        let root = PathBuf::from(root);
        return Some(Lab {
            home: root.join("home"),
            markers: Markers::new(&root),
            root,
        });
    }
    let root = tempfile::tempdir().expect("owned lab");
    std::fs::create_dir(root.path().join("home")).expect("owned home");
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command.args([name, "--exact", "--nocapture"]);
    for (key, _) in std::env::vars_os() {
        if key.as_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env(ROOT, root.path())
        .env("HOME", root.path().join("home"))
        .env_remove("XDG_CONFIG_HOME")
        .envs(env(root.path()));
    let output = command.output().expect("owned child");
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    None
}

impl Lab {
    /// Fixture Git: only HOME, PATH and an identity, so planted variables cannot redirect it.
    pub fn run(&self, dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(dir)
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", std::env::var_os("PATH").expect("PATH"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            // A commit would start git's maintenance in the background, which writes into the
            // repository while a test compares it. The code under test does not get these.
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "maintenance.auto")
            .env("GIT_CONFIG_VALUE_0", "false")
            .env("GIT_CONFIG_KEY_1", "gc.auto")
            .env("GIT_CONFIG_VALUE_1", "0")
            .env("LC_ALL", "C");
        for who in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{who}_NAME"), "t")
                .env(format!("GIT_{who}_EMAIL"), "t@example.invalid");
        }
        command.envs(env.iter().copied());
        command.output().expect("fixture Git")
    }

    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.run(dir, args, &[]);
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A committed repository `<root>/<name>`.
    pub fn repo(&self, name: &str, files: &[(&str, &str)], attributes: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).expect("owned repo");
        self.git(&dir, &["init", "-q", "-b", "main"]);
        for (path, text) in files {
            write(&dir.join(path), text);
        }
        if !attributes.is_empty() {
            write(&dir.join(".gitattributes"), attributes);
        }
        self.git(&dir, &["add", "-A"]);
        self.git(&dir, &["commit", "-qm", "first"]);
        dir
    }

    pub fn script(&self, name: &str, body: &str) -> String {
        let path = self.markers.script(name, body);
        path.to_str().expect("owned path").to_owned()
    }

    /// Runs ordinary Git on a copy, because it writes, and answers what it ran.
    pub fn ordinary(&self, repo: &Path, commands: &[&[&str]], env: &[(&str, &str)]) -> Vec<String> {
        let copy = tempfile::tempdir_in(&self.root).expect("owned copy");
        let target = copy.path().join("repo");
        let copied = Command::new("cp")
            .arg("-a")
            .args([repo, &target])
            .status()
            .expect("copy repository");
        assert!(copied.success());
        self.markers.fired();
        let mut seen = Vec::new();
        for args in commands {
            self.run(&target, args, env);
            seen.extend(self.markers.fired());
        }
        seen.sort();
        seen.dedup();
        seen
    }

    pub fn assert_hostile(&self, repo: &Path, commands: &[&[&str]], planted: &[&str]) {
        let seen = self.ordinary(repo, commands, &[]);
        for name in planted {
            assert!(
                seen.iter().any(|s| s == name),
                "ordinary Git did not run {name}: {seen:?}"
            );
        }
    }
}

pub fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("owned folder");
    std::fs::write(path, text).expect("owned file");
}

pub fn append(path: &Path, bytes: &[u8]) {
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .expect("owned file");
}

/// Stat-dirty with the same content.
pub fn touch(path: &Path) {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("owned file");
    let time = file.metadata().and_then(|m| m.modified()).expect("time");
    file.set_modified(time + std::time::Duration::from_secs(5))
        .expect("time");
}

/// Content and modification time of everything below `.git`, folders included: a lock file that
/// came and went leaves its mark on the folder.
pub fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    fn walk(path: &Path, out: &mut BTreeMap<PathBuf, (SystemTime, Vec<u8>)>) {
        let meta = std::fs::symlink_metadata(path).expect("owned metadata");
        let body = if meta.is_file() {
            std::fs::read(path).expect("owned file")
        } else {
            Vec::new()
        };
        out.insert(path.to_owned(), (meta.modified().expect("time"), body));
        if meta.is_dir() {
            for entry in std::fs::read_dir(path).expect("owned folder") {
                walk(&entry.expect("entry").path(), out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

pub async fn open(dir: &Path) -> Option<UntrustedFolder> {
    let file = std::fs::File::open(dir).expect("owned folder");
    UntrustedFolder::open(file).await.expect("open folder")
}

pub struct View {
    pub changes: UntrustedChanges,
    pub patches: BTreeMap<String, UntrustedPatch>,
    pub files: UntrustedFiles,
}

impl View {
    pub fn states(&self) -> BTreeMap<&str, UntrustedStatus> {
        let items = self.changes.items.iter();
        items.map(|c| (c.path.as_str(), c.status)).collect()
    }

    pub fn text(&self, path: &str) -> &str {
        match &self.patches[path] {
            UntrustedPatch::Text { patch, .. } => patch,
            UntrustedPatch::Missing => panic!("{path} is missing"),
        }
    }
}

/// Lists, opens every listed patch and the file list, then requires that no planted command ran
/// and nothing below `.git` changed.
pub async fn quiet_view(lab: &Lab, dir: &Path) -> View {
    let gitdir = dir
        .ancestors()
        .map(|dir| dir.join(".git"))
        .find(|path| path.exists())
        .expect("repository");
    lab.markers.fired();
    let before = snapshot(&gitdir);
    let folder = open(dir).await.expect("a work tree");
    let changes = folder.changes(5000).await.expect("changes");
    let mut patches = BTreeMap::new();
    for change in &changes.items {
        let patch = folder.patch(&change.path).await.expect("patch");
        patches.insert(change.path.clone(), patch);
    }
    let files = folder.files(20_000).await.expect("files");
    assert_eq!(
        lab.markers.fired(),
        Vec::<String>::new(),
        "the view ran a command"
    );
    let after = snapshot(&gitdir);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .collect();
    assert!(changed.is_empty(), "the view wrote below .git: {changed:?}");
    View {
        changes,
        patches,
        files,
    }
}
