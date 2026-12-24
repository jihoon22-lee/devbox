//! Pure argv construction. Callers validate identities, env, cwd and executable before launch.
use crate::{RestartPolicy, RunDef};
use devbox_core::{
    Paths,
    systemd::{path_environment, transient_path, transient_quote},
};
use std::path::Path;

pub fn unit_name(run_id: &str, paths: &Paths) -> String {
    format!("devbox-{}-run-{run_id}.service", paths.instance.as_str())
}
pub fn unit_args(def: &RunDef, run_id: &str, paths: &Paths, slice: Option<&str>) -> Vec<String> {
    unit_args_with_executable(
        def,
        run_id,
        paths,
        slice,
        &std::env::current_exe().expect("running executable is available"),
    )
}
pub fn unit_args_with_executable(
    def: &RunDef,
    run_id: &str,
    paths: &Paths,
    slice: Option<&str>,
    executable: &Path,
) -> Vec<String> {
    let (cwd, environment) = match def {
        RunDef::Task(def) => (&def.cwd, &def.env),
        RunDef::Service(def) => (&def.cwd, &def.env),
        RunDef::Schedule(_) => panic!("resolve schedule to its task before launch"),
    };
    let instance = paths.instance.as_str();
    let mut args = vec![
        "--user".into(),
        "--unit".into(),
        unit_name(run_id, paths),
        "--collect".into(),
        "--property=Type=exec".into(),
        "--expand-environment=no".into(),
    ];
    if let Some(slice) = slice {
        args.push(format!("--slice={slice}"));
    }
    let mut property = |value: String| args.push(format!("--property={value}"));
    if slice.is_some() {
        property("Nice=10".into());
    }
    let cwd = Path::new(cwd.as_deref().expect("preflight resolved cwd"));
    property(format!(
        "WorkingDirectory={}",
        transient_path(cwd).expect("preflight validated cwd")
    ));
    property(format!(
        "EnvironmentFile={}",
        transient_path(&paths.instance_config_dir.join("env")).expect("resolved environment path")
    ));
    property("KillMode=control-group".into());
    if is_windows(def) {
        property("RestartPreventExitStatus=SIGUSR2".into());
    }
    property("MemoryAccounting=yes".into());
    for (key, value) in [("PYTHONUNBUFFERED", "1"), ("FORCE_COLOR", "1")] {
        property(format!(
            "Environment={}",
            transient_quote(&format!("{key}={value}"))
        ));
    }
    for (key, path) in path_environment(paths) {
        property(format!(
            "Environment={}",
            transient_quote(&format!("{key}={}", path.display()))
        ));
    }
    property(format!(
        "Environment={}",
        transient_quote(&format!("DEVBOX_INSTANCE={instance}"))
    ));
    if let RunDef::Service(service) = def
        && let Some(port) = service.ports_hint.first()
    {
        property(format!(
            "Environment={}",
            transient_quote(&format!("DEVBOX_PORT={port}"))
        ));
    }
    for (key, value) in environment
        .iter()
        .filter(|(key, value)| !crate::secret_input::injected_env(def, key, value))
    {
        property(format!(
            "Environment={}",
            transient_quote(&format!("{key}={value}"))
        ));
    }
    property(format!(
        "ExecStopPost=:{} --instance {instance} run-exited --run {run_id}",
        transient_quote(executable.to_str().expect("preflight validated executable"))
    ));
    if let RunDef::Service(service) = def {
        let restart = match service.restart {
            RestartPolicy::No => "no",
            RestartPolicy::OnFailure => "on-failure",
            RestartPolicy::Always => "always",
        };
        // Retain failed services so reconciliation can read start-limit state.
        property("CollectMode=inactive".into());
        property(format!("Restart={restart}"));
        property(format!("RestartSec={}s", service.restart_sec));
        property("RestartSteps=5".into());
        property("RestartMaxDelaySec=30s".into());
        property(format!("StartLimitBurst={}", service.start_limit.burst));
        property(format!(
            "StartLimitIntervalSec={}s",
            service.start_limit.interval_sec
        ));
    }
    args.extend([
        "--".into(),
        executable.display().to_string(),
        "--instance".into(),
        instance.into(),
        if crate::secret_input::requires(def) {
            "exec-attempt".into()
        } else {
            "exec".into()
        },
        "--run".into(),
        run_id.into(),
        "--".into(),
    ]);
    if is_windows(def) {
        args.extend([
            executable.display().to_string(),
            "--instance".into(),
            instance.into(),
            "run-windows".into(),
            "--run".into(),
            run_id.into(),
        ]);
    } else {
        args.extend(child_args(def));
    }
    args
}
/// Names the folder the wrapper has to stand in. Only a personal run's unit sets it.
pub const SAVED_FOLDER_ENV: &str = "DEVBOX_RUN_FOLDER";
/// The wrapper's exit code when it starts nothing elsewhere; systemd does not retry it.
pub const FOLDER_CHANGED_EXIT: i32 = 79;
/// systemd's own exit code when it cannot enter the working folder (`EXIT_CHDIR`).
pub(crate) const NO_FOLDER_EXIT: i32 = 200;
/// How a personal run's unit ends when its folder kept the command from starting.
pub const FOLDER_EXITS: [i32; 2] = [FOLDER_CHANGED_EXIT, NO_FOLDER_EXIT];

/// What a personal run's unit has beyond a project's. The folder goes in as environment: the
/// command line is the unit's description, which the journal records.
pub(crate) fn keep_in_folder(args: &mut Vec<String>, folder: &str) {
    let command = args
        .iter()
        .position(|arg| arg == "--")
        .expect("the command follows the unit's options");
    let saved = transient_quote(&format!("{SAVED_FOLDER_ENV}={folder}"));
    let [changed, gone] = FOLDER_EXITS;
    args.splice(
        command..command,
        [
            format!("--property=Environment={saved}"),
            format!("--property=RestartPreventExitStatus={changed} {gone}"),
        ],
    );
}

/// Exactly the child argv admitted by preflight and passed to the exec wrapper.
pub fn child_args(def: &RunDef) -> Vec<String> {
    let environment = match def {
        RunDef::Task(d) => &d.env,
        RunDef::Service(d) => &d.env,
        _ => panic!("resolve executable definition"),
    };
    let mut args = vec!["/usr/bin/env".into(), "--".into()];
    // EnvironmentFile wins over systemd Environment=. Apply definition values
    // at child exec so PATH/LANG overrides follow the definition's semantics.
    args.extend(
        environment
            .iter()
            .filter(|(key, value)| !crate::secret_input::injected_env(def, key, value))
            .map(|(key, value)| format!("{key}={value}")),
    );
    args.extend([
        "/bin/bash".into(),
        "-c".into(),
        def.command().expect("executable definition").into(),
    ]);
    args
}

pub fn is_windows(def: &RunDef) -> bool {
    match def {
        RunDef::Task(d) => d.target == crate::RunTarget::Windows,
        RunDef::Service(d) => d.target == crate::RunTarget::Windows,
        _ => false,
    }
}
