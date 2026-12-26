use super::*;
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, LazyLock, Mutex},
    time::Duration,
};

#[derive(Default)]
struct Held {
    open: Mutex<bool>,
    release: Condvar,
    entered: tokio::sync::Notify,
    calls: Mutex<Vec<PathBuf>>,
}
static GATES: LazyLock<Mutex<HashMap<PathBuf, Arc<Held>>>> = LazyLock::new(Default::default);

pub(crate) struct Gate(PathBuf, Arc<Held>);
impl Gate {
    pub(crate) fn new(root: PathBuf) -> Self {
        let held = Arc::new(Held::default());
        GATES
            .lock()
            .expect("gates")
            .insert(root.clone(), held.clone());
        Self(root, held)
    }
    pub(crate) async fn entered(&self) {
        tokio::time::timeout(Duration::from_secs(3), self.1.entered.notified())
            .await
            .expect("inside blocking read");
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        GATES.lock().expect("gates").remove(&self.0);
        *self.1.open.lock().expect("gate") = true;
        self.1.release.notify_all();
    }
}
pub(super) fn block(path: &Path) {
    let gate = GATES
        .lock()
        .expect("gates")
        .iter()
        .find(|(root, _)| path.starts_with(root))
        .map(|(_, held)| held.clone());
    if let Some(held) = gate {
        held.calls.lock().expect("calls").push(path.to_owned());
        held.entered.notify_one();
        drop(
            held.release
                .wait_while(held.open.lock().expect("gate"), |open| !*open)
                .expect("released"),
        );
    }
}

#[test]
fn look_probes_leave_a_blocking_thread_for_database_reads() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(3)
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let f = crate::personal_run_tests::fixture().await;
        let check = FolderCheck {
            wait: Duration::from_millis(150),
            silent: false,
        };
        let paths = &f.runs.execution().expect("config").paths;
        let gate = Gate::new(f.root.path().to_owned());
        for name in ["slow", "slow", "second", "third", "fourth"] {
            assert!(
                check
                    .inspect(paths, &f.root.path().join(name), true)
                    .await
                    .is_err()
            );
        }
        let read =
            tokio::time::timeout(Duration::from_secs(1), f.db.read(devbox_core::current_rev)).await;
        let calls = gate.1.calls.lock().expect("calls").clone();
        drop(gate);
        read.expect("database retains capacity").expect("read");
        assert_eq!(calls.iter().filter(|p| p.ends_with("slow")).count(), 1);
        assert!(calls.len() <= 2);
    });
}
