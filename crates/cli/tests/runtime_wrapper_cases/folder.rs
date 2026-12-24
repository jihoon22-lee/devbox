//! A personal run's unit names the saved folder; the wrapper starts nothing anywhere else.
use super::Fixture;
use std::path::{Path, PathBuf};

const REFUSED: i32 = 79;
const SENTENCE: &str = "저장한 폴더가 없거나 다른 곳을 가리켜 명령을 시작하지 않았습니다.";

fn folder(f: &Fixture, name: &str) -> PathBuf {
    let path = f.temp.path().join(name);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize().expect("fixture folder")
}

/// `devbox <command> --run run-1 -- sh -c <script>`, standing in `cwd`.
fn run(f: &Fixture, command: &str, cwd: &Path, saved: Option<&Path>, script: &str) -> Option<i32> {
    let mut wrapper = f.command();
    wrapper.current_dir(cwd);
    if let Some(saved) = saved {
        wrapper.env("DEVBOX_RUN_FOLDER", saved);
    }
    wrapper
        .args([command, "--run", "run-1", "--", "sh", "-c", script])
        .status()
        .expect("wrapper")
        .code()
}

const SCRIPT: &str = "printf %s \"${DEVBOX_RUN_FOLDER-unset}\" > ran; exit 79";

#[test]
fn a_command_in_the_saved_folder_runs_and_its_own_79_stays_restartable() {
    let f = Fixture::new();
    let work = folder(&f, "work");
    // Only the refusal may end the unit with its code; the record keeps the command's.
    assert_eq!(run(&f, "exec", &work, Some(&work), SCRIPT), Some(1));
    assert_eq!(f.exit().code, Some(REFUSED));
    let seen = std::fs::read_to_string(work.join("ran")).expect("the command ran");
    assert_eq!(seen, "unset");
}

/// systemd ends a unit with 200 when it cannot enter the folder, and that is not retried either.
#[test]
fn a_personal_commands_own_200_stays_restartable() {
    let f = Fixture::new();
    let work = folder(&f, "work");
    assert_eq!(run(&f, "exec", &work, Some(&work), "exit 200"), Some(1));
    assert_eq!(f.exit().code, Some(200));
    let f = Fixture::new();
    assert_eq!(run(&f, "exec", &work, None, "exit 200"), Some(200));
}

#[test]
fn a_project_run_is_not_checked() {
    let f = Fixture::new();
    let work = folder(&f, "work");
    assert_eq!(run(&f, "exec", &work, None, SCRIPT), Some(REFUSED));
    assert!(work.join("ran").is_file());
}

#[test]
fn a_command_elsewhere_than_the_saved_folder_does_not_start() {
    // `exec-attempt` refuses before it asks the daemon, which is not there, for secrets.
    for command in ["exec", "exec-attempt"] {
        let f = Fixture::new();
        let (work, other) = (folder(&f, "work"), folder(&f, "other"));
        std::fs::rename(&work, f.temp.path().join("work-old")).expect("owned folder");
        std::os::unix::fs::symlink(&other, &work).expect("owned link");
        assert_eq!(
            run(&f, command, &work, Some(&work), SCRIPT),
            Some(REFUSED),
            "{command}"
        );
        assert!(!other.join("ran").exists(), "{command}");
        assert_eq!(f.exit().code, Some(REFUSED), "{command}");
        let log = f.log();
        assert!(log.contains(SENTENCE), "{command}: {log}");
        assert!(!log.contains(work.to_str().expect("UTF-8")), "{log}");
    }
}
