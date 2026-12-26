//! A user manager of two scripts, for tests of what the daemon asks of the real one.
use std::process::{Command, Stdio};

/// Its folder holds a file per unit: an empty one is active, any other one ended.
pub(crate) const FAKE_MANAGER: &str = "DEVBOX_TEST_FAKE_MANAGER";
/// A command ending in `exit 1` is gone at once; every other one stays active until stopped.
const SYSTEMD_RUN: &str = r#"#!/bin/sh
echo submitted >> "$DEVBOX_TEST_FAKE_MANAGER/submissions"
case "$*" in *"exit 1") ;; *) : > "$DEVBOX_TEST_FAKE_MANAGER/$3" ;; esac
if [ -e "$DEVBOX_TEST_FAKE_MANAGER/signal" ]; then kill -TERM "$$"; fi
if [ -e "$DEVBOX_TEST_FAKE_MANAGER/timeout" ]; then exec sleep 30; fi
"#;
const SYSTEMCTL: &str = r#"#!/bin/sh
for unit; do :; done
at="$DEVBOX_TEST_FAKE_MANAGER/$unit"
echo "$2" >> "$DEVBOX_TEST_FAKE_MANAGER/calls"
case "$2" in
list-units) echo '[]' ;;
stop) rm "$at" ;;
show)
  if [ -e "$DEVBOX_TEST_FAKE_MANAGER/blind" ] || rm "$DEVBOX_TEST_FAKE_MANAGER/miss" 2>/dev/null; then exit 1; fi
  if [ -s "$at" ]; then
    printf 'LoadState=loaded\nActiveState=inactive\nSubState=dead\nResult=success\nNRestarts=0\nMainPID=0\n'
  elif [ -e "$at" ]; then
    printf 'LoadState=loaded\nActiveState=active\nSubState=running\nResult=success\nNRestarts=0\nMainPID=0\nInvocationID=owned\n'
  else
    printf 'LoadState=not-found\nActiveState=inactive\nSubState=dead\n'
  fi ;;
esac
"#;

/// Runs `test` once more in a child that finds a user manager of its own on its PATH: the
/// production start without a unit on this PC. True in that child, which does the work.
pub(crate) fn in_a_fake_manager(module: &str, test: &str) -> bool {
    if std::env::var_os(FAKE_MANAGER).is_some() {
        return true;
    }
    let dir = tempfile::tempdir().expect("owned folder");
    for (name, script) in [("systemd-run", SYSTEMD_RUN), ("systemctl", SYSTEMCTL)] {
        devbox_test_support::write_executable(&dir.path().join(name), script);
    }
    let module = module.split_once("::").expect("crate and module").1;
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env(FAKE_MANAGER, dir.path())
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .stdin(Stdio::null())
        .output()
        .expect("owned child");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
