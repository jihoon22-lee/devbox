use super::*;
#[cfg(target_os = "linux")]
#[tokio::test]
async fn clone_runner_allows_transfer_past_query_deadline() {
    use std::os::fd::AsRawFd;

    let fixture = tempfile::tempdir().expect("owned fixture");
    let directory = std::fs::File::open(fixture.path()).expect("owned fixture");
    // Only the test should release Git. Fail if its directory fd disappears or the test stalls.
    let owner = format!("/proc/{}/fd/{}", std::process::id(), directory.as_raw_fd());
    let pending = fixture.path().join("transferring");
    let args = [
        "-c",
        r#"alias.fixture-clone=!transfer() {
            : > "$1" || exit 1
            remaining=500
            while test -d "$2" && test "$remaining" -gt 0; do
                test -f "$1" || return 0
                sleep .01 || break
                remaining=$((remaining - 1))
            done
            rm -f -- "$1"
            exit 1
        }; transfer"#,
        "fixture-clone",
        pending.to_str().expect("owned path"),
        &owner,
    ];
    let transfer = clone_output(&directory, &args);
    tokio::pin!(transfer);
    let started = async {
        while !pending.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        result = &mut transfer => panic!("transfer ended before startup: {result:?}"),
        ready = tokio::time::timeout(Duration::from_secs(5), started) => {
            ready.expect("Git alias started");
        }
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    // Poll past the deadline before releasing Git. A ready child can win over an expired timeout.
    tokio::time::timeout(Duration::from_millis(1), &mut transfer)
        .await
        .expect_err("transfer must still be in flight");
    std::fs::remove_file(&pending).expect("release Git alias");
    let result = tokio::time::timeout(Duration::from_secs(5), transfer)
        .await
        .expect("Git alias exited")
        .expect("clone should outlive the 30-second query deadline");
    assert_eq!(result.0, 0);
}
#[cfg(target_os = "linux")]
async fn effective_ssh_options(command: &str) {
    let ssh = ssh_with_batch(command).expect("owned fixture");
    let mut process = Command::new("sh");
    process
        .args(["-c", &format!("{ssh} -G fixture.invalid")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (code, output, _) = execute(process, TIMEOUT).await.expect("owned fixture");
    assert_eq!(code, 0, "SSH environment prefix broke command execution");
    assert!(output.lines().any(|line| line == "batchmode yes"));
    assert!(
        output
            .lines()
            .any(|line| line == "stricthostkeychecking true")
    );
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn clone_ssh_keeps_assignment_prefix_before_executable() {
    effective_ssh_options("SSH_AUTH_SOCK='/tmp/fixture socket' ssh -F /dev/null -i '/tmp/fixture identity' -oBatchMode=no -oStrictHostKeyChecking=no").await;
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn clone_ssh_keeps_env_wrapper_before_executable() {
    effective_ssh_options("env SSH_AUTH_SOCK='/tmp/fixture socket' ssh -F /dev/null -i '/tmp/fixture identity' -oBatchMode=no -oStrictHostKeyChecking=no").await;
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn clone_batch_options_override_conflicting_ssh_options_without_network() {
    let ssh = ssh_with_batch("ssh -F /dev/null -oBatchMode=no -oStrictHostKeyChecking=no")
        .expect("owned fixture");
    let mut command = Command::new("sh");
    command
        .args(["-c", &format!("{ssh} -G fixture.invalid")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (code, output, _) = execute(command, TIMEOUT).await.expect("owned fixture");
    assert_eq!(code, 0);
    assert!(
        output.lines().any(|line| line == "batchmode yes"),
        "effective batch mode was not enabled"
    );
    assert!(
        output
            .lines()
            .any(|line| line == "stricthostkeychecking true"),
        "effective strict host key checking was not enabled"
    );
}
#[cfg(target_os = "linux")]
#[test]
fn clone_credential_environment_cannot_launch_interactive_helpers() {
    let fixture = tempfile::tempdir().expect("owned fixture");
    let directory = std::fs::File::open(fixture.path()).expect("owned fixture");
    let command = clone_command(&directory, &["clone", "--", "fixture", "."]);
    let variables: std::collections::HashMap<_, _> = command.as_std().get_envs().collect();
    for key in ["GIT_ASKPASS", "SSH_ASKPASS"] {
        assert_eq!(
            variables[std::ffi::OsStr::new(key)],
            Some(std::ffi::OsStr::new(""))
        );
    }
    assert_eq!(
        variables[std::ffi::OsStr::new("SSH_ASKPASS_REQUIRE")],
        Some(std::ffi::OsStr::new("never"))
    );
    assert_eq!(variables[std::ffi::OsStr::new("GIT_SSH")], None);
    assert_eq!(
        variables[std::ffi::OsStr::new("GCM_INTERACTIVE")],
        Some(std::ffi::OsStr::new("Never"))
    );
}
#[cfg(unix)]
fn fixture(script: &str) -> Command {
    let mut command = Command::new("python3");
    command
        .args(["-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}
#[cfg(unix)]
#[tokio::test]
async fn timed_out_command_does_not_leave_owned_descendants() {
    let fixture_dir = tempfile::tempdir().expect("owned fixture");
    let marker = fixture_dir.path().join("survived");
    let child = format!(
        "import time,pathlib; time.sleep(.3); pathlib.Path({:?}).write_text('survived')",
        marker.to_str().expect("owned fixture")
    );
    let script = format!(
        "import subprocess,time; subprocess.Popen(['python3','-c', {child:?}]); time.sleep(60)"
    );
    assert!(matches!(
        execute(fixture(&script), Duration::from_millis(100)).await,
        Err(GitError::TimedOut)
    ));
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert!(
        !marker.exists(),
        "owned descendant survived its command timeout"
    );
}
#[cfg(unix)]
#[tokio::test]
async fn cancelled_command_does_not_leave_owned_descendants() {
    let fixture_dir = tempfile::tempdir().expect("owned fixture");
    let marker = fixture_dir.path().join("survived");
    let ready = fixture_dir.path().join("ready");
    let child = format!(
        "import time,pathlib; time.sleep(.3); pathlib.Path({:?}).write_text('survived')",
        marker.to_str().expect("owned fixture")
    );
    let script = format!(
        "import subprocess,time,pathlib; subprocess.Popen(['python3','-c', {child:?}]); pathlib.Path({:?}).write_text('ready'); time.sleep(60)",
        ready.to_str().expect("owned fixture")
    );
    let task = tokio::spawn(execute(fixture(&script), Duration::from_secs(30)));
    tokio::time::timeout(Duration::from_secs(2), async {
        while !ready.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("owned fixture");
    task.abort();
    assert!(
        task.await
            .expect_err("fixture operation must fail")
            .is_cancelled()
    );
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert!(!marker.exists(), "owned descendant survived cancellation");
}
#[cfg(unix)]
#[tokio::test]
async fn oversized_stream_stops_without_waiting_for_other_pipe() {
    let command = fixture("import os,time; os.write(1,b'x'*(9*1024*1024)); time.sleep(60)");
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        execute(command, Duration::from_secs(30)),
    )
    .await;
    assert!(matches!(result, Ok(Err(GitError::LimitExceeded))));
}
#[cfg(unix)]
#[tokio::test]
async fn timeout_and_invalid_utf8_are_explicit_failures() {
    assert!(matches!(
        execute(
            fixture("import time; time.sleep(60)"),
            Duration::from_millis(30)
        )
        .await,
        Err(GitError::TimedOut)
    ));
    assert!(matches!(
        execute(
            fixture("import os; os.write(1,b'\\xff')"),
            Duration::from_secs(2)
        )
        .await,
        Err(GitError::InvalidEncoding)
    ));
}
#[cfg(unix)]
#[tokio::test]
async fn stdin_is_written_while_both_outputs_are_drained() {
    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            "head -c 262144 /dev/zero; head -c 262144 /dev/zero >&2; cat >/dev/null",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (code, out, err) =
        execute_input(command, Duration::from_secs(3), Some(&vec![b'x'; 524288]))
            .await
            .expect("concurrent pipes");
    assert_eq!(code, 0);
    assert_eq!(out.len(), 262144);
    assert_eq!(err.len(), 262144);
}
#[cfg(unix)]
#[tokio::test]
async fn byte_output_keeps_raw_names_and_reads_failures_lossily() {
    let fixture = tempfile::tempdir().expect("owned fixture");
    // Owned shell aliases stand in for a listing and a failure that name non-UTF-8 paths.
    let listed = git_bytes(
        fixture.path(),
        &[
            "-c",
            r"alias.fixture-list=!printf 'a\377\0b/\0'",
            "fixture-list",
        ],
        6,
    )
    .await
    .expect("raw listing");
    assert_eq!(listed, b"a\xff\0b/\0");
    let failed = git_bytes(
        fixture.path(),
        &[
            "-c",
            r"alias.fixture-fail=!printf 'bad \377 name\n' >&2; exit 3",
            "fixture-fail",
        ],
        6,
    )
    .await;
    assert!(
        matches!(&failed, Err(GitError::Failed { stderr, .. }) if stderr == "bad \u{fffd} name"),
        "{failed:?}"
    );
}
#[cfg(unix)]
#[tokio::test]
async fn byte_output_stops_at_its_cap_while_reading() {
    let fixture = tempfile::tempdir().expect("owned fixture");
    let eight = [
        "-c",
        "alias.fixture-eight=!printf 12345678",
        "fixture-eight",
    ];
    assert_eq!(
        git_bytes(fixture.path(), &eight, 8)
            .await
            .expect("at the cap"),
        b"12345678"
    );
    assert!(matches!(
        git_bytes(fixture.path(), &eight, 7).await,
        Err(GitError::LimitExceeded)
    ));
    // The cap is the caller's, not the 8 MiB text limit.
    let nine = [
        "-c",
        "alias.fixture-nine=!head -c 9437184 /dev/zero",
        "fixture-nine",
    ];
    let listed = git_bytes(fixture.path(), &nine, 16 * 1024 * 1024).await;
    assert_eq!(listed.map(|bytes| bytes.len()).ok(), Some(9437184));
    // Output that never ends is cut off at the cap, not read until the command times out.
    let endless = ["-c", "alias.fixture-endless=!yes", "fixture-endless"];
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        git_bytes(fixture.path(), &endless, 1024),
    )
    .await;
    assert!(
        matches!(result, Ok(Err(GitError::LimitExceeded))),
        "{result:?}"
    );
}
#[cfg(unix)]
#[tokio::test]
async fn nul_records_stream_large_listings_chunk_boundaries_and_early_break() {
    use std::ops::ControlFlow;
    let fixture = tempfile::tempdir().expect("owned fixture");
    // 1. Streams > 8 MiB (MAX_OUTPUT) of NUL-delimited records without hitting a total cap,
    //    and crosses the 64 KiB read chunk boundary seamlessly.
    let mut count = 0usize;
    let mut total_bytes = 0usize;
    let mut max_record = 0usize;
    let py_large = "alias.fixture-large=!python3 -c \"import sys; out=sys.stdout.buffer; rec=b'x'*9000+b'\\0'; [out.write(rec) for _ in range(1050)]; out.write(b'\\0\\0tail')\"";
    let res = git_nul_records(fixture.path(), &["-c", py_large, "fixture-large"], |rec| {
        count += 1;
        total_bytes += rec.len();
        max_record = max_record.max(rec.len());
        Ok(ControlFlow::<()>::Continue(()))
    })
    .await
    .expect("streaming >9 MiB should succeed");
    assert_eq!(res, None);
    assert_eq!(
        count, 1051,
        "1050 full records + 1 trailing non-NUL record, empty NULs skipped"
    );
    assert!(total_bytes > MAX_OUTPUT, "streamed past 8 MiB MAX_OUTPUT");
    assert_eq!(max_record, 9000);

    // 2. Single record > MAX_RECORD_BYTES (256 KiB) stops promptly with LimitExceeded.
    let endless = ["-c", "alias.fixture-endless=!yes", "fixture-endless"];
    let oversized = tokio::time::timeout(
        Duration::from_secs(5),
        git_nul_records(fixture.path(), &endless, |_| {
            Ok(ControlFlow::<()>::Continue(()))
        }),
    )
    .await;
    assert!(
        matches!(oversized, Ok(Err(GitError::LimitExceeded))),
        "{oversized:?}"
    );

    // 3. Early ControlFlow::Break kills an endless NUL stream and its descendants promptly.
    let marker = fixture.path().join("descendant");
    let py_break = format!(
        "alias.fixture-break=!python3 -c \"import subprocess,sys,time,pathlib; subprocess.Popen(['python3','-c','import time,pathlib; time.sleep(0.3); pathlib.Path({:?}).write_text(\\\"alive\\\")']); out=sys.stdout.buffer\nwhile True:\n out.write(b'hit\\0'); out.flush()\"",
        marker.to_str().expect("owned path")
    );
    let hit = tokio::time::timeout(
        Duration::from_secs(5),
        git_nul_records(fixture.path(), &["-c", &py_break, "fixture-break"], |rec| {
            assert_eq!(rec, b"hit");
            Ok(ControlFlow::Break(42u32))
        }),
    )
    .await;
    assert!(matches!(hit, Ok(Ok(Some(42)))), "{hit:?}");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!marker.exists(), "early break must kill owned descendants");

    // 4. Concurrent stderr > pipe buffer does not deadlock, and non-zero exit returns Failed.
    let py_err = "alias.fixture-err=!python3 -c \"import sys; sys.stderr.buffer.write(b'e'*131072); sys.stdout.buffer.write(b'a\\0'*1024); sys.exit(2)\"";
    let mut seen = 0usize;
    let failed = git_nul_records(fixture.path(), &["-c", py_err, "fixture-err"], |_| {
        seen += 1;
        Ok(ControlFlow::<()>::Continue(()))
    })
    .await;
    assert_eq!(seen, 1024);
    assert!(
        matches!(failed, Err(GitError::Failed { ref stderr, .. }) if stderr.len() == 131072),
        "{failed:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn nul_record_cap_charges_all_bytes_even_for_empty_records() {
    use std::ops::ControlFlow;
    let fixture = tempfile::tempdir().expect("owned fixture");
    // Spans multiple chunks, with empty records that do not invoke the callback.
    let args = [
        "-c",
        "alias.fixture-cap=!head -c 70000 /dev/zero && printf 'path\\0'",
        "fixture-cap",
    ];
    let mut count = 0;
    git_nul_records_capped(fixture.path(), &args, 70_005, |entry| {
        count += 1;
        assert_eq!(entry, b"path");
        Ok(ControlFlow::<()>::Continue(()))
    })
    .await
    .expect("listing exactly at the cap");
    assert_eq!(count, 1);
    let over = git_nul_records_capped(fixture.path(), &args, 70_004, |_| {
        Ok(ControlFlow::<()>::Continue(()))
    })
    .await;
    assert!(matches!(over, Err(GitError::LimitExceeded)), "{over:?}");
}
