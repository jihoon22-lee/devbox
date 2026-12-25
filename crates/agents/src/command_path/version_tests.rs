use super::{version, version_token};
use std::{ffi::OsStr, fs, os::unix::fs::PermissionsExt};

/// A tool may load files of the folder it is started in, and `devbox doctor` runs in any.
#[tokio::test]
async fn a_tool_is_asked_for_its_version_outside_every_folder_of_the_user() {
    let folder = tempfile::tempdir().expect("folder");
    let program = folder.path().join("tool");
    fs::write(&program, "#!/bin/sh\n[ \"$PWD\" = / ] && echo 1.2.3\n").expect("script");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    let said = version(&program, OsStr::new("/usr/bin:/bin")).await;
    assert_eq!(said.as_deref(), Some("1.2.3"));
}

#[test]
fn a_version_is_read_wherever_a_tool_puts_it() {
    for (said, version) in [
        ("1.2.3", Some("1.2.3")),
        ("codex-cli 0.180.0\n", Some("0.180.0")),
        ("opencode v1.19.4", Some("1.19.4")),
        ("2.1.357 (Claude Code)", Some("2.1.357")),
        // Behind the name and a slash, as omp says it.
        ("omp/19.8.0", Some("19.8.0")),
        ("omp/19.4.2 linux-x64 node-v24.1.0", Some("19.4.2")),
        ("name/1.2.3", Some("1.2.3")),
        ("my-tool_x.y/v1.10.0-beta.1", Some("1.10.0")),
        // The first one counts, also when it stands behind a slash.
        ("omp/19.8.0 (bun 1.3.1)", Some("19.8.0")),
        // A folder is not a name.
        ("/1.2.3", None),
        ("./1.2.3", None),
        ("/opt/node/24.1.0", None),
        ("node24/1.2.3", None),
        ("omp/", None),
        ("omp/19", None),
        ("omp/x/1.2.3", None),
        ("no version here", None),
    ] {
        assert_eq!(version_token(said).as_deref(), version, "{said}");
    }
}
