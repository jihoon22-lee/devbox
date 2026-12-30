use super::*;
use crate::core::process::ShellError;
use std::time::Duration;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

async fn publish(
    home: &std::path::Path,
    bytes: &[u8],
    sha: &str,
) -> Result<std::process::Output, ShellError> {
    publish_with_data(home, None, bytes, sha).await
}
async fn publish_with_data(
    home: &std::path::Path,
    data: Option<&std::path::Path>,
    bytes: &[u8],
    sha: &str,
) -> Result<std::process::Output, ShellError> {
    let mut cmd = Command::new("sh");
    cmd.current_dir(home)
        .env("HOME", home)
        .env_remove("XDG_DATA_HOME");
    if let Some(data) = data {
        cmd.env("XDG_DATA_HOME", data);
    }
    cmd.args(["-c", &install_script_for(AppChannel::Prod), "sh", sha]);
    super::super::process::run(
        cmd,
        bytes.to_vec(),
        Duration::from_secs(3),
        CancellationToken::new(),
    )
    .await
}
#[test]
fn only_a_retry_or_a_redeploy_forces_the_daemon_restart() {
    for (trigger, restarts) in [
        (SetupTrigger::Launch, false),
        (SetupTrigger::Retry, true),
        (SetupTrigger::Redeploy, true),
        (SetupTrigger::DistroChoice, false),
    ] {
        assert_eq!(trigger.forces_restart(), restarts, "{trigger:?}");
        let expected: &[&str] = if restarts {
            &["setup", "--json", "--restart"]
        } else {
            &["setup", "--json"]
        };
        assert_eq!(setup_args(trigger), expected, "{trigger:?}");
    }
}
#[test]
fn each_setup_call_site_passes_its_trigger() {
    // Both call sites are Windows-only code: the MSVC check compiles them, and this pins
    // them. Whitespace is dropped so that formatting cannot hide or fake a match.
    let flat = |source: &str| source.split_whitespace().collect::<String>();
    let deploy = flat(include_str!("../platform/deploy.rs"));
    let redeploy = &deploy[deploy.find("pubasyncfnredeploy_wsl").expect("redeploy_wsl")..];
    assert!(redeploy.contains("apply(&distro,INSTANCE,binary,SetupTrigger::Redeploy,"));
    assert!(deploy.contains("||setup(distro,instance,trigger,cancel)"));
    assert!(deploy.contains(".args(setup_args(trigger))"));
    // The supervisor passes on what the supervision loop chose, and never names a trigger.
    let connection = flat(include_str!("../platform/connection.rs"));
    let supervisor = flat(include_str!("../platform/supervisor.rs"));
    assert!(connection.contains("supervisor::run(&app,&conn,generation,forced,trigger,cancel)"));
    assert!(supervisor.contains("deploy::launch(app,&distro,INSTANCE,trigger,"));
    assert!(supervisor.contains("trigger,std::mem::take(&mutfirst_probe),cancel.clone(),"));
    let launch = &deploy[deploy.find("pubasyncfnlaunch(").expect("launch")..];
    let launch = launch.split("pubasyncfninstall(").next().unwrap();
    assert_eq!(launch.matches("wsl::command(distro)").count(), 1);
    assert!(launch.contains("maintenance_wait(cancel.clone())"));
    assert!(launch.contains("startup_script()"));
    assert!(launch.contains("bundled_binary(app)"));
    assert!(launch.contains(".args(setup_args(trigger)).args(STARTUP_DOCTOR_ARGS)"));
    assert!(launch.contains("startup::run("));
    assert!(launch.contains("startup::run(cmd,trigger,first_probe,cancel.clone(),"));
    assert!(!supervisor.contains("wsl::systemd("));
    assert!(!supervisor.contains("deploy::apply("));
    for source in [&connection, &supervisor] {
        assert!(!source.contains("SetupTrigger::"));
    }
}
#[test]
fn handoff_guard_keeps_gate_retry_available_during_the_read_only_probe() {
    // gate_retry uses try_lock. Do not hold the maintenance lock while the
    // automatic reconnect still lets the user choose another distro.
    let deploy = include_str!("../platform/deploy.rs")
        .split_whitespace()
        .collect::<String>();
    let launch = deploy.split_once("pubasyncfnlaunch(").unwrap().1;
    let launch = launch.split_once("pubasyncfninstall(").unwrap().0;
    let probe = launch.find("startup::run(").unwrap();
    let lock = launch.find("maintenance_wait(cancel.clone())").unwrap();
    let binary = launch.find("bundled_binary(app)").unwrap();
    assert!(
        probe < lock && lock < binary,
        "wait for the lock in the post-probe callback"
    );
}

#[test]
fn the_app_start_doctor_only_runs_checks_that_can_fail() {
    // Only failed rows are displayed by the app after setup.
    assert_eq!(STARTUP_DOCTOR_ARGS, ["doctor", "--json", "--launch-check"]);
    let deploy = include_str!("../platform/deploy.rs")
        .split_whitespace()
        .collect::<String>();
    assert!(deploy.contains(".args(STARTUP_DOCTOR_ARGS);"));
    assert!(!deploy.contains("\"doctor\""));
}
#[test]
fn a_failed_redeploy_keeps_the_fixed_message_and_the_failed_step() {
    let step = "서비스 다시 시작 실패: command failed: systemctl";
    let error = redeploy_failed(ShellError::Invalid(step.into()));
    assert_eq!(error.message, "WSL 다시 설정을 완료하지 못했습니다");
    assert_eq!(error.detail.as_deref(), Some(step));
    // redeploy_wsl is Windows-only code: the MSVC check compiles it, and this pins it.
    let deploy = include_str!("../platform/deploy.rs")
        .split_whitespace()
        .collect::<String>();
    assert!(deploy.contains(".await.map_err(redeploy_failed)"));
}
#[tokio::test]
async fn redeploy_uses_the_first_launch_deploy_plan() {
    let steps = std::sync::Mutex::new(Vec::new());
    apply_deployment(
        || async {
            steps.lock().unwrap().push("install");
            Ok::<_, ()>(())
        },
        || async {
            steps.lock().unwrap().push("setup");
            Ok(())
        },
    )
    .await
    .unwrap();
    assert_eq!(*steps.lock().unwrap(), ["install", "setup"]);
    steps.lock().unwrap().clear();
    assert!(
        apply_deployment(
            || async {
                steps.lock().unwrap().push("install");
                Err::<(), _>(())
            },
            || async {
                steps.lock().unwrap().push("setup");
                Ok(())
            }
        )
        .await
        .is_err()
    );
    assert_eq!(*steps.lock().unwrap(), ["install"]);
}
#[tokio::test]
async fn channel_install_and_exec_preserve_other_channel_bytes_and_mtimes() {
    let fixture = tempfile::tempdir().unwrap();
    let data = fixture.path().join("custom data");
    let mut before = Vec::new();
    for channel in [AppChannel::Prod, AppChannel::Accept, AppChannel::Dev] {
        let binary = format!(
            "#!/bin/sh\nprintf '%s\\n' '{}' \"$0\" \"$@\"\n",
            channel.config().instance
        );
        let mut command = Command::new("sh");
        command
            .env("HOME", fixture.path())
            .env("XDG_DATA_HOME", &data)
            .args([
                "-c",
                &install_script_for(channel),
                "sh",
                &digest(binary.as_bytes()),
            ]);
        super::super::process::run(
            command,
            binary.as_bytes().to_vec(),
            Duration::from_secs(3),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        for (path, bytes, modified) in &before {
            assert_eq!(std::fs::read(path).unwrap(), *bytes);
            assert_eq!(
                std::fs::metadata(path).unwrap().modified().unwrap(),
                *modified
            );
        }
        let path = data.join(channel.config().storage_name).join("bin/devbox");
        before.push((
            path.clone(),
            std::fs::read(&path).unwrap(),
            std::fs::metadata(&path).unwrap().modified().unwrap(),
        ));
        for action in ["setup", "doctor", "bridge", "hook"] {
            let mut command = Command::new("sh");
            command
                .env("HOME", fixture.path())
                .env("XDG_DATA_HOME", &data)
                .args(["-c", &exec_script_for(channel), "sh", action]);
            let output = super::super::process::run(
                command,
                vec![],
                Duration::from_secs(3),
                CancellationToken::new(),
            )
            .await
            .unwrap();
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                format!(
                    "{}\n{}\n{action}\n",
                    channel.config().instance,
                    path.display()
                )
            );
        }
    }
    assert!(install_script().contains(CHANNEL.config().storage_name));
    assert!(exec_script().contains(CHANNEL.config().storage_name));
}
#[tokio::test]
async fn absolute_xdg_publishes_in_custom_data_root_and_preserves_instance_data() {
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    let data = fixture.path().join("custom data/nested");
    std::fs::create_dir_all(&home).unwrap();
    let instance = data.join("devbox/prod");
    std::fs::create_dir_all(&instance).unwrap();
    std::fs::write(instance.join("owned-fixture"), "keep").unwrap();
    let bytes = b"custom xdg executable";
    publish_with_data(&home, Some(&data), bytes, &digest(bytes))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(data.join("devbox/bin/devbox")).unwrap(),
        bytes
    );
    assert!(!home.join(".local").exists());
    assert_eq!(
        std::fs::read(instance.join("owned-fixture")).unwrap(),
        b"keep"
    );
}
#[tokio::test]
async fn relative_xdg_falls_back_to_home_and_custom_symlink_ancestors_are_rejected() {
    let fixture = tempfile::tempdir().unwrap();
    let bytes = b"relative xdg executable";
    publish_with_data(
        fixture.path(),
        Some(std::path::Path::new("relative/data")),
        bytes,
        &digest(bytes),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(fixture.path().join(".local/share/devbox/bin/devbox")).unwrap(),
        bytes
    );
    let other = tempfile::tempdir().unwrap();
    let linked = fixture.path().join("linked-data");
    std::os::unix::fs::symlink(other.path(), &linked).unwrap();
    assert!(
        publish_with_data(
            fixture.path(),
            Some(&linked.join("nested")),
            bytes,
            &digest(bytes)
        )
        .await
        .is_err()
    );
    assert!(std::fs::read_dir(other.path()).unwrap().next().is_none());
}
#[tokio::test]
async fn setup_doctor_and_bridge_execute_the_published_xdg_binary() {
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    let custom = fixture.path().join("custom data");
    std::fs::create_dir_all(&home).unwrap();
    let binary = b"#!/bin/sh\nprintf '%s\\n' \"$0\" \"$@\"\n";
    for data in [
        Some(custom.as_path()),
        Some(std::path::Path::new("relative/data")),
        None,
    ] {
        publish_with_data(&home, data, binary, &digest(binary))
            .await
            .unwrap();
        let root = data
            .filter(|path| path.is_absolute())
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local/share"));
        for args in [&["setup", "--json"][..], &["doctor", "--json"], &["bridge"]] {
            let mut cmd = Command::new("sh");
            cmd.current_dir(&home)
                .env("HOME", &home)
                .env_remove("XDG_DATA_HOME");
            if let Some(data) = data {
                cmd.env("XDG_DATA_HOME", data);
            }
            cmd.args(["-c", &exec_script_for(AppChannel::Prod), "sh"])
                .args(args);
            let output = super::super::process::run(
                cmd,
                vec![],
                Duration::from_secs(3),
                CancellationToken::new(),
            )
            .await
            .unwrap();
            let expected = format!(
                "{}\n{}\n",
                root.join("devbox/bin/devbox").display(),
                args.join("\n")
            );
            assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
        }
    }
}
#[tokio::test]
async fn nonabsolute_home_is_rejected_before_writing() {
    let fixture = tempfile::tempdir().unwrap();
    let bytes = b"invalid home";
    let mut cmd = Command::new("sh");
    cmd.current_dir(fixture.path())
        .env("HOME", "relative-home")
        .env_remove("XDG_DATA_HOME")
        .args([
            "-c",
            &install_script_for(AppChannel::Prod),
            "sh",
            &digest(bytes),
        ]);
    assert!(
        super::super::process::run(
            cmd,
            bytes.to_vec(),
            Duration::from_secs(3),
            CancellationToken::new()
        )
        .await
        .is_err()
    );
    assert!(std::fs::read_dir(fixture.path()).unwrap().next().is_none());
}
#[tokio::test]
async fn verifies_digest_and_atomically_replaces_only_owned_link() {
    let dir = tempfile::tempdir().unwrap();
    let a = b"first executable";
    let b = b"same version new bytes";
    publish(dir.path(), a, &digest(a)).await.unwrap();
    publish(dir.path(), b, &digest(b)).await.unwrap();
    let bin = dir.path().join(".local/share/devbox/bin");
    assert_eq!(std::fs::read(bin.join("devbox")).unwrap(), b);
    assert!(
        publish(dir.path(), a, &digest(b"never installed"))
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(bin.join("devbox")).unwrap(), b);
    assert!(std::fs::read_dir(&bin).unwrap().all(|p| {
        !p.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".install-")
    }));
}
#[tokio::test]
async fn refuses_foreign_bin_directory_and_symlink_parent() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join(".local/share/devbox/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("devbox"), "foreign").unwrap();
    assert!(publish(dir.path(), b"new", &digest(b"new")).await.is_err());
    assert_eq!(std::fs::read(bin.join("devbox")).unwrap(), b"foreign");
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), dir.path().join("bad")).unwrap();
    assert!(
        publish(&dir.path().join("bad"), b"new", &digest(b"new"))
            .await
            .is_err()
    );
}
#[tokio::test]
async fn setup_and_doctor_script_splits_setup_vs_doctor_failures() {
    let fixture = tempfile::tempdir().unwrap();
    let script = setup_and_doctor_script_for(AppChannel::Prod);
    let binary = concat!(
        "#!/bin/sh\n",
        "if [ \"$1\" = setup ]; then\n",
        "  if [ -n \"${FAIL_SETUP-}\" ]; then\n",
        "    printf '{\"steps\":[{\"id\":\"restart\",\"ok\":false,\"message\":\"systemctl failed\"}]}\\n'\n",
        "    exit 1\n",
        "  fi\n",
        "  printf '{\"steps\":[{\"id\":\"env\",\"ok\":true,\"message\":\"\"}]}\\n'\n",
        "  exit 0\n",
        "fi\n",
        "if [ -n \"${FAIL_DOCTOR-}\" ]; then\n",
        "  printf '{\"checks\":[{\"id\":\"git\",\"status\":\"fail\",\"message\":\"git missing\",\"fix\":\"install git\"}]}\\n'\n",
        "  exit 1\n",
        "fi\n",
        "printf '{\"checks\":[]}\\n'\n",
    );
    publish(
        fixture.path(),
        binary.as_bytes(),
        &digest(binary.as_bytes()),
    )
    .await
    .unwrap();
    let run_combined = |trigger: SetupTrigger, fail_setup: bool, fail_doctor: bool| {
        let mut cmd = Command::new("sh");
        cmd.current_dir(fixture.path())
            .env("HOME", fixture.path())
            .env_remove("XDG_DATA_HOME");
        if fail_setup {
            cmd.env("FAIL_SETUP", "1");
        }
        if fail_doctor {
            cmd.env("FAIL_DOCTOR", "1");
        }
        let sargs = setup_args(trigger);
        cmd.args(["-c", &script, "sh", &sargs.len().to_string()])
            .args(sargs)
            .args(STARTUP_DOCTOR_ARGS);
        super::super::process::run(
            cmd,
            vec![],
            Duration::from_secs(3),
            CancellationToken::new(),
        )
    };
    run_combined(SetupTrigger::Launch, false, false)
        .await
        .unwrap();
    run_combined(SetupTrigger::Redeploy, false, false)
        .await
        .unwrap();
    let setup_err = run_combined(SetupTrigger::Launch, true, false)
        .await
        .unwrap_err();
    let (err, kind) = split_setup_doctor_error(setup_err);
    assert!(matches!(kind, crate::core::diagnostics::ReportKind::Setup));
    let described = crate::core::diagnostics::describe(err, kind).to_string();
    assert!(described.contains("systemctl failed"), "{described}");
    let doctor_err = run_combined(SetupTrigger::Redeploy, false, true)
        .await
        .unwrap_err();
    let (err, kind) = split_setup_doctor_error(doctor_err);
    assert!(matches!(kind, crate::core::diagnostics::ReportKind::Doctor));
    let described = crate::core::diagnostics::describe(err, kind).to_string();
    assert!(described.contains("git missing"), "{described}");
    assert!(!described.contains("steps"), "{described}");
}

#[tokio::test]
async fn offer_lazy_loads_bytes_only_when_script_requests_send() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let mut kept_cmd = Command::new("sh");
    kept_cmd.args(["-c", "printf 'kept\\n'"]);
    let kept_calls = calls.clone();
    let transfer = offer_lazy(
        kept_cmd,
        Duration::from_secs(3),
        CancellationToken::new(),
        move || async move {
            kept_calls.fetch_add(1, Ordering::SeqCst);
            Ok(b"never-loaded".to_vec())
        },
    )
    .await
    .unwrap();
    assert_eq!(transfer, Transfer::Kept);
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    let mut send_cmd = Command::new("sh");
    send_cmd.args(["-c", "printf 'send\\n'; [ \"$(cat | wc -c)\" = 7 ]"]);
    let send_calls = calls.clone();
    let transfer = offer_lazy(
        send_cmd,
        Duration::from_secs(3),
        CancellationToken::new(),
        move || async move {
            send_calls.fetch_add(1, Ordering::SeqCst);
            Ok(b"payload".to_vec())
        },
    )
    .await
    .unwrap();
    assert_eq!(transfer, Transfer::Sent);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let mut err_cmd = Command::new("sh");
    err_cmd.args(["-c", "printf 'send\\n'; cat >/dev/null"]);
    let err = offer_lazy(
        err_cmd,
        Duration::from_secs(3),
        CancellationToken::new(),
        || async { Err(ShellError::Invalid("loader failed".into())) },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("loader failed"), "{err}");
}
#[test]
fn read_bundled_digest_uses_sidecar_and_rejects_malformed() {
    let dir = tempfile::tempdir().unwrap();
    let bin = b"bundled-linux-binary";
    std::fs::write(dir.path().join("devbox-linux"), bin).unwrap();
    assert_eq!(read_bundled_digest(dir.path()).unwrap(), None);
    let expected = digest(bin);
    std::fs::write(
        dir.path().join("devbox-linux.sha256"),
        format!("{expected}\n"),
    )
    .unwrap();
    let (sha, size) = read_bundled_digest(dir.path()).unwrap().unwrap();
    assert_eq!((sha.as_str(), size), (expected.as_str(), bin.len() as u64));
    let bundled = BundledBinary {
        path: dir.path().join("devbox-linux"),
        sha,
        size,
        bytes: None,
    };
    assert_eq!(bundled.size, bin.len() as u64);
    assert!(bundled.bytes.is_none());
    assert!(bundled.path.is_file());
    assert!(!bundled.sha.is_empty());
    assert!(setup_and_doctor_script().contains(CHANNEL.config().storage_name));
    assert_eq!(SYSTEMD_OFF_EXIT, 67);
    assert!(SYSTEMD_SCRIPT.contains("/proc/1/comm"));
    std::fs::write(dir.path().join("devbox-linux.sha256"), "BAD!\n").unwrap();
    assert!(read_bundled_digest(dir.path()).is_err());
}
