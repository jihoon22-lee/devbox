//! The runner against owned scripts and the two scripted tools.

use super::command::ToolLine;
use super::probe::{Shell, run, run_until};
use crate::plan::sh_quote;
use devbox_harness::adapter::{self, *};
use std::{
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Long enough for a loaded machine; a test that meets it has failed.
const PLENTY: Duration = Duration::from_secs(30);

/// An owned tool, the folder it is asked in and the arguments it is first asked with.
pub(super) struct Owned {
    pub(super) dir: TempDir,
    pub(super) line: ToolLine,
}

impl Owned {
    /// `body` finds its own folder as `$here`.
    pub(super) fn script(body: &str) -> Self {
        let dir = tempfile::tempdir().expect("owned folder");
        let program = dir.path().join("tool");
        let here = sh_quote(&dir.path().display().to_string());
        devbox_test_support::write_executable(&program, &format!("#!/bin/sh\nhere={here}\n{body}"));
        let tool = sh_quote(&program.display().to_string());
        Self {
            dir,
            line: ToolLine {
                tool: tool.into(),
                path: None,
                remove: &[],
            },
        }
    }

    pub(super) fn folder(&self) -> PathBuf {
        self.dir.path().join("agent-probe")
    }

    async fn ask(&self, probe: impl Probe + 'static, limit: Duration) -> Probed {
        run(&self.line, &[], &self.folder(), Box::new(probe), limit).await
    }

    pub(super) fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).expect(name)
    }
}

/// A probe out of a closure, which keeps what it was given.
struct Scripted<F>(F);

impl<F: FnMut(ProbeInput<'_>) -> ProbeStep + Send> Probe for Scripted<F> {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        (self.0)(input)
    }
}

fn wait() -> ProbeStep {
    ProbeStep::Write(Vec::new())
}

fn say(line: &str) -> ProbeStep {
    ProbeStep::Write(vec![line.into()])
}

fn finished() -> Probed {
    Probed::SignIn
}

fn failed(message: &str) -> Probed {
    Probed::Failed {
        message: message.into(),
    }
}

/// A killed process stays a zombie until it is reaped.
fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
        .is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or("").starts_with(" Z"))
}

pub(super) async fn gone(pid: &str, within: Duration) {
    pid.trim().parse::<u32>().expect("a process number");
    let until = Instant::now() + within;
    while alive(pid) {
        assert!(Instant::now() < until, "{pid} still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_tool_that_never_answers_is_gone_with_its_children() {
    let owned = Owned::script(
        "sleep 30 &\necho $! > \"$here/child\"\necho $$ > \"$here/self\"\nexec sleep 30\n",
    );
    let started = Instant::now();
    let probe = Scripted(|_: ProbeInput<'_>| wait());
    let probed = owned.ask(probe, Duration::from_millis(300)).await;
    assert_eq!(probed, failed(""));
    for pid in ["self", "child"] {
        gone(&owned.read(pid), Duration::from_millis(500)).await;
    }
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn a_tool_may_tidy_up_after_its_input_ends() {
    let owned = Owned::script(
        "read -r line\necho ready\ncat > /dev/null\nsleep 0.3\necho done\n: > \"$here/left\"\n",
    );
    let probe = Scripted(|input: ProbeInput<'_>| match input {
        ProbeInput::Line(_) => ProbeStep::Done(finished()),
        _ => say("hello"),
    });
    assert_eq!(owned.ask(probe, PLENTY).await, finished());
    assert!(owned.dir.path().join("left").exists());
}

#[tokio::test]
async fn a_tool_that_ends_early_is_told_once_after_its_lines() {
    let owned = Owned::script("echo one\necho two\necho 'no login' >&2\nexit 1\n");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let probe = Scripted(move |input: ProbeInput<'_>| {
        kept.lock().expect("seen").push(format!("{input:?}"));
        wait()
    });
    assert_eq!(owned.ask(probe, PLENTY).await, failed("no login"));
    let expected = [
        ProbeInput::Started,
        ProbeInput::Line(b"one"),
        ProbeInput::Line(b"two"),
        ProbeInput::Ended { stderr: "no login" },
    ]
    .map(|input| format!("{input:?}"));
    assert_eq!(*seen.lock().expect("seen"), expected);
}

#[tokio::test]
async fn only_the_cleaned_end_of_the_standard_error_is_kept() {
    let owned = Owned::script(
        "head -c 9000 /dev/zero | tr '\\0' a >&2\nprintf '\\033[31mlast\\033[0m\\n' >&2\nexit 1\n",
    );
    let probe = Scripted(|_: ProbeInput<'_>| wait());
    let Probed::Failed { message } = owned.ask(probe, PLENTY).await else {
        panic!("not failed");
    };
    assert!(message.ends_with("alast"), "{message}");
    assert!(message.len() <= 4096);
}

#[tokio::test]
async fn an_ended_tool_with_a_child_holding_its_pipes_ends_the_probe() {
    let owned =
        Owned::script("sleep 30 &\necho $! > \"$here/child\"\necho 'no login' >&2\nexit 1\n");
    let started = Instant::now();
    let probe = Scripted(|_: ProbeInput<'_>| wait());
    assert_eq!(owned.ask(probe, PLENTY).await, failed("no login"));
    assert!(started.elapsed() < Duration::from_secs(10));
    gone(&owned.read("child"), Duration::from_secs(1)).await;
}

#[tokio::test]
async fn the_tool_is_asked_in_an_empty_private_folder() {
    let owned =
        Owned::script("pwd -P > \"$here/cwd\"\nstat -c %a . > \"$here/mode\"\necho ready\n");
    let probe = Scripted(|input: ProbeInput<'_>| match input {
        ProbeInput::Line(_) => ProbeStep::Done(finished()),
        _ => wait(),
    });
    assert_eq!(owned.ask(probe, PLENTY).await, finished());
    let folder = owned.folder().canonicalize().expect("folder");
    assert_eq!(
        Path::new(owned.read("cwd").trim()).parent(),
        Some(folder.as_path())
    );
    assert_eq!(owned.read("mode").trim(), "700");
    let mode = std::fs::metadata(&folder).expect("folder").permissions();
    assert_eq!(mode.mode() & 0o777, 0o700);
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
}

#[tokio::test]
async fn a_tool_that_never_stops_writing_is_ended_at_the_limit() {
    let owned = Owned::script("echo $$ > \"$here/self\"\nexec yes\n");
    let probe = Scripted(|_: ProbeInput<'_>| wait());
    let probed = owned.ask(probe, Duration::from_millis(500)).await;
    assert_eq!(probed, failed(""));
    gone(&owned.read("self"), Duration::from_millis(500)).await;
}

#[tokio::test]
async fn the_limit_ends_a_run_for_files_too() {
    let owned = Owned::script(
        "case \"$1\" in\n\
         make) echo $$ > \"$here/generator\"; echo a > \"$2/one\"; exec sleep 30 ;;\n\
         *) echo ready; cat > /dev/null ;;\n\
         esac\n",
    );
    let probe = Scripted(|input: ProbeInput<'_>| match input {
        ProbeInput::Line(_) => ProbeStep::Files {
            arguments: vec!["make".into()],
            names: vec!["one".into()],
        },
        _ => wait(),
    });
    let probed = owned.ask(probe, Duration::from_secs(2)).await;
    assert_eq!(probed, failed(""));
    gone(&owned.read("generator"), Duration::from_secs(1)).await;
    assert_eq!(
        std::fs::read_dir(owned.folder()).expect("folder").count(),
        0
    );
}

fn answers_at_once() -> impl Probe {
    Scripted(|input: ProbeInput<'_>| match input {
        ProbeInput::Line(_) => ProbeStep::Done(finished()),
        _ => wait(),
    })
}

#[tokio::test]
async fn other_probes_folders_are_never_removed() {
    let owned = Owned::script("echo ready\n");
    let folder = owned.folder();
    std::fs::create_dir_all(folder.join("files-left/deep")).expect("left");
    std::fs::create_dir(folder.join("other")).expect("other");
    let open = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&folder, open).expect("mode");
    assert_eq!(owned.ask(answers_at_once(), PLENTY).await, finished());
    assert!(folder.join("files-left").exists());
    assert!(folder.join("other").exists());
    let mode = std::fs::metadata(&folder).expect("folder").permissions();
    assert_eq!(mode.mode() & 0o777, 0o700);
    // Later ones may belong to a probe that runs now.
    std::fs::create_dir(folder.join("files-now")).expect("now");
    assert_eq!(owned.ask(answers_at_once(), PLENTY).await, finished());
    assert!(folder.join("files-now").exists());
}

#[tokio::test]
async fn a_link_in_the_place_of_the_folder_is_not_used() {
    let owned = Owned::script(": > \"$here/ran\"\necho ready\n");
    let elsewhere = owned.dir.path().join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("files-theirs")).expect("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, owned.folder()).expect("link");
    assert_eq!(owned.ask(answers_at_once(), PLENTY).await, failed(""));
    assert!(elsewhere.join("files-theirs").exists());
    assert!(!owned.dir.path().join("ran").exists());
}

#[tokio::test]
async fn the_shell_is_not_found_on_the_path_of_the_tool() {
    let mut owned = Owned::script("echo ready\n");
    owned.line.path = Some("/nonexistent".into());
    assert_eq!(owned.ask(answers_at_once(), PLENTY).await, finished());
}

#[test]
fn the_tool_is_asked_without_what_a_conversation_is_started_without() {
    let owned = Owned::script("");
    let folder = owned.folder();
    let shell = Shell {
        line: &owned.line,
        folder: &folder,
        variables: Vec::new(),
    };
    let command = shell.command(&[]);
    let removed: Vec<_> = command
        .as_std()
        .get_envs()
        .filter(|(_, value)| value.is_none())
        .map(|(key, _)| key.to_string_lossy().into_owned())
        .collect();
    for key in [
        "NOTIFY_SOCKET",
        "TMUX",
        "CLAUDE_CODE_RESUME_INTERRUPTED_TURN",
    ] {
        assert!(removed.iter().any(|removed| removed == key), "{key}");
    }
}

/// A probe of a tool that is given a place of its own.
struct Placed<P>(P);

impl<P: Probe> Probe for Placed<P> {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        self.0.step(input)
    }

    fn variables(&self, folder: &Path) -> Vec<(&'static str, OsString)> {
        vec![
            ("PLACE", folder.join("own").into()),
            ("ELSEWHERE", "".into()),
        ]
    }
}

#[tokio::test]
async fn each_process_of_a_probe_gets_its_variables() {
    let owned = Owned::script(
        "echo \"$1 $PLACE ${ELSEWHERE-unset}.\" >> \"$here/told\"\n\
         case \"$1\" in\n\
         files) : > \"$2/one\" ;;\n\
         \"\") read -r line; echo ready; cat > /dev/null ;;\n\
         esac\n",
    );
    let probe = Placed(Scripted(|input: ProbeInput<'_>| match input {
        ProbeInput::Started => say("a"),
        ProbeInput::Line(_) => ProbeStep::Files {
            arguments: vec!["files".into()],
            names: vec!["one".into()],
        },
        ProbeInput::Files(_) => ProbeStep::Run {
            arguments: vec!["again".into()],
        },
        _ => ProbeStep::Done(finished()),
    }));
    assert_eq!(owned.ask(probe, PLENTY).await, finished());
    let place = owned.folder().join("own");
    let expected = ["", "files", "again"].map(|name| format!("{name} {} .\n", place.display()));
    assert_eq!(owned.read("told"), expected.concat());
}

/// Runs `arguments` once beside the first tool and keeps how it ended. Unless `stop`, the first
/// tool is asked for one more line.
async fn run_once(
    case: &str,
    limit: Duration,
    stop: bool,
) -> (Probed, Option<i32>, String, String) {
    let owned = Owned::script(&format!(
        "case \"$1\" in\n\
         list) {case} ;;\n\
         *) read -r line; echo first; read -r line; echo second ;;\n\
         esac\n"
    ));
    let ran = Arc::new(Mutex::new(None));
    let kept = ran.clone();
    let probe = Scripted(move |input: ProbeInput<'_>| match input {
        ProbeInput::Started => say("a"),
        ProbeInput::Line(b"first") => ProbeStep::Run {
            arguments: vec!["list".into()],
        },
        ProbeInput::Line(b"second") => ProbeStep::Done(finished()),
        ProbeInput::Ran { code, out, err } => {
            let text = |bytes: Vec<u8>| String::from_utf8(bytes).expect("text");
            *kept.lock().expect("ran") = Some((code, text(out), text(err)));
            if stop {
                ProbeStep::Done(finished())
            } else {
                say("b")
            }
        }
        _ => wait(),
    });
    let probed = owned.ask(probe, limit).await;
    if case.contains("/child") {
        gone(&owned.read("child"), Duration::from_secs(1)).await;
    }
    let (code, out, err) = ran.lock().expect("ran").take().expect("it ran");
    (probed, code, out, err)
}

#[tokio::test]
async fn a_second_run_gives_its_code_and_both_outputs() {
    let case = "cat; echo out; echo err >&2; exit 3";
    let (probed, code, out, err) = run_once(case, PLENTY, false).await;
    assert_eq!(probed, finished());
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (Some(3), "out\n", "err\n")
    );
}

#[tokio::test]
async fn a_second_run_that_writes_too_much_is_cut_off() {
    let case = "sleep 30 & echo $! > \"$here/child\"; head -c 2000000 /dev/zero; wait";
    let (probed, code, out, _) = run_once(case, PLENTY, false).await;
    assert_eq!(probed, finished());
    assert_eq!((code, out.len()), (None, 1024 * 1024));
}

#[tokio::test]
async fn a_second_run_that_does_not_end_is_cut_off_at_the_limit() {
    let case = "sleep 30 & echo $! > \"$here/child\"; echo partial; exec sleep 30";
    let (probed, code, out, _) = run_once(case, Duration::from_secs(2), true).await;
    assert_eq!(probed, finished());
    assert_eq!((code, out.as_str()), (None, "partial\n"));
}

/// What `Files` gives when the second run does `case`.
async fn files_of(case: &str) -> Option<Vec<Vec<u8>>> {
    let owned = Owned::script(&format!(
        "case \"$1\" in\n\
         make) {case} ;;\n\
         *) echo ready; cat > /dev/null ;;\n\
         esac\n"
    ));
    let given = Arc::new(Mutex::new(None));
    let kept = given.clone();
    let probe = Scripted(move |input: ProbeInput<'_>| match input {
        ProbeInput::Line(_) => ProbeStep::Files {
            arguments: vec!["make".into(), "it's".into()],
            names: vec!["one".into(), "two".into()],
        },
        ProbeInput::Files(files) => {
            *kept.lock().expect("files") = Some(files);
            ProbeStep::Done(finished())
        }
        _ => wait(),
    });
    assert_eq!(owned.ask(probe, PLENTY).await, finished());
    let left = std::fs::read_dir(owned.folder()).expect("folder").count();
    assert_eq!(left, 0, "{case}");
    given.lock().expect("files").take().expect("asked")
}

#[tokio::test]
async fn files_are_read_from_a_new_folder_that_is_removed() {
    // $2 is the other argument and $3 the folder.
    let made = "echo \"$2\" > \"$3/one\"; echo b > \"$3/two\"";
    let files = files_of(made).await;
    assert_eq!(files, Some(vec![b"it's\n".to_vec(), b"b\n".to_vec()]));
    for case in [
        "echo a > \"$3/one\"; echo b > \"$3/two\"; exit 1",
        "echo a > \"$3/one\"",
        "echo a > \"$3/one\"; mkfifo \"$3/two\"",
        "echo a > \"$3/one\"; head -c 9000000 /dev/zero > \"$3/two\"",
    ] {
        assert_eq!(files_of(case).await, None, "{case}");
    }
}

/// The scripted Codex with its own home.
async fn codex(setup: &str, before: &str) -> (Probed, TempDir) {
    let dir = tempfile::tempdir().expect("codex home");
    std::fs::write(dir.path().join("fake.json"), setup).expect("setup");
    let fake =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/fixtures/codex/fake-codex.py");
    let quoted = |path: &Path| sh_quote(&path.display().to_string());
    let line = ToolLine {
        tool: format!(
            "CODEX_HOME={} python3 -I {} {before}",
            quoted(dir.path()),
            quoted(&fake)
        )
        .into(),
        path: None,
        remove: &[],
    };
    let codex = adapter::tool(Family::Codex);
    let (arguments, probe) = codex.probe("0.0.0");
    let folder = dir.path().join("agent-probe");
    let probed = run(&line, &arguments, &folder, probe, PLENTY).await;
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
    (probed, dir)
}

fn support_of(probed: &Probed, wanted: SupportItem) -> Support {
    let Probed::Ready { support, .. } = probed else {
        panic!("not ready: {probed:?}");
    };
    let found = support.iter().find(|(item, _)| *item == wanted);
    found.expect("every item").1
}

#[tokio::test]
async fn the_scripted_codex_is_asked_four_things() {
    let (probed, home) = codex("{}", "--sandbox read-only").await;
    let Probed::Ready {
        version, models, ..
    } = probed
    else {
        panic!("not ready: {probed:?}");
    };
    assert_eq!(version.as_deref(), Some("0.180.0"));
    assert_eq!(models.map(|models| models.len()), Some(1));
    let received = std::fs::read_to_string(home.path().join("fake-received.jsonl")).expect("log");
    let methods: Vec<String> = received
        .lines()
        .filter_map(|line| {
            let line: serde_json::Value = serde_json::from_str(line).expect("JSON");
            line["line"]["method"].as_str().map(str::to_owned)
        })
        .collect();
    assert_eq!(
        methods,
        ["initialize", "initialized", "account/read", "model/list"]
    );
    assert!(!home.path().join("fake-threads").exists());
}

#[tokio::test]
async fn a_newer_scripted_codex_shows_what_it_lost() {
    let setup = r#"{"version":"0.181.0","missing":["turn/steer"]}"#;
    let (probed, _home) = codex(setup, "").await;
    assert_eq!(support_of(&probed, SupportItem::Steer), Support::No);
    assert_eq!(support_of(&probed, SupportItem::Compact), Support::Yes);

    let setup = r#"{"version":"0.181.0","missing":["turn/interrupt"]}"#;
    let (probed, _home) = codex(setup, "").await;
    assert_eq!(
        probed,
        failed("이 버전의 Codex에는 turn/interrupt가 없습니다.")
    );

    let setup = r#"{"version":"0.181.0","schemaFails":true}"#;
    let (probed, _home) = codex(setup, "").await;
    assert_eq!(support_of(&probed, SupportItem::Approval), Support::Unknown);
}

/// The synthetic tool with its script.
async fn synthetic(script: &str) -> Probed {
    let dir = tempfile::tempdir().expect("script folder");
    let path = dir.path().join("script.json");
    std::fs::write(&path, script).expect("script");
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/fixtures/synthetic/tool.py");
    let quoted = |path: &Path| sh_quote(&path.display().to_string());
    let line = ToolLine {
        tool: format!("python3 {} {}", quoted(&tool), quoted(&path)).into(),
        path: None,
        remove: &[],
    };
    let (arguments, probe) = adapter::tool(Family::Synthetic).probe("0.0.0");
    let folder = dir.path().join("agent-probe");
    run(&line, &arguments, &folder, probe, PLENTY).await
}

#[tokio::test]
async fn the_synthetic_tool_answers_as_its_script_says() {
    let probed = synthetic("[]").await;
    let Probed::Ready {
        version,
        models,
        support,
        ..
    } = probed
    else {
        panic!("not ready: {probed:?}");
    };
    assert_eq!(version.as_deref(), Some("1.0.0"));
    let models: Vec<(String, Vec<String>)> = models
        .expect("models")
        .into_iter()
        .map(|model| (model.value, model.efforts))
        .collect();
    let efforts = vec!["low".to_owned(), "high".to_owned()];
    assert_eq!(
        models,
        [
            ("small".to_owned(), efforts),
            ("large".to_owned(), Vec::new())
        ]
    );
    assert_eq!(support, adapter::tool(Family::Synthetic).support());

    let script = r#"[{"on":"probe","do":[{"raw":"{\"probed\":{\"type\":\"signIn\"}}"}]}]"#;
    assert_eq!(synthetic(script).await, Probed::SignIn);
}

#[tokio::test]
async fn a_probe_that_is_given_up_before_it_starts_starts_nothing() {
    let owned = Owned::script("touch \"$here/started\"\ncat");
    let folder = owned.folder();
    let probe = Box::new(Scripted(|_: ProbeInput<'_>| wait()));
    let given_up = std::future::ready(());
    run_until(&owned.line, &[], &folder, probe, PLENTY, given_up).await;
    assert!(!owned.dir.path().join("started").exists());
}

#[tokio::test]
async fn review_two_profiles_cannot_share_probe_settings() {
    let first = Owned::script(": > .env\npwd > \"$here/cwd\"\necho ready\n");
    let second = Owned::script("pwd > \"$here/cwd\"\ntest -e .env || echo ready\n");
    let folder = first.folder();
    for tool in [&first, &second] {
        let answer = run(
            &tool.line,
            &[],
            &folder,
            Box::new(answers_at_once()),
            PLENTY,
        )
        .await;
        assert_eq!(answer, finished());
    }
    assert_ne!(first.read("cwd"), second.read("cwd"));
    assert_eq!(std::fs::read_dir(folder).expect("probe root").count(), 0);
}
