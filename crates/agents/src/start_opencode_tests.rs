use super::tests::plan;
use super::*;
use std::{fs, path::Path, process::Command};

/// An opencode that answers `--help` with or without `--standalone`, noting what that question
/// could see, and otherwise notes the arguments of its launch.
fn fake(root: &Path, has_standalone: bool) -> String {
    let tool = root.join("opencode");
    let option = if has_standalone {
        "  --standalone  Run without the shared server"
    } else {
        "  --port  Port to listen on"
    };
    let help = root.join("help-env");
    let args = root.join("args");
    devbox_test_support::write_executable(
        &tool,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = --help ]; then printf '%s\\n' \"${{DEVBOX_AGENT_ID-unset}} ${{DEVBOX_AGENT_LAUNCH-unset}} ${{OPENCODE_CONFIG_CONTENT-unset}}\" >> {help}; printf '%s\\n' {option} >&2; exit 0; fi\necho run >> {runs}\nfor arg; do printf '%s\\n' \"$arg\"; done > {args}\nprintf '%s' \"$DEVBOX_AGENT_ID\" > {id}\n",
            help = sh_quote(help.to_str().expect("UTF-8")),
            args = sh_quote(args.to_str().expect("UTF-8")),
            runs = sh_quote(root.join("runs").to_str().expect("UTF-8")),
            option = sh_quote(option),
            id = sh_quote(root.join("tool-id").to_str().expect("UTF-8")),
        ),
    );
    sh_quote(tool.to_str().expect("UTF-8"))
}

struct Ran {
    args: String,
    help: Option<String>,
    marked: bool,
}

fn run(root: &Path, p: &StartPlan) -> Ran {
    for file in ["args", "help-env", "start.sh"] {
        let _ = fs::remove_file(root.join(file));
    }
    let script = root.join("start.sh");
    write_start_script(&script, p)
        .expect("owned script")
        .launched();
    let output = Command::new("/bin/bash")
        .arg(&script)
        .env("PATH", "/usr/bin:/bin")
        .env_remove("OPENCODE_CONFIG_CONTENT")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("owned script runs");
    assert!(output.status.success(), "{output:?}");
    Ran {
        args: fs::read_to_string(root.join("args")).expect("tool arguments"),
        help: fs::read_to_string(root.join("help-env")).ok(),
        marked: root.join(STANDALONE_MARK).exists(),
    }
}

fn opencode(root: &Path, command: String) -> StartPlan {
    let devbox = root.join("devbox");
    devbox_test_support::write_executable(&devbox, "#!/bin/sh\nexit 0\n");
    let prompt = root.join("prompt.md");
    fs::write(&prompt, "fix it").expect("owned prompt");
    let mut p = plan();
    p.devbox = devbox.to_string_lossy().into_owned();
    p.workdir = root.to_string_lossy().into_owned();
    p.phase_file = root.join("phase").to_string_lossy().into_owned();
    p.setup = vec![];
    p.use_scope = false;
    p.hooks = Hooks::Opencode;
    p.tool_command = command;
    p.hook_file = Some("/d/agent-hooks/opencode-plugin-0123456789abcdef".into());
    p.prompt_file = Some(prompt.to_string_lossy().into_owned());
    p
}

#[test]
fn a_start_and_a_resume_add_standalone_only_when_the_help_names_it() {
    for has in [true, false] {
        let root = tempfile::tempdir().expect("owned folder");
        let mut p = opencode(root.path(), fake(root.path(), has));
        let flag = if has { "--standalone\n" } else { "" };
        let ran = run(root.path(), &p);
        assert_eq!(ran.args, format!("{flag}--prompt=fix it\n"), "{has}");
        // Asked once, with neither the task's names nor the plugin.
        assert_eq!(ran.help.as_deref(), Some("unset unset unset\n"), "{has}");
        assert_eq!(ran.marked, has);
        // The tool itself still gets the task's id.
        let id = fs::read_to_string(root.path().join("tool-id")).expect("tool id");
        assert_eq!(id, "a1");
        p.resume_session = Some("ses_9".into());
        p.prompt_file = None;
        assert_eq!(run(root.path(), &p).args, format!("{flag}-s\nses_9\n"));
    }
}

#[test]
fn an_older_tool_after_a_newer_one_clears_the_mark() {
    let root = tempfile::tempdir().expect("owned folder");
    let p = opencode(root.path(), fake(root.path(), true));
    assert!(run(root.path(), &p).marked);
    fake(root.path(), false);
    assert!(!run(root.path(), &p).marked);
}

#[test]
fn a_command_that_already_chooses_its_server_is_not_asked_or_changed() {
    for chosen in [
        "--standalone",
        "--server http://x",
        "--server=http://x",
        "'--standalone'",
        "\"--server=http://x\"",
    ] {
        let root = tempfile::tempdir().expect("owned folder");
        let command = format!("{} {chosen}", fake(root.path(), true));
        let mut p = opencode(root.path(), command);
        p.prompt_file = None;
        let ran = run(root.path(), &p);
        let expected: String = chosen
            .split(' ')
            .map(|a| format!("{}\n", a.trim_matches(['\'', '"'])))
            .collect();
        assert_eq!(ran.args, expected);
        assert_eq!(ran.help, None, "{chosen}");
        // Only opencode 2 has either option.
        assert!(ran.marked, "{chosen}");
    }
}

/// A comment would swallow `--help` and the redirections: the question would start the tool itself.
#[test]
fn a_command_with_a_comment_is_not_asked() {
    let root = tempfile::tempdir().expect("owned folder");
    let command = format!("{} # note", fake(root.path(), true));
    let ran = run(root.path(), &opencode(root.path(), command));
    assert_eq!(ran.help, None);
    let runs = fs::read_to_string(root.path().join("runs")).expect("runs");
    assert_eq!(runs, "run\n", "only the launch itself");
    assert!(!ran.marked);
}

#[test]
fn a_help_that_does_not_answer_in_time_adds_no_option() {
    let root = tempfile::tempdir().expect("owned folder");
    let command = fake(root.path(), true);
    // It names the option, then hangs.
    let tool = root.path().join("opencode");
    let script = fs::read_to_string(&tool).expect("fake");
    let hangs = script.replace(">&2; exit 0; fi", ">&2; sleep 60; fi");
    assert_ne!(script, hangs);
    devbox_test_support::write_executable(&tool, &hangs);
    let started = std::time::Instant::now();
    let ran = run(root.path(), &opencode(root.path(), command));
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
    assert_eq!(ran.args, "--prompt=fix it\n");
    assert!(!ran.marked);
}

#[test]
fn other_tools_are_never_asked() {
    let s = render_start_script(&plan());
    assert!(!s.contains("--help") && !s.contains("standalone"), "{s}");
}

#[test]
fn the_profile_runs_only_once() {
    for compound in [false, true] {
        let root = tempfile::tempdir().expect("owned folder");
        let tool = fake(root.path(), true);
        let wrapper = root.path().join("wrapper");
        devbox_test_support::write_executable(
            &wrapper,
            "#!/bin/sh\necho run >> count\necho ok > args\n",
        );
        let command = if compound {
            format!("{} && {tool}", wrapper.display())
        } else {
            wrapper.display().to_string()
        };
        let ran = run(root.path(), &opencode(root.path(), command));
        assert_eq!(
            fs::read_to_string(root.path().join("count")).expect("count"),
            "run\n"
        );
        assert!(ran.help.is_none());
    }
}

#[test]
fn the_help_uses_only_the_executable_and_fixed_arguments() {
    let root = tempfile::tempdir().expect("owned folder");
    let command = format!("{} --port 1234", fake(root.path(), true));
    let ran = run(root.path(), &opencode(root.path(), command));
    assert_eq!(ran.help.as_deref(), Some("unset unset unset\n"));
    assert_eq!(ran.args, "--port\n1234\n--standalone\n--prompt=fix it\n");
}

#[test]
fn the_helper_and_the_tool_both_exclude_the_project() {
    let dir = tempfile::tempdir().expect("owned");
    let root = dir.path();
    let tool = root.join("opencode");
    devbox_test_support::write_executable(
        &tool,
        r#"#!/bin/sh
echo "$OPENCODE_DISABLE_PROJECT_CONFIG $OPENCODE_CONFIG_PROJECT_DISABLE $OPENCODE_CONFIG_CONTENT" >> args
"#,
    );
    let mut p = opencode(root, sh_quote(tool.to_str().expect("path")));
    p.variables = vec![
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1".into()),
        ("OPENCODE_CONFIG_PROJECT_DISABLE", "1".into()),
        (
            "OPENCODE_CONFIG_CONTENT",
            r#"{"permissions":["ask"],"plugin":["first"]}"#.into(),
        ),
    ];
    assert!(!render_start_script(&p).contains("first"));
    let result = run(root, &p);
    assert!(!root.join("phase.opencode").exists());
    let rows: Vec<_> = result.args.lines().collect();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert!(
            row.starts_with("1 1 ") && row.contains("ask") && row.contains("first"),
            "{row}"
        );
    }
    assert!(
        result
            .args
            .lines()
            .last()
            .expect("tool")
            .contains("agent-hooks")
    );
    p.variables[2].1 = r#"{"permissions":["ask"],"plugin":false}"#.into();
    let fallback = run(root, &p);
    assert!(fallback.args.lines().all(|row| row.contains("ask")));
    assert!(fallback.args.contains("agent-hooks"));
}

#[test]
fn a_failed_policy_read_removes_the_inline_settings_without_launch() {
    let dir = tempfile::tempdir().expect("owned");
    let root = dir.path();
    let mut p = opencode(root, fake(root, false));
    p.variables = vec![("OPENCODE_CONFIG_CONTENT", "{}".into())];
    let script = root.join("start.sh");
    write_start_script(&script, &p).expect("script").launched();
    let policy = root.join("phase.opencode");
    fs::write(&policy, "{}\0incomplete").expect("truncated policy");
    let output = Command::new("/bin/bash")
        .arg(script)
        .env_remove("OPENCODE_CONFIG_CONTENT")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("script");
    assert!(!output.status.success());
    assert!(!root.join("runs").exists());
    assert!(!policy.exists());
}

#[test]
fn abandoning_a_start_before_tmux_removes_its_private_policy() {
    let dir = tempfile::tempdir().expect("owned");
    let root = dir.path();
    let mut p = opencode(root, fake(root, false));
    p.variables = vec![("OPENCODE_CONFIG_CONTENT", "{}".into())];
    let policy = root.join("phase.opencode");
    {
        let _waiting = write_start_script(&root.join("start.sh"), &p).expect("script");
        assert!(policy.exists());
        // The old terminal close or the final plan check failed.
    }
    assert!(!policy.exists());
    fs::write(&policy, "unrelated").expect("other file");
    assert!(write_start_script(&root.join("another.sh"), &p).is_err());
    assert_eq!(fs::read_to_string(policy).expect("untouched"), "unrelated");
}
