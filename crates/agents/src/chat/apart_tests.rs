use super::apart::{line, misplaced, ready};
use devbox_harness::adapter::Family;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path)
        .expect("folder")
        .permissions()
        .mode()
        & 0o777
}

fn unprepared(path: &Path) -> String {
    format!(
        "빈 폴더를 준비하지 못했습니다. 이 경로를 확인하세요: {}",
        path.display()
    )
}

#[test]
fn makes_a_private_folder_and_gives_it_again() {
    let data = tempfile::tempdir().expect("data");
    let folder = ready(data.path()).expect("made");
    assert_eq!(folder, data.path().join("agent-apart"));
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(ready(data.path()), Ok(folder));
}

#[test]
fn refuses_what_is_not_an_empty_folder_of_its_own() {
    let data = tempfile::tempdir().expect("data");
    let folder = data.path().join("agent-apart");
    let elsewhere = data.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("folder");

    std::os::unix::fs::symlink(&elsewhere, &folder).expect("link");
    assert_eq!(ready(data.path()), Err(unprepared(&folder)));
    fs::remove_file(&folder).expect("remove");

    fs::write(&folder, "").expect("file");
    assert_eq!(ready(data.path()), Err(unprepared(&folder)));
    fs::remove_file(&folder).expect("remove");

    fs::create_dir(&folder).expect("folder");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).expect("mode");
    assert_eq!(ready(data.path()), Err(unprepared(&folder)));
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).expect("mode");

    fs::write(folder.join(".env"), "A=1").expect("file");
    let full = format!(
        "비어 있어야 하는 폴더에 파일이 있습니다. 파일을 옮기세요: {}",
        folder.display()
    );
    assert_eq!(ready(data.path()), Err(full));
    assert_eq!(
        fs::read_to_string(folder.join(".env")).expect("kept"),
        "A=1"
    );
}

#[test]
fn the_line_runs_in_the_folder_or_not_at_all() {
    let data = tempfile::tempdir().expect("data");
    let folder = data.path().join("it's a folder");
    fs::create_dir(&folder).expect("folder");
    let run = |shell: String| {
        Command::new("bash")
            .args(["-c", &shell])
            .current_dir(data.path())
            .output()
            .expect("bash")
    };
    let said = run(line(&folder, "pwd -P"));
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim_end(),
        folder
            .canonicalize()
            .expect("path")
            .to_str()
            .expect("UTF-8")
    );

    fs::remove_dir(&folder).expect("remove");
    let said = run(line(&folder, "true; echo ran"));
    assert!(said.stdout.is_empty(), "ran outside the folder");
    assert!(!said.status.success());
}

#[test]
fn a_command_that_names_the_folder_it_starts_in_is_seen() {
    let leaning = [
        "./omp",
        "../bin/omp",
        "bin/omp --verbose",
        "'my tools/omp'",
        "A=1 bin/omp",
        "env A=1 exec bin/omp",
        "omp --extension ./mine.ts",
        "omp --extension '../mine.ts'",
        "omp --config ..",
        "direnv exec . omp",
        "direnv exec \".\" omp",
        "cd ./x && omp",
        "bin/omp --x \"$HOME/y\"",
        "omp --append-system-prompt \"$(cat x)\" ./notes.md",
        ". ./env.sh; exec omp",
    ];
    for command in leaning {
        assert!(misplaced(Family::Omp, command), "{command:?}");
        // The others start in the work folder, where the words mean what they do in a terminal.
        for family in [Family::Pi, Family::Claude, Family::Antigravity] {
            assert!(!misplaced(family, command), "{family:?} {command:?}");
        }
    }
    let whole = [
        "omp",
        "/opt/omp/bin/omp --verbose",
        "~/.local/bin/omp",
        "$HOME/bin/omp",
        "\"${HOME:-/a;b}/bin/omp\"",
        "npx @oh-my-pi/cli --verbose",
        "nice omp --extension /srv/mine.ts",
        "omp --model openai/gpt-5 --theme .dark",
        "omp --append-system-prompt 'say it . or not'",
        "omp ...",
        // The dot is a command of the shell there.
        ". ~/.nvm/nvm.sh; exec omp",
        "true && . ~/.nvm/nvm.sh && omp",
    ];
    for command in whole {
        assert!(!misplaced(Family::Omp, command), "{command:?}");
    }
}
