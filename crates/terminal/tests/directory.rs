mod support;
use devbox_core::sh_quote;
use devbox_protocol::Fail;
use devbox_terminal::{
    CreateSession, ListSessions, SessionDirectory, SessionKind, TerminalError, TerminalSession,
};
use std::path::{Path, PathBuf};
use support::{Harness, bounded};

const CHILD: &str = "DEVBOX_TEST_WITHOUT_LOCALE";
const PATH_CHILD: &str = "DEVBOX_TEST_RELATIVE_PATH";
/// Korean, a space, `$`, both quotes and the `;` tmux reads as a command separator.
const SPECIAL: &str = "한 글 $HOME 'q' \"d\";";
/// Hermetic: no user startup files, and no history written on exit.
const SHELL: &str = "env HISTFILE=/dev/null bash --norc --noprofile";

async fn shell(h: &Harness, cwd: &Path) -> TerminalSession {
    bounded(h.terminal.create(CreateSession {
        project_id: None,
        cwd: Some(cwd.display().to_string()),
        title: None,
        command: Some(SHELL.into()),
        attach_zellij: None,
    }))
    .await
    .expect("fixture shell")
}
async fn listed(h: &Harness, id: &str) -> TerminalSession {
    bounded(h.terminal.list(ListSessions {
        project_id: None,
        after_id: None,
    }))
    .await
    .expect("list")
    .items
    .into_iter()
    .find(|session| session.id == id)
    .expect("listed session")
}
fn folder(h: &Harness, name: &str) -> PathBuf {
    let path = h.home.path().join(name);
    std::fs::create_dir_all(&path).expect("fixture folder");
    path.canonicalize().expect("canonical fixture folder")
}

async fn directory(h: &Harness, id: &str) -> Result<String, Fail<TerminalError>> {
    bounded(
        h.terminal
            .current_directory(SessionDirectory { id: id.into() }),
    )
    .await
    .map(|current| current.path)
}
async fn run(h: &Harness, id: &str, line: &str) {
    bounded(h.terminal.tmux().paste(id, line, true))
        .await
        .expect("type into the fixture shell");
}
fn cd(path: &Path) -> String {
    format!("cd -- {}", sh_quote(path.to_str().expect("fixture path")))
}
/// The shell acts on typed lines on its own time.
async fn reaches(h: &Harness, id: &str, expected: &Path) {
    let expected = expected.to_str().expect("fixture path");
    bounded(async {
        while directory(h, id).await.expect("live directory") != expected {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
}
/// Waits until the pane runs its program: until then tmux reports the server's folder.
async fn started(h: &Harness, id: &str) {
    bounded(async {
        while listed(h, id).await.command == "tmux" {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
}
fn assert_not_found(result: Result<String, Fail<TerminalError>>, id: &str) {
    assert!(
        matches!(&result, Err(Fail::Domain(TerminalError::NotFound { id: missing })) if missing == id),
        "{result:?}"
    );
}

#[tokio::test]
async fn follows_cd_through_links_and_special_names() {
    let h = Harness::new();
    let special = folder(&h, SPECIAL);
    let session = shell(&h, &special).await;
    reaches(&h, &session.id, &special).await;
    let plain = folder(&h, "plain");
    run(&h, &session.id, &cd(&plain)).await;
    reaches(&h, &session.id, &plain).await;
    let link = h.home.path().join("link");
    std::os::unix::fs::symlink(&special, &link).expect("fixture link");
    run(&h, &session.id, &cd(&link)).await;
    reaches(&h, &session.id, &special).await;
    assert_eq!(
        listed(&h, &session.id).await.current_path.as_deref(),
        special.to_str()
    );
}

#[tokio::test]
async fn ignores_a_printed_osc7() {
    let h = Harness::new();
    let start = folder(&h, "start");
    let claimed = folder(&h, "claimed");
    let after = folder(&h, "start/after");
    let session = shell(&h, &start).await;
    // The relative `cd` shows that the line ran, and lands elsewhere if the claim were true.
    let line = format!(
        "printf '\\033]7;file://localhost%s\\007' {}; cd after",
        sh_quote(claimed.to_str().expect("fixture path"))
    );
    run(&h, &session.id, &line).await;
    reaches(&h, &session.id, &after).await;
}

#[tokio::test]
async fn a_program_in_front_reports_its_own_folder() {
    let h = Harness::new();
    let start = folder(&h, "start");
    let other = folder(&h, "other");
    let session = shell(&h, &start).await;
    run(
        &h,
        &session.id,
        &format!("({} && exec sleep 30)", cd(&other)),
    )
    .await;
    reaches(&h, &session.id, &other).await;
    assert_eq!(listed(&h, &session.id).await.command, "sleep");
}

#[tokio::test]
async fn a_deleted_folder_is_refused_with_its_last_path() {
    let h = Harness::new();
    let gone = folder(&h, "gone");
    let session = shell(&h, &gone).await;
    reaches(&h, &session.id, &gone).await;
    std::fs::remove_dir(&gone).expect("remove fixture folder");
    let result = directory(&h, &session.id).await;
    assert!(
        matches!(&result, Err(Fail::Domain(TerminalError::CwdInvalid { path })) if Some(path.as_str()) == gone.to_str()),
        "{result:?}"
    );
    assert_eq!(
        listed(&h, &session.id).await.current_path.as_deref(),
        gone.to_str()
    );
    // Linux keeps the mark on the shell's old folder after it is made again.
    std::fs::create_dir(&gone).expect("make the folder again");
    assert_eq!(
        directory(&h, &session.id).await.ok().as_deref(),
        gone.to_str()
    );
    // A folder may really be named like the kernel's mark.
    let named = folder(&h, "kept (deleted)");
    let session = shell(&h, &named).await;
    reaches(&h, &session.id, &named).await;
    assert_eq!(
        listed(&h, &session.id).await.current_path.as_deref(),
        named.to_str()
    );
}

#[tokio::test]
async fn an_ended_or_unknown_session_has_no_directory() {
    let h = Harness::new();
    assert_not_found(directory(&h, "tmissing").await, "tmissing");
    let cwd = folder(&h, "work");
    let ended = shell(&h, &cwd).await;
    let kept = shell(&h, &cwd).await;
    bounded(h.terminal.tmux().kill_session(&ended.id))
        .await
        .expect("end fixture shell");
    assert_not_found(directory(&h, &ended.id).await, &ended.id);
    // A tmux session without a record is not one of ours.
    bounded(h.terminal.tmux().new_session("stranger", &cwd, None, &[]))
        .await
        .expect("unrecorded session");
    assert_not_found(directory(&h, "stranger").await, "stranger");
    bounded(h.terminal.tmux().kill_server()).await;
    assert_not_found(directory(&h, &kept.id).await, &kept.id);
}

#[tokio::test]
async fn a_live_session_without_a_folder_is_not_a_missing_one() {
    let h = Harness::new();
    let cwd = folder(&h, "work");
    let _server = shell(&h, &cwd).await;
    bounded(
        h.terminal
            .tmux()
            .run(&["set", "-g", "remain-on-exit", "on"]),
    )
    .await
    .expect("keep ended panes");
    let session = bounded(h.terminal.create_internal(
        SessionKind::Agent,
        None,
        cwd,
        "ended".into(),
        "true".into(),
        &[],
    ))
    .await
    .expect("short-lived terminal");
    let refused = bounded(async {
        loop {
            match directory(&h, &session.id).await {
                Ok(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                Err(error) => return error,
            }
        }
    })
    .await;
    assert!(
        matches!(&refused, Fail::Domain(TerminalError::CwdInvalid { path }) if path.is_empty()),
        "{refused:?}"
    );
    assert_eq!(listed(&h, &session.id).await.current_path, None);
}

#[tokio::test]
async fn a_folder_with_a_line_break_is_never_listed_cut_short() {
    let h = Harness::new();
    let start = folder(&h, "start");
    let broken = folder(&h, "start/two\nlines");
    let session = shell(&h, &start).await;
    started(&h, &session.id).await;
    run(&h, &session.id, "cd -- \"$(printf 'two\\nlines')\"").await;
    let row = bounded(async {
        loop {
            let row = listed(&h, &session.id).await;
            if row.current_path.as_deref() != start.to_str() {
                return row;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert_eq!(row.current_path, None, "{broken:?}");
    let result = directory(&h, &session.id).await;
    assert!(
        matches!(result, Err(Fail::Domain(TerminalError::CwdInvalid { .. }))),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_folder_that_cannot_be_entered_is_refused_with_its_path() {
    use std::os::unix::fs::PermissionsExt;
    let h = Harness::new();
    let closed = folder(&h, "closed");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o600))
        .expect("close fixture folder");
    let shell = bounded(h.terminal.create(CreateSession {
        project_id: None,
        cwd: Some(closed.display().to_string()),
        title: None,
        command: Some(SHELL.into()),
        attach_zellij: None,
    }))
    .await;
    let agent = bounded(h.terminal.create_internal(
        SessionKind::Agent,
        None,
        closed.clone(),
        "agent".into(),
        SHELL.into(),
        &[],
    ))
    .await;
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700))
        .expect("reopen fixture folder");
    assert!(
        matches!(&shell, Err(Fail::Domain(TerminalError::CwdInvalid { path })) if Some(path.as_str()) == closed.to_str()),
        "{shell:?}"
    );
    assert!(matches!(agent, Err(Fail::Internal(_))), "{agent:?}");
    assert!(
        bounded(h.terminal.tmux().list())
            .await
            .expect("list")
            .is_empty()
    );
}

#[tokio::test]
async fn a_tmux_file_in_the_folder_is_never_run() {
    use std::os::unix::fs::PermissionsExt;
    // PATH is process-wide, so the test runs itself again with an empty entry in front.
    if std::env::var_os(PATH_CHILD).is_none() {
        let mut path = std::ffi::OsString::from(":");
        path.push(std::env::var_os("PATH").expect("PATH"));
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "a_tmux_file_in_the_folder_is_never_run"])
            .env("PATH", path)
            .env(PATH_CHILD, "1")
            .output()
            .expect("rerun with a relative PATH entry");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let h = Harness::new();
    let cwd = folder(&h, "cloned");
    let marker = h.home.path().join("ran");
    let planted = cwd.join("tmux");
    std::fs::write(&planted, format!("#!/bin/sh\n: > '{}'\n", marker.display()))
        .expect("planted file");
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let session = shell(&h, &cwd).await;
    assert!(!marker.exists(), "the folder's own tmux ran");
    reaches(&h, &session.id, &cwd).await;
}

#[tokio::test]
async fn an_agent_terminal_reports_its_folder() {
    let h = Harness::new();
    let cwd = folder(&h, "agent work");
    let session = bounded(h.terminal.create_internal(
        SessionKind::Agent,
        None,
        cwd.clone(),
        "agent".into(),
        SHELL.into(),
        &[],
    ))
    .await
    .expect("agent terminal");
    reaches(&h, &session.id, &cwd).await;
}

#[tokio::test]
async fn list_reports_folders_of_live_sessions_only() {
    let h = Harness::new();
    let cwd = folder(&h, "work");
    let live = shell(&h, &cwd).await;
    let ended = shell(&h, &cwd).await;
    bounded(h.terminal.tmux().kill_session(&ended.id))
        .await
        .expect("end fixture shell");
    assert_eq!(
        listed(&h, &live.id).await.current_path.as_deref(),
        cwd.to_str()
    );
    let row = listed(&h, &ended.id).await;
    assert!(!row.alive);
    let wire = serde_json::to_value(&row).expect("row");
    assert!(wire.get("currentPath").is_none(), "{wire}");
}

#[tokio::test]
async fn sessions_and_paths_survive_a_daemon_without_a_locale() {
    // The environment is process-wide, so the test runs itself again without a locale.
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "sessions_and_paths_survive_a_daemon_without_a_locale",
            ])
            .env_remove("LANG")
            .env_remove("LC_ALL")
            .env_remove("LC_CTYPE")
            .env(CHILD, "1")
            .output()
            .expect("rerun without a locale");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let h = Harness::new();
    let cwd = folder(&h, SPECIAL);
    let session = shell(&h, &cwd).await;
    started(&h, &session.id).await;
    let row = listed(&h, &session.id).await;
    assert!(row.alive, "a session without a locale looks ended: {row:?}");
    assert_eq!(row.current_path.as_deref(), cwd.to_str());
    reaches(&h, &session.id, &cwd).await;
}

/// tmux 3.4 and 3.5 rewrite some of these when they print them.
#[tokio::test]
async fn folder_names_tmux_would_rewrite_are_read_as_they_are() {
    let h = Harness::new();
    let mut wrong = vec![];
    for name in ["a$HOME", "b${x}", r"c\001d", r"e\$HOME", "한 글 $_x"] {
        let cwd = folder(&h, name);
        let session = shell(&h, &cwd).await;
        started(&h, &session.id).await;
        let current = directory(&h, &session.id).await.ok();
        let row = listed(&h, &session.id).await.current_path;
        if current.as_deref() != cwd.to_str() || row.as_deref() != cwd.to_str() {
            wrong.push((name, current, row));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[tokio::test]
async fn a_folder_name_that_is_not_utf8_is_refused_and_hides_no_row() {
    use std::os::unix::ffi::OsStrExt;
    let h = Harness::new();
    let start = folder(&h, "start");
    let plain = folder(&h, "plain");
    std::fs::create_dir(start.join(std::ffi::OsStr::from_bytes(b"bad\xff"))).expect("folder");
    let broken = shell(&h, &start).await;
    let other = shell(&h, &plain).await;
    started(&h, &broken.id).await;
    started(&h, &other.id).await;
    run(&h, &broken.id, "cd -- \"$(printf 'bad\\377')\"").await;
    let row = bounded(async {
        loop {
            let row = listed(&h, &broken.id).await;
            if row.current_path.as_deref() != start.to_str() {
                return row;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(row.alive);
    assert_eq!(row.current_path, None);
    let row = listed(&h, &other.id).await;
    assert!(row.alive);
    assert_eq!(row.current_path.as_deref(), plain.to_str());
    let result = directory(&h, &broken.id).await;
    assert!(
        matches!(result, Err(Fail::Domain(TerminalError::CwdInvalid { .. }))),
        "{result:?}"
    );
}
