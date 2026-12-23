//! Finding and stopping a task's numbered scopes. Each test runs in a child process whose
//! `systemctl` is an owned fake that keeps the units' states.
use super::*;
use devbox_core::agent_scope::AgentScope;
use std::{fs, path::PathBuf, process::Command};

const TASK: &str = "a0123456789abcdef0123456789abcdef";

/// `list-units` shows each unit's state, `stop` moves it to the one given for after a stop
/// (`null` unloads it), and `reset-failed` fails. Every change is written to `calls`.
const SYSTEMCTL: &str = r#"#!/usr/bin/env python3
import sys,os,json,fnmatch,pathlib
root=pathlib.Path(os.environ['DEVBOX_SCOPES']); a=sys.argv[1:]
units=json.loads((root/'units').read_text())
if a[1]=='list-units':
    print(json.dumps([{'unit':u,'active':s[0]} for u,s in units.items() if s[0] and fnmatch.fnmatch(u,a[-1])]))
    sys.exit(0)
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
        let units: serde_json::Map<_, _> = units
            .iter()
            .map(|(generation, now, after)| {
                (self.unit(*generation), serde_json::json!([now, after]))
            })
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
