use super::apart::{MISPLACED, line, misplaced, ready};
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
        "bin/omp --x \"$HOME/y\"",
        "nice bin/omp",
        "env -u X bin/omp",
        "omp --append-system-prompt \"$(cat x)\" ./notes.md",
        ". ./env.sh; exec omp",
    ];
    for command in leaning {
        let why = misplaced(Family::Omp, command);
        assert_eq!(why, Some(MISPLACED), "{command:?}");
        // The others start in the work folder, where the words mean what they do in a terminal.
        for family in [Family::Pi, Family::Claude, Family::Antigravity] {
            assert_eq!(misplaced(family, command), None, "{family:?} {command:?}");
        }
    }
    let whole = [
        "omp",
        "/opt/omp/bin/omp --verbose",
        "~/.local/bin/omp",
        "$HOME/bin/omp",
        "\"${HOME:-/a;b}/bin/omp\"",
        "npx @oh-my-pi/cli --verbose",
        "npx @mine/omp",
        "npx --package=@x/omp omp",
        "PI_CODING_AGENT_DIR=~/.config/omp omp",
        "env PI_CONFIG_DIR=~/.config/omp omp",
        "nice /opt/omp",
        "nice omp --extension /srv/mine.ts",
        "omp --model openai/gpt-5 --theme .dark",
        "omp --append-system-prompt 'say it . or not'",
        "omp ...",
        // The dot is a command of the shell there.
        ". ~/.nvm/nvm.sh; exec omp",
        "true && . ~/.nvm/nvm.sh && omp",
    ];
    for command in whole {
        assert_eq!(misplaced(Family::Omp, command), None, "{command:?}");
    }
}

/// No shell profile may move to another folder after the trust question.
#[test]
fn a_command_that_starts_the_tool_somewhere_else_is_seen() {
    let of = |family, command: &str, name: &str| {
        super::launch::unusable(family, &command.replace("TOOL", name))
    };
    let moving = [
        "cd sub && TOOL",
        "cd ./x && TOOL",
        "cd /srv/app; exec TOOL --verbose",
        "command -p cd sub && TOOL",
        "time -p cd sub; TOOL",
        "cd \"$HOME/src\" && TOOL",
        "true && 'cd' sub && TOOL",
        "A=1 command cd sub && TOOL",
        "if [ -d sub ]; then cd sub; fi; TOOL",
        "pushd sub > /dev/null; TOOL",
        "(cd sub; make); TOOL",
        "env -C sub TOOL",
        "env -Csub TOOL",
        "/usr/bin/env -iC sub TOOL",
        "nice env -u X --unset Y -C sub TOOL",
        "env --chdir sub TOOL",
        "env -i --chdir=sub A=1 TOOL",
        "env --ch=sub TOOL",
        "env --argv0 x -C sub TOOL",
        "env --uns X -C sub TOOL",
    ];
    // The old folder check alone passed these, but they are not simple tool invocations.
    let uncertain = [
        "env -u cd TOOL",
        "env -uC TOOL -C",
        "env --unset=C TOOL",
        "env --argv0=x -- TOOL -C",
        "env A=1 TOOL --chdir",
        "echo 'cd sub' && TOOL",
        "make -C /srv/app && TOOL",
        "zoxide add cd; TOOL",
    ];
    for (family, program) in [
        (Family::Codex, "codex"),
        (Family::Claude, "claude"),
        (Family::Antigravity, "agy"),
        (Family::OpenCode, "opencode"),
        (Family::Pi, "pi"),
        (Family::Omp, "omp"),
    ] {
        for command in moving.into_iter().chain(uncertain) {
            assert!(
                of(family, command, program).is_some(),
                "{family:?} {command}"
            );
        }
        for command in [
            "TOOL",
            "A=cd TOOL --append-system-prompt cd",
            "env A=1 TOOL",
        ] {
            assert_eq!(of(family, command, program), None, "{family:?} {command}");
        }
    }
}
