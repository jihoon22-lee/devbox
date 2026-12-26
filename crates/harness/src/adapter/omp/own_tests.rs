use super::Omp;
use super::open_tests::{Drive, FRESH, STORED, open, state};
use crate::adapter::rpc::Record;
use crate::adapter::*;
use crate::model::ReportedPermission;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use tempfile::TempDir;

/// A temporary HOME, with the settings file of omp when a text is given.
fn home(config: Option<&str>) -> TempDir {
    let home = tempfile::tempdir().expect("a folder");
    fs::create_dir_all(home.path().join(".omp/agent")).expect("folders");
    if let Some(config) = config {
        fs::write(home.path().join(".omp/agent/config.yml"), config).expect("a file");
    }
    home
}

fn recalled(home: &Path, command: &str, vars: &[(&str, &str)], given: Open) -> Open {
    let var = |name: &str| {
        vars.iter()
            .find(|(var, _)| *var == name)
            .map(|(_, value)| OsString::from(value))
    };
    let place = Place {
        folder: Path::new("/w"),
        home,
        var: &var,
        command,
    };
    let mut recalled = given;
    Omp.recall(&mut recalled, &place).expect("never an error");
    recalled
}

fn mode_with(home: &Path, command: &str, vars: &[(&str, &str)]) -> String {
    let open = recalled(home, command, vars, open());
    open.settings.permission.expect("a mode")
}

fn mode_of(config: &str) -> String {
    mode_with(home(Some(config)).path(), "omp", &[])
}

#[test]
fn nobody_chose_so_omp_asks() {
    assert_eq!(mode_with(home(None).path(), "omp", &[]), "always-ask");
    assert_eq!(
        mode_of("tools:\n  approvalMode: always-ask-cached"),
        "always-ask-cached"
    );
    assert_eq!(
        mode_of(
            "tools:\n  # how\n  approvalMode: 'yolo' # fast\n  approval:\n    bash: allow\nx: true\n"
        ),
        "yolo"
    );
    assert_eq!(
        mode_of("a: 1\r\n\r\ntools: # t\r\n  x: 1\r\n  approvalMode: \"write\""),
        "write"
    );

    for config in [
        "tools: { approvalMode: write }\n",
        "tools:\n  approvalMode: write\ntools:\n  x: 1\n",
        "other:\n  approvalMode: write\n",
        "tools:\n  x: 1\nother:\n  approvalMode: write\n",
        "tools:\n  deeper:\n    approvalMode: write\n",
        "tools:\n  x: 1\n\tapprovalMode: write\n",
        "tools:\n  approvalMode: ask\n",
        "tools:\n  # approvalMode: write\n",
        "tools:\n  approvalMode: 'write\n",
        "tools:\n  approvalMode:write\n",
        "tools: x\n  approvalMode: write\n",
        "x: 1\rtools:\n  approvalMode: write\n",
    ] {
        assert_eq!(mode_of(config), "always-ask", "{config:?}");
    }

    let yolo = "tools:\n  approvalMode: yolo\n";
    let large = format!("{yolo}# {}\n", "a".repeat(1024 * 1024));
    assert_eq!(mode_of(&large), "always-ask");

    let beside = home(Some(yolo));
    fs::write(beside.path().join(".omp/agent/config.yaml"), "").expect("a file");
    assert_eq!(mode_with(beside.path(), "omp", &[]), "always-ask");
    let folder = home(None);
    fs::create_dir(folder.path().join(".omp/agent/config.yml")).expect("a folder");
    assert_eq!(mode_with(folder.path(), "omp", &[]), "always-ask");

    let home = home(Some(yolo));
    assert_eq!(mode_with(home.path(), "omp", &[]), "yolo");
    for command in [
        "omp --profile work",
        "omp --profile=work",
        "omp --config x.yml",
        "omp --config=x.yml",
        "PI_CODING_AGENT_DIR=/x omp",
        "env OMP_ANY=1 omp",
        "HOME=/x omp",
    ] {
        assert_eq!(
            mode_with(home.path(), command, &[]),
            "always-ask",
            "{command}"
        );
    }
    for name in ["OMP_PROFILE", "PI_PROFILE", "PI_CONFIG_DIR"] {
        let vars = [(name, "work")];
        assert_eq!(mode_with(home.path(), "omp", &vars), "always-ask", "{name}");
    }
}

#[test]
fn the_users_own_folder_of_omp_is_where_the_variable_says() {
    let home = home(Some("tools:\n  approvalMode: yolo\n"));
    let other = tempfile::tempdir().expect("a folder");
    fs::write(
        other.path().join("config.yml"),
        "tools:\n  approvalMode: write\n",
    )
    .expect("a file");
    let at = other.path().to_str().expect("UTF-8");
    let dir = "PI_CODING_AGENT_DIR";
    assert_eq!(mode_with(home.path(), "omp", &[(dir, at)]), "write");
    assert_eq!(mode_with(home.path(), "omp", &[(dir, "")]), "yolo");
    // It would be read from where omp starts.
    assert_eq!(mode_with(home.path(), "omp", &[(dir, "x")]), "always-ask");
}

#[test]
fn the_mode_of_the_command_is_told() {
    let home = home(Some("tools:\n  approvalMode: yolo\n"));
    for (command, chosen, expected) in [
        ("omp --yolo", None, "yolo"),
        ("omp --approval-mode='write'", None, "write"),
        ("omp --\"yolo\"", None, "yolo"),
        ("omp --\\yolo", None, "yolo"),
        ("omp --yo'lo'", Some("always-ask"), "yolo"),
        (
            "env A=1 nice -n 5 omp --approval-mode='write'",
            None,
            "write",
        ),
        (
            "omp --append-system-prompt 'do not use --yolo here'",
            Some("write"),
            "write",
        ),
        ("omp --yolo", Some("always-ask"), "yolo"),
        ("omp --approval-mode write", None, "write"),
        ("omp --approval-mode=write", None, "write"),
        (
            "omp --approval-mode always-ask-cached",
            None,
            "always-ask-cached",
        ),
        (
            "omp --approval-mode yolo --approval-mode write",
            None,
            "write",
        ),
        (
            "omp --approval-mode write",
            Some("always-ask"),
            "always-ask",
        ),
        ("omp", Some("write"), "write"),
    ] {
        let mut given = open();
        given.settings.permission = chosen.map(Into::into);
        given.settings.model = Some("mock/mock-a".into());
        given.unsettled = vec!["i1".into()];
        let mut expected_open = given.clone();
        expected_open.settings.permission = Some(expected.into());
        expected_open.unsettled = Vec::new();
        expected_open.program = "omp".into();
        let open = recalled(home.path(), command, &[], given);
        assert_eq!(open, expected_open, "{command}");
    }

    let program = |command: &str| recalled(home.path(), command, &[], open()).program;
    assert_eq!(program("A=1 '/opt/omp-dev' -e x"), "omp-dev");
    assert_eq!(program(""), "omp");
    assert_eq!(program("\"$OMP\""), "omp");
}

/// A mode that is said and cannot be read is not one that was not said: the file's never counts.
#[test]
fn a_mode_of_the_command_that_cannot_be_read_asks() {
    let home = home(Some("tools:\n  approvalMode: yolo\n"));
    for command in [
        "omp --approval-mode \"$MODE\"",
        "omp --approval-mode $MODE",
        "omp --approval-mode",
        "omp --approval-mode=",
        "omp --approval-mode=\"$MODE\"",
        "omp --approval-mode ask",
        "omp --approval-mode write --approval-mode \"$MODE\"",
    ] {
        assert_eq!(
            mode_with(home.path(), command, &[]),
            "always-ask",
            "{command}"
        );
    }
}

#[test]
fn what_the_folder_can_override_is_not_told() {
    for (mode, told) in [("always-ask", None), ("yolo", Some("yolo"))] {
        let mut given = open();
        given.trust = FolderSettings::Use;
        given.shown = vec!["/w/.omp/config.yml".into()];
        given.settings.permission = Some(mode.into());
        let arguments = Omp.arguments(&given);
        assert!(arguments.windows(2).any(|w| w == ["--approval-mode", mode]));
        let step = Drive::ready(given).told(state(FRESH));
        let Some(Event::Reported(reported)) = step.events.get(1) else {
            panic!("{:?}", step.events);
        };
        let expected = ReportedPermission {
            value: told.map(Into::into),
            detail: told.unwrap_or_default().into(),
        };
        assert_eq!(reported.permission, Some(expected));
    }
}

#[test]
fn an_unused_conversation_is_made_anew() {
    let home = home(None);
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("sessions/s.jsonl");
    let record = Record {
        id: STORED.into(),
        file: file.clone(),
        folder: "/w".into(),
    };
    let mut given = open();
    given.conversation = Some(Conversation {
        id: serde_json::to_string(&record).expect("a record"),
        used: false,
    });
    let used = |open: &Open| open.conversation.as_ref().expect("stored").used;

    let gone = recalled(home.path(), "omp", &[], given.clone());
    assert!(!used(&gone));
    let arguments = Omp.arguments(&gone);
    assert!(arguments.windows(2).any(|w| w == ["--session-id", FRESH]));
    let step = Drive::ready(gone).told(state(FRESH));
    assert!(matches!(
        step.events.first(),
        Some(Event::Opened { replaced: true, .. })
    ));

    let sessions = folder.path().join("sessions");
    fs::create_dir(&sessions).expect("a folder");
    fs::write(&file, "x").expect("a file");
    let there = recalled(home.path(), "omp", &[], given.clone());
    assert!(used(&there));
    let arguments = Omp.arguments(&there);
    let resume = ["--resume", file.to_str().expect("UTF-8")];
    assert!(arguments.windows(2).any(|w| w == resume));

    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o000)).expect("closed");
    // Root reads it all the same.
    let denied = fs::metadata(&file).is_err();
    let closed = recalled(home.path(), "omp", &[], given);
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700)).expect("opened");
    if denied {
        assert!(used(&closed));
    }
}

#[test]
fn a_file_that_may_be_overlaid_or_moved_is_not_read() {
    let config = "tools:\n  approvalMode: yolo\n";
    let vars = [("PI_CONFIG_FILES", "/x/ask.yml")];
    assert_eq!(
        mode_with(home(Some(config)).path(), "omp", &vars),
        "always-ask"
    );

    for dotenv in [".env", ".omp/.env", ".omp/agent/.env"] {
        for line in [
            "PI_CONFIG_FILES=/x/ask.yml\n",
            "export OMP_CONFIG_FILES=/x/ask.yml\n",
            "PI_CODING_AGENT_DIR=/x\n",
            "OMP_PROFILE=work\n",
            "PI_CONFIG_DIR=.x\n",
        ] {
            let home = home(Some(config));
            fs::write(home.path().join(dotenv), line).expect("a file");
            let mode = mode_with(home.path(), "omp", &[]);
            assert_eq!(mode, "always-ask", "{dotenv} {line}");
        }
        let unreadable = home(Some(config));
        fs::create_dir(unreadable.path().join(dotenv)).expect("a folder");
        assert_eq!(mode_with(unreadable.path(), "omp", &[]), "always-ask");
        let other = home(Some(config));
        fs::write(other.path().join(dotenv), "AWS_PROFILE=x\nA=1\n").expect("a file");
        assert_eq!(mode_with(other.path(), "omp", &[]), "yolo", "{dotenv}");
    }
}

/// `bash -c` runs the command, so such a word may hold any flag.
#[test]
fn a_word_the_shell_rewrites_leaves_the_mode_unknown() {
    let home = home(Some("tools:\n  approvalMode: yolo\n"));
    let commands = [
        "omp $FLAGS",
        "omp `flags`",
        "omp --yolo;",
        "omp x&",
        "omp |x",
        "omp <x",
        "omp >x",
        "omp (x",
        "omp {--yolo,-x}",
        "omp *",
        "omp --y?lo",
        "omp --[y]olo",
        "omp ~x",
        "omp #x",
        "omp -x\n--approval-mode write",
        "omp --approval-mode write $FLAGS",
    ];
    for command in commands {
        assert_eq!(
            mode_with(home.path(), command, &[]),
            "always-ask",
            "{command}"
        );
        for (chosen, told) in [
            (None, None),
            (Some("always-ask"), None),
            (Some("write"), None),
            (Some("yolo"), Some("yolo")),
        ] {
            let mut given = open();
            given.settings.permission = chosen.map(Into::into);
            let open = recalled(home.path(), command, &[], given);
            let step = Drive::ready(open).told(state(FRESH));
            let Some(Event::Reported(reported)) = step.events.get(1) else {
                panic!("{:?}", step.events);
            };
            let value = reported
                .permission
                .as_ref()
                .and_then(|p| p.value.as_deref());
            assert_eq!(value, told, "{command} {chosen:?}");
        }
    }
    // The program itself may be found through a variable, and a flag that is plain still counts.
    assert_eq!(mode_with(home.path(), "A=1 $HOME/bin/omp", &[]), "yolo");
    assert_eq!(mode_with(home.path(), "~/bin/omp", &[]), "yolo");
}

#[test]
fn a_plan_that_approves_itself_still_asks() {
    let home = home(None);
    assert_eq!(mode_with(home.path(), "omp --plan-yolo", &[]), "always-ask");
}

/// Nothing is narrower, so keeping it cannot be wrong on the wide side.
#[test]
fn the_narrowest_mode_the_user_wrote_is_kept() {
    let cached = "always-ask-cached";
    let file = "tools:\n  approvalMode: always-ask-cached\n";
    let plain = home(None);
    let command = "omp --approval-mode always-ask-cached --append-system-prompt \"be brief\"";
    assert_eq!(mode_with(plain.path(), command, &[]), cached);

    let kept = home(Some(file));
    let command = "omp --append-system-prompt \"be brief\"";
    assert_eq!(mode_with(kept.path(), command, &[]), cached);
    let vars = [("PI_CONFIG_FILES", "/x/ask.yml")];
    assert_eq!(mode_with(kept.path(), "omp", &vars), cached);
    fs::write(kept.path().join(".env"), "PI_CONFIG_FILES=/x/ask.yml\n").expect("a file");
    assert_eq!(mode_with(kept.path(), "omp", &[]), cached);

    // A quoted prompt is one literal word. The approval mode remains known.
    let step = Drive::ready(recalled(kept.path(), command, &[], open())).told(state(FRESH));
    let Some(Event::Reported(reported)) = step.events.get(1) else {
        panic!("{:?}", step.events);
    };
    assert_eq!(
        reported
            .permission
            .as_ref()
            .and_then(|p| p.value.as_deref()),
        Some(cached)
    );
}

/// A quoted prompt cannot supply an option.
#[test]
fn a_yolo_in_a_prompt_is_not_an_option() {
    let home = home(None);
    let command = "omp --append-system-prompt \"never use --yolo here\"";
    for (chosen, passed) in [(None, "always-ask"), (Some("write"), "write")] {
        let mut given = open();
        given.settings.permission = chosen.map(Into::into);
        let open = recalled(home.path(), command, &[], given);
        assert_eq!(open.settings.permission.as_deref(), Some(passed));
        let step = Drive::ready(open).told(state(FRESH));
        let Some(Event::Reported(reported)) = step.events.get(1) else {
            panic!("{:?}", step.events);
        };
        assert_eq!(
            reported
                .permission
                .as_ref()
                .and_then(|p| p.value.as_deref()),
            Some(passed)
        );
    }
    let command = "omp --approval-mode always-ask-cached \"not --yolo\"";
    assert_eq!(mode_with(home.path(), command, &[]), "always-ask-cached");
}

#[test]
fn an_assignment_joined_to_the_program_hides_no_word() {
    let home = home(Some("tools:\n  approvalMode: yolo\n"));
    for command in [
        "A=1;omp $FLAGS",
        "A=1&omp $FLAGS",
        "A=1|omp $FLAGS",
        "A=1;omp",
    ] {
        assert_eq!(
            mode_with(home.path(), command, &[]),
            "always-ask",
            "{command}"
        );
    }
}
