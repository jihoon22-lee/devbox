//! What two programs may read differently counts as found, and nothing in a folder makes the
//! search hang, grow or answer "nothing" by mistake.

use super::trust::files;
use crate::adapter::codex::Codex;
use crate::adapter::{Place, Tool, TrustFiles};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const SKILL: &str = ".claude/skills/s/SKILL.md";
const LOCAL: &str = ".claude/settings.local.json";

fn write(root: &Path, file: &str, text: impl AsRef<[u8]>) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("file");
}

/// A temporary folder with no `.git` above it.
fn root() -> (TempDir, PathBuf) {
    let base = [std::env::temp_dir(), PathBuf::from("/dev/shm")]
        .into_iter()
        .find(|base| base.ancestors().all(|above| !above.join(".git").exists()))
        .expect("a folder outside every repository");
    let folder = tempfile::tempdir_in(base).expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

fn look(root: &Path, folder: &str, command: &str) -> io::Result<TrustFiles> {
    let var = |_: &str| -> Option<OsString> { None };
    files(&Place {
        folder: &root.join(folder),
        home: &root.join("home"),
        var: &var,
        command,
    })
}

fn listed(root: &Path, trust: &TrustFiles) -> Vec<String> {
    trust
        .files
        .iter()
        .map(|file| {
            let file = file.strip_prefix(root).expect("below the root");
            file.to_string_lossy().into_owned()
        })
        .collect()
}

fn found(root: &Path, folder: &str) -> Vec<String> {
    listed(root, &look(root, folder, "claude").expect("readable"))
}

#[test]
fn a_git_file_with_unusual_text_is_asked_about() {
    let gitdirs: [&[u8]; 8] = [
        b"\xef\xbb\xbfgitdir: g/worktrees/w\n",
        b"x\ngitdir: g/worktrees/w\n",
        b"gitdir: g/worktrees/w \n",
        b"gitdir:g/worktrees/w\n",
        b"  gitdir: g/worktrees/w\n",
        b"gitdir: g/worktrees/w\n\n",
        b"gitdir: g/worktrees/w\n\xff",
        b"gitdir: g/worktrees/w\tx\ngitdir: g/worktrees/w",
    ];
    for text in gitdirs {
        let (_keep, root) = root();
        write(&root, "w/g/worktrees/w/commondir", "../..\n");
        // The same name with a space, which one program keeps and another trims.
        fs::create_dir_all(root.join("w/g/worktrees/w ")).expect("folder");
        write(&root, &format!("w/g/{SKILL}"), "");
        write(&root, "w/.git", text);
        assert_eq!(
            found(&root, "w"),
            ["w/.git".to_owned(), format!("w/g/{SKILL}")],
            "{:?}",
            String::from_utf8_lossy(text)
        );
    }
    let commons: [&[u8]; 4] = [
        b"\xef\xbb\xbf../..\n",
        b"../.. \n",
        b"../..\n\n",
        b"../..\r\r\n",
    ];
    for text in commons {
        let (_keep, root) = root();
        write(&root, "w/.git", "gitdir: g/worktrees/w\n");
        write(&root, "w/g/worktrees/w/commondir", text);
        write(&root, &format!("w/g/{SKILL}"), "");
        assert_eq!(
            found(&root, "w"),
            ["w/.git".to_owned(), format!("w/g/{SKILL}")],
            "{:?}",
            String::from_utf8_lossy(text)
        );
    }
    let (_keep, root) = root();
    let name = OsString::from_vec(b"g\xff".to_vec());
    fs::create_dir_all(root.join("w").join(&name)).expect("folder");
    write(&root, "w/.git", b"gitdir: g\xff\n");
    assert_eq!(found(&root, "w"), ["w/.git"]);
    // One line end of either kind is how it is written.
    write(&root, "w/.git", b"gitdir: h\r\n");
    fs::create_dir_all(root.join("w/h")).expect("folder");
    assert_eq!(found(&root, "w"), Vec::<String>::new());
}

#[test]
fn a_git_that_is_neither_file_nor_folder_is_an_error() {
    let (_keep, root) = root();
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    fs::create_dir_all(root.join("repo/in")).expect("folder");
    let git = root.join("repo/in/.git");
    symlink("/dev/null", &git).expect("link");
    assert!(look(&root, "repo/in", "claude").is_err(), "a device");
    fs::remove_file(&git).expect("removed");
    let _socket = UnixListener::bind(&git).expect("socket");
    assert!(look(&root, "repo/in", "claude").is_err(), "a socket");
    fs::remove_file(&git).expect("removed");
    fifo(&git);
    assert!(look(&root, "repo/in", "claude").is_err(), "a FIFO");
}

fn fifo(path: &Path) {
    let made = Command::new("mkfifo").arg(path).status().expect("mkfifo");
    assert!(made.success());
}

#[test]
fn a_git_text_that_is_not_a_small_file_is_an_error() {
    let large = "x".repeat(64 * 1024 + 1);
    let (_keep, root) = root();
    write(&root, "w/.git", "gitdir: g\n");
    fs::create_dir_all(root.join("w/g")).expect("folder");
    let common = root.join("w/g/commondir");
    let both = |name: &str| {
        assert!(look(&root, "w", "claude").is_err(), "{name}");
        let var = |_: &str| None;
        let place = Place {
            folder: &root.join("w"),
            home: &root.join("home"),
            var: &var,
            command: "codex",
        };
        assert!(Codex.trust_files(&place).is_err(), "{name}, Codex");
    };
    fifo(&common);
    both("a FIFO");
    fs::remove_file(&common).expect("removed");
    symlink("/dev/zero", &common).expect("link");
    both("/dev/zero");
    fs::remove_file(&common).expect("removed");
    fs::write(&common, &large).expect("file");
    both("too large");
    fs::write(&common, &large[1..]).expect("file");
    assert!(look(&root, "w", "claude").is_err(), "a name too long");
    fs::remove_file(&common).expect("removed");
    write(&root, "w/.git", &large);
    both("a large .git");
}

#[test]
fn a_git_of_an_unusual_layout_is_asked_about() {
    // A folder that says its common folder is elsewhere.
    let (_keep, root) = root();
    write(&root, "w/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "w/.git/commondir", "../g\n");
    write(&root, &format!("w/g/{SKILL}"), "");
    assert_eq!(
        found(&root, "w"),
        ["w/.git".to_owned(), format!("w/g/{SKILL}")]
    );

    // A linked file: its relative path may be read from the link or from the file.
    let (_keep, root) = self::root();
    write(&root, "away/file", "gitdir: g\n");
    write(&root, "away/g/commondir", "../h\n");
    write(&root, &format!("away/h/{SKILL}"), "");
    fs::create_dir_all(root.join("w/g")).expect("folder");
    symlink(root.join("away/file"), root.join("w/.git")).expect("link");
    assert_eq!(
        found(&root, "w"),
        [format!("away/h/{SKILL}"), "w/.git".to_owned()]
    );
}

#[test]
fn the_usual_layouts_do_not_list_git() {
    let (_keep, root) = root();
    // `.bare`, with a worktree that names it by a relative path.
    write(&root, "proj/.git", "gitdir: ./.bare\n");
    write(&root, "proj/.bare/worktrees/feat/commondir", "../..\n");
    write(&root, "proj/feat/.git", "gitdir: ../.bare/worktrees/feat\n");
    write(&root, &format!("proj/{LOCAL}"), "{}");
    assert_eq!(found(&root, "proj/feat"), [format!("proj/{LOCAL}")]);
    assert_eq!(found(&root, "proj"), [format!("proj/{LOCAL}")]);
    // A worktree of a bare repository.
    write(&root, "bare.git/worktrees/t/commondir", "../..\n");
    let gitdir = root.join("bare.git/worktrees/t");
    write(&root, "t/.git", format!("gitdir: {}\n", gitdir.display()));
    assert_eq!(found(&root, "t"), Vec::<String>::new());
    // A submodule in a linked worktree, and a worktree of a submodule.
    write(&root, "super/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "super/.git/worktrees/w/commondir", "../..\n");
    fs::create_dir_all(root.join("super/.git/worktrees/w/modules/sub")).expect("folder");
    write(&root, "w/.git", "gitdir: ../super/.git/worktrees/w\n");
    write(
        &root,
        "w/sub/.git",
        "gitdir: ../../super/.git/worktrees/w/modules/sub\n",
    );
    assert_eq!(found(&root, "w/sub"), Vec::<String>::new());
    write(
        &root,
        "super/.git/modules/sub/worktrees/s/commondir",
        "../..\n",
    );
    write(
        &root,
        "s/.git",
        "gitdir: ../super/.git/modules/sub/worktrees/s\n",
    );
    assert_eq!(found(&root, "s"), Vec::<String>::new());
}

/// Plain commands: the words are what they say, and only what is in the folder is asked about.
#[test]
fn a_plain_command_is_read_as_written() {
    let (_keep, root) = root();
    for file in ["w/a.json", "w/b.json", "p/plugin", "home/x.json"] {
        write(&root, file, "");
    }
    let rows: [(&str, bool, &[&str]); 8] = [
        ("claude", true, &[]),
        ("claude --model opus", true, &[]),
        ("claude --settings /etc/x.json", true, &[]),
        ("claude --settings ~/x.json", true, &[]),
        (
            "CLAUDE_CONFIG_DIR=/a/b claude\t--settings /etc/x.json",
            true,
            &[],
        ),
        (
            "FOO=1 claude --mcp-config a.json b.json",
            false,
            &["w/a.json", "w/b.json"],
        ),
        ("/usr/bin/claude --plugin-dir=../p", false, &["w/../p"]),
        ("claude --settings c.json", false, &[]),
    ];
    for (command, without, files) in rows {
        let trust = look(&root, "w", command).expect("readable");
        assert_eq!(trust.without, without, "{command}");
        assert_eq!(listed(&root, &trust), files, "{command}");
    }
}

#[test]
fn quoted_and_escaped_settings_are_literal_paths() {
    let (_keep, root) = root();
    for (args, path) in [
        ("'$HOME/own.json'", "$HOME/own.json"),
        (r#""~/own.json""#, "~/own.json"),
        ("a~/own.json", "a~/own.json"),
        ("own\\ file.json", "own file.json"),
        ("own\u{3000}.json", "own\u{3000}.json"),
    ] {
        let file = format!("w/{path}");
        write(&root, &file, "");
        let command = format!("claude  --settings  {args}");
        let trust = look(&root, "w", &command).expect("readable");
        assert_eq!(listed(&root, &trust), [file], "{command}");
        assert!(!trust.without && !trust.ask_each_time);
    }
}

/// A command the parser refuses has no reliable words to show.
#[test]
fn a_command_that_is_not_plain_is_asked_about() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    for command in [
        "FOO=$BAR claude",
        "env --chd=sub claude --settings own.json",
        "env -Csub claude --settings own.json",
        "X=/p/claude env --chdir=sub claude --settings own.json",
        "cd sub && claude --settings own.json",
        "claude 2>&- --settings own.json",
        "claude --settings $PWD/own.json",
        "claude --settings *.json",
        "claude --settings ~bob/own.json",
        "claude\n--settings own.json",
        "claude --add-dir \"$X\"",
    ] {
        let trust = look(&root, "w", command).expect("readable");
        assert!(trust.ask_each_time && !trust.without, "{command}");
        assert!(trust.files.is_empty());
        assert_eq!(trust.unresolved.len(), 1);
        assert!(trust.unresolved[0].starts_with("설정 경로 ("));
    }
    for command in ["mytool --settings own.json", "mytool --set'tings'=own.json"] {
        let trust = look(&root, "w", command).expect("readable");
        assert!(trust.ask_each_time && !trust.without, "{command}");
        assert_eq!(trust.unresolved, ["--settings own.json"]);
    }
    // An assignment, part of a program name or text inside another argument is no option.
    write(&root, "w/b", "");
    let trust = look(&root, "w", "X=--plugin-dir claude --settings b").expect("readable");
    assert_eq!(listed(&root, &trust), ["w/b"]);
    assert!(trust.unresolved.is_empty());
    for command in [
        "claude\u{3000}--settings own.json",
        "claude --append-system-prompt 'claude --settings own.json; true'",
    ] {
        let trust = look(&root, "w", command).expect("readable");
        assert!(trust.without && !trust.ask_each_time, "{command}");
    }
}

/// It may hold a key: of a long one the question, and what is stored of the answer, has the start.
#[test]
fn a_long_value_in_the_command_is_cut() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    let shown = |command: &str| {
        let trust = look(&root, "w", command).expect("readable");
        assert!(!trust.without, "{command}");
        if let [word] = &trust.unresolved[..] {
            return word.clone();
        }
        let [shown] = &listed(&root, &trust)[..] else {
            panic!("{command}");
        };
        shown.clone()
    };
    let start = format!("'{{\"{}\"", "가".repeat(76));
    assert_eq!(start.chars().count(), 80);
    for option in ["--settings ", "--settings=", "--mcp-config  "] {
        let value = "가".repeat(80);
        let whole = shown(&format!("mytool {option}{value}"));
        assert_eq!(
            whole,
            format!("{} {value}", option.trim_end_matches([' ', '=']))
        );
        let cut = |key: &str| shown(&format!("claude {option}{start}: \"{key}\"}}'"));
        let one = cut("key-1");
        let option = option.trim_end_matches([' ', '=']);
        assert!(one.starts_with(&format!("w/{option} {start}…")), "{one}");
        assert!(!one.contains("key"), "{one}");
        // Another value is another question.
        assert_eq!(one, cut("key-1"));
        assert_ne!(one, cut("key-2"));
    }
}

#[test]
fn a_line_separator_in_a_path_is_not_plain() {
    for separator in ['\u{2028}', '\u{2029}'] {
        let (_keep, root) = root();
        let name = format!("g{separator}h");
        fs::create_dir_all(root.join("w").join(&name)).expect("folder");
        write(&root, "w/.git", format!("gitdir: {name}\n"));
        assert_eq!(found(&root, "w"), ["w/.git"]);
    }
}

#[test]
fn a_commondir_link_that_leads_nowhere_is_asked_about() {
    let (_keep, root) = root();
    write(&root, "w/.git", "gitdir: g\n");
    fs::create_dir_all(root.join("w/g")).expect("folder");
    symlink("gone", root.join("w/g/commondir")).expect("link");
    assert_eq!(found(&root, "w"), ["w/.git"]);
}
