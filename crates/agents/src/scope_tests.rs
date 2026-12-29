//! Finding and stopping a task's numbered scopes. Each test runs in a child process whose
//! `systemctl` is an owned fake that keeps the units' states.
use super::*;
use devbox_core::agent_scope::AgentScope;
use std::{fs, path::PathBuf, process::Command};

const TASK: &str = "a0123456789abcdef0123456789abcdef";

/// `list-units` shows every unit's state, whatever it is asked for, and writes how it was asked to
/// `lists`. `stop` moves it to the one given for after a stop
/// (`null` unloads it), and `reset-failed` fails. Every change is written to `calls`.
const SYSTEMCTL: &str = r#"#!/usr/bin/env python3
import sys,os,json,pathlib
root=pathlib.Path(os.environ['DEVBOX_SCOPES']); a=sys.argv[1:]
units=json.loads((root/'units').read_text())
if a[1]=='list-units':
    with (root/'lists').open('a') as lists: lists.write(' '.join(a)+'\n')
    print(json.dumps([{'unit':u,'active':s[0]} for u,s in units.items() if s[0]]))
    sys.exit(0)
# A scope without a readable control group needs confirmation. Reads change nothing.
if a[1]=='show': sys.exit(1)
with (root/'calls').open('a') as calls: calls.write(' '.join(a[1:])+'\n')
if a[1]!='stop': sys.exit(1)
for u in a[2:]: units[u][0]=units[u][1]
(root/'units').write_text(json.dumps(units))
"#;

struct Scopes {
    f: Fixture,
    root: PathBuf,
}
impl Scopes {
    fn unit(&self, generation: u32) -> String {
        AgentScope::unit(self.f.svc.paths.instance.as_str(), TASK, generation)
    }
    /// Each scope's number, its state now and its state after a stop.
    fn load(&self, units: &[(u32, &str, Option<&str>)]) {
        let units = units.iter();
        self.load_units(
            units
                .map(|(generation, now, after)| (self.unit(*generation), *now, *after))
                .collect(),
        );
    }
    fn load_units(&self, units: Vec<(String, &str, Option<&str>)>) {
        let units: serde_json::Map<_, _> = units
            .into_iter()
            .map(|(unit, now, after)| (unit, serde_json::json!([now, after])))
            .collect();
        fs::write(
            self.root.join("units"),
            serde_json::Value::Object(units).to_string(),
        )
        .expect("owned units");
        let _ = fs::remove_file(self.root.join("calls"));
    }
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(Into::into)
            .collect()
    }
    fn task(&self) -> AgentTask {
        serde_json::from_value(serde_json::json!({
            "id":TASK,"projectId":null,"title":"Owned scopes","profile":"claude",
            "baseBranch":null,"branch":null,"worktreePath":null,"location":"directory",
            "workdir":"/owned","sessionId":null,"terminalId":null,"state":"review","reason":null,
            "attention":null,"port":20000,"prompt":"","followUps":[],"tokens":null,"prUrl":null,
            "closedHow":null,"createdMs":0,"updatedMs":0,"closedMs":null
        }))
        .expect("owned task")
    }
}

fn with_scopes<F: std::future::Future<Output = ()>>(test: &str, body: impl FnOnce(Scopes) -> F) {
    const ROOT: &str = "DEVBOX_SCOPES";
    if let Some(root) = std::env::var_os(ROOT) {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("owned runtime")
            .block_on(async {
                let mut f = Fixture::new().await;
                Arc::get_mut(&mut f.svc).expect("owned service").use_scope = true;
                body(Scopes {
                    f,
                    root: root.into(),
                })
                .await;
            });
        return;
    }
    let root = tempfile::tempdir().expect("owned systemctl");
    devbox_test_support::write_executable(&root.path().join("systemctl"), SYSTEMCTL);
    let path = std::env::join_paths(std::iter::once(root.path().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").expect("PATH")),
    ))
    .expect("owned PATH");
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            &format!("service::resource_tests::scope_tests::{test}"),
            "--nocapture",
        ])
        .env(ROOT, root.path())
        .env("PATH", path)
        .output()
        .expect("owned child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A filter that matches nothing exits 0 after running no test.
    assert!(
        output.status.success() && stdout.contains("running 1 test\n"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn quiesce_stops_every_generation() {
    with_scopes("quiesce_stops_every_generation", |s| async move {
        let (one, two) = (s.unit(1), s.unit(2));
        s.load(&[(2, "active", Some("failed")), (1, "active", Some("failed"))]);
        let listed = s.f.svc.task_scopes(TASK).await.expect("listed");
        assert_eq!(
            listed.iter().map(|s| s.generation).collect::<Vec<_>>(),
            [Some(1), Some(2)]
        );
        // Both end as failed, and clearing their names fails: the task's scopes are stopped.
        s.f.svc.quiesce(&s.task()).await.expect("stopped");
        assert_eq!(
            s.calls(),
            [
                format!("stop {one} {two}"),
                format!("reset-failed {one} {two}")
            ]
        );

        s.load(&[
            (1, "active", Some("failed")),
            (2, "active", Some("deactivating")),
        ]);
        s.f.svc
            .quiesce(&s.task())
            .await
            .expect_err("one is still alive");
        assert_eq!(s.calls(), [format!("stop {one} {two}")]);
    });
}

#[test]
fn a_move_waits_for_the_end_of_every_scope() {
    with_scopes("a_move_waits_for_the_end_of_every_scope", |s| async move {
        let svc = &s.f.svc;
        svc.chats.connect(svc);
        let task = AgentTask {
            mode: AgentMode::Chat,
            state: AgentState::Idle,
            workdir: s.f.repo.to_string_lossy().into_owned(),
            ..s.task()
        };
        svc.db
            .write(move |tx| {
                crate::store::put(tx, &task)?;
                let record = crate::past_tests::had("claude", "one").expect("record");
                crate::past_tests::insert_chat(tx, TASK, record)
            })
            .await
            .expect("chat");
        s.load(&[(1, "active", Some("deactivating"))]);
        let mut request = crate::chat::to_terminal::ToTerminal {
            id: TASK.into(),
            plan: svc
                .terminal_plan(crate::GetAgent { id: TASK.into() })
                .await
                .expect("terminal plan")
                .plan,
            generation: 1,
            stop_running: false,
            confirmed: None,
            reservations: None,
        };
        let state = match svc.to_terminal(request.clone()).await {
            Err(devbox_protocol::Fail::Domain(AgentsError::WorkRunning { state, .. })) => state,
            other => panic!("expected a request to confirm running work, got {other:?}"),
        };
        assert!(s.calls().is_empty());
        request.stop_running = true;
        request.confirmed = Some(state);
        let result = svc.to_terminal(request).await;
        assert!(
            matches!(
                result,
                Err(devbox_protocol::Fail::Domain(AgentsError::OldProcess {}))
            ),
            "{result:?}"
        );
        assert_eq!(s.calls(), [format!("stop {}", s.unit(1))]);
        let task = svc.get(TASK).await.expect("task");
        assert_eq!(task.mode, AgentMode::Chat);
        assert_eq!(task.terminal_id, None);
        assert!(
            svc.terminal
                .tmux()
                .list()
                .await
                .expect("sessions")
                .is_empty()
        );
    });
}

#[test]
fn one_generation_is_stopped_alone() {
    with_scopes("one_generation_is_stopped_alone", |s| async move {
        let two = s.unit(2);
        s.load(&[(1, "active", Some("active")), (2, "active", None)]);
        s.f.svc.stop_scope(TASK, 2).await.expect("the second alone");
        assert_eq!(s.calls(), [format!("stop {two}")]);

        s.load(&[(1, "active", None), (2, "active", Some("deactivating"))]);
        s.f.svc
            .stop_scope(TASK, 2)
            .await
            .expect_err("it is still alive");
        assert_eq!(s.calls(), [format!("stop {two}")]);

        // Nothing of the third is loaded, and an ended fourth is only cleared.
        s.load(&[(1, "active", None), (4, "failed", None)]);
        s.f.svc.stop_scope(TASK, 3).await.expect("absent");
        assert_eq!(s.calls(), Vec::<String>::new());
        s.f.svc.stop_scope(TASK, 4).await.expect("ended");
        assert_eq!(s.calls(), [format!("reset-failed {}", s.unit(4))]);
    });
}

#[test]
fn a_list_is_asked_for_as_json() {
    with_scopes("a_list_is_asked_for_as_json", |s| async move {
        s.load(&[(1, "active", None)]);
        s.f.svc.task_scopes(TASK).await.expect("listed");
        let pattern = AgentScope::pattern(s.f.svc.paths.instance.as_str(), TASK);
        assert_eq!(
            fs::read_to_string(s.root.join("lists")).expect("lists"),
            format!("--user list-units --all --no-legend --output=json {pattern}\n")
        );
    });
}

#[test]
fn a_scope_of_another_instance_is_left_alone() {
    with_scopes(
        "a_scope_of_another_instance_is_left_alone",
        |s| async move {
            let foreign = AgentScope::unit("test-other", TASK, 1);
            s.load_units(vec![(foreign, "active", None), (s.unit(2), "active", None)]);
            s.f.svc.quiesce(&s.task()).await.expect("stopped");
            assert_eq!(s.calls(), [format!("stop {}", s.unit(2))]);
        },
    );
}

#[test]
fn a_scope_without_a_number_is_stopped_with_a_numbered_one() {
    let test = "a_scope_without_a_number_is_stopped_with_a_numbered_one";
    with_scopes(test, |s| async move {
        let old = format!(
            "devbox-{}-agent-{TASK}.scope",
            s.f.svc.paths.instance.as_str()
        );
        s.load_units(vec![
            (s.unit(1), "active", None),
            (old.clone(), "active", None),
        ]);
        s.f.svc.quiesce(&s.task()).await.expect("stopped");
        assert_eq!(s.calls(), [format!("stop {old} {}", s.unit(1))]);
    });
}
