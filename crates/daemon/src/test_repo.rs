//! Temporary repositories shared by workspace and workflow tests.
use std::path::Path;

pub(crate) fn git(folder: &Path, args: &[&str]) {
    let command = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", folder.parent().expect("owned home"))
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .expect("git");
    assert!(command.status.success(), "{args:?}");
}
