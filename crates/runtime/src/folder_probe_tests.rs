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

#[tokio::test]
async fn look_two_paths_on_a_stalled_mount_leave_room_for_local_work() {
    let f = crate::personal_run_tests::fixture().await;
    let paths = &f.runs.execution().expect("config").paths;
    // No real mount is changed. The gate stalls both names before the first stat.
    let root = PathBuf::from("/dev/shm").join(uuid::Uuid::new_v4().to_string());
    let gate = Gate::new(root.clone());
    let check = FolderCheck {
        wait: Duration::from_millis(400),
        silent: false,
    };
    for name in ["a", "b"] {
        assert!(check.inspect(paths, &root.join(name), true).await.is_err());
    }
    let local = f.root.path().join("repo");
    let answer = FolderCheck {
        wait: Duration::from_secs(2),
        silent: false,
    }
    .inspect(paths, &local, true)
    .await;
    let started = gate.1.calls.lock().expect("calls").len();
    drop(gate);
    assert_eq!(
        answer.expect("independent local folder").0,
        local.to_string_lossy()
    );
    assert_eq!(started, 1);
}

#[tokio::test]
async fn folder_check_survives_the_first_waiter_leaving_the_mount_queue() {
    let f = crate::personal_run_tests::fixture().await;
    let paths = &f.runs.execution().expect("config").paths;
    let check = FolderCheck {
        wait: Duration::from_secs(5),
        silent: false,
    };
    let busy = f.root.path().join("busy");
    let gate = Gate::new(busy.clone());
    // Drop this caller after its blocking read has taken the mount.
    tokio::select! {
        () = gate.entered() => {}
        _ = check.inspect(paths, &busy, false) => panic!("the gate holds the read"),
    }

    let repo = f.root.path().join("repo");
    let mut first = Box::pin(check.inspect(paths, &repo, true));
    let mut second = Box::pin(check.inspect(paths, &repo, true));
    // Poll both in order so the second has joined the first before cancellation.
    tokio::select! {
        biased;
        _ = &mut first => panic!("mount is busy"),
        _ = &mut second => panic!("mount is busy"),
        () = std::future::ready(()) => {}
    }
    drop(first);
    drop(gate);
    let (path, id) = second.await.expect("the joined check gets its own answer");
    assert_eq!(path, repo.to_string_lossy());
    assert_eq!(id, identity(&repo));
}
