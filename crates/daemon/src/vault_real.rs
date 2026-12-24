//! The notes vault's real folder, for `system.info`.
use futures::FutureExt;
use futures::future::Shared;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Default)]
struct Known {
    /// The folder as last seen.
    real: Option<String>,
    look: Option<Shared<oneshot::Receiver<Option<String>>>>,
}

/// At most one look is in flight, on a thread of its own: a disk that never answers holds
/// that thread and nothing else, neither the pool the database reads on nor the daemon's end.
#[derive(Clone, Default)]
pub(super) struct VaultReal(Arc<Mutex<Known>>);

impl VaultReal {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().expect("vault")
    }

    /// What the look in flight finds (`look` starts one when there is none), or the last
    /// known folder when that takes longer than `wait`.
    pub(super) async fn ask(
        &self,
        wait: Duration,
        look: impl FnOnce() -> Option<String> + Send + 'static,
    ) -> Option<String> {
        let answer = {
            let mut known = self.known();
            match &known.look {
                Some(answer) => answer.clone(),
                None => {
                    let (send, answer) = oneshot::channel();
                    let (answer, this) = (answer.shared(), self.clone());
                    let started =
                        std::thread::Builder::new()
                            .name("vault-real".into())
                            .spawn(move || {
                                let real = look();
                                // Kept here, so a look that outlasts the wait is still remembered.
                                let mut known = this.known();
                                known.real.clone_from(&real);
                                known.look = None;
                                drop(known);
                                // Nobody may be waiting any more.
                                let _ = send.send(real);
                            });
                    if started.is_err() {
                        return known.real.clone();
                    }
                    known.look = Some(answer.clone());
                    answer
                }
            }
        };
        match tokio::time::timeout(wait, answer).await {
            Ok(Ok(real)) => real,
            _ => self.known().real.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VaultReal;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(1);

    /// A disk that does not answer until `release` is dropped or sent to.
    #[derive(Clone)]
    struct Disk {
        looks: Arc<AtomicUsize>,
        answer: Arc<Mutex<mpsc::Receiver<()>>>,
    }
    impl Disk {
        fn stuck() -> (Self, mpsc::Sender<()>) {
            let (release, answer) = mpsc::channel();
            let disk = Self {
                looks: Arc::default(),
                answer: Arc::new(Mutex::new(answer)),
            };
            (disk, release)
        }
        fn look(&self, found: &str) -> impl FnOnce() -> Option<String> + Send + 'static {
            let (disk, found) = (self.clone(), found.to_owned());
            move || {
                disk.looks.fetch_add(1, Ordering::SeqCst);
                let _ = disk.answer.lock().expect("disk").recv();
                Some(found)
            }
        }
    }
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime")
    }

    #[test]
    fn a_disk_that_never_answers_holds_one_look_and_not_the_runtime() {
        let rt = runtime();
        let real = VaultReal::default();
        let (disk, release) = Disk::stuck();
        let started = Instant::now();
        let answers = rt.block_on(async {
            let asks = (0..10).map(|_| real.ask(WAIT, disk.look("/real")));
            futures::future::join_all(asks).await
        });
        let waited = started.elapsed();
        // No folder was ever seen, so there is none to give.
        assert_eq!(answers, vec![None; 10]);
        assert!((WAIT..WAIT * 4).contains(&waited), "{waited:?}");
        // A later request starts no second look either.
        assert_eq!(rt.block_on(real.ask(WAIT, disk.look("/real"))), None);

        let (dropped, done) = mpsc::channel();
        std::thread::spawn(move || {
            drop(rt);
            let _ = dropped.send(());
        });
        let ended = done.recv_timeout(Duration::from_secs(5));
        let looks = disk.looks.load(Ordering::SeqCst);
        drop(release);
        assert!(ended.is_ok(), "the runtime waits for the disk");
        assert_eq!(looks, 1);
    }

    #[test]
    fn a_look_that_ends_late_is_remembered_and_the_next_request_looks_again() {
        let rt = runtime();
        let real = VaultReal::default();
        let (disk, release) = Disk::stuck();
        let short = Duration::from_millis(50);
        assert_eq!(rt.block_on(real.ask(short, disk.look("/first"))), None);
        release.send(()).expect("answer the first look");
        // Once it has ended, a request starts a second look, which sticks: the first
        // one's answer is what is known meanwhile.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let known = rt.block_on(real.ask(short, disk.look("/second")));
            if disk.looks.load(Ordering::SeqCst) == 2 && known.as_deref() == Some("/first") {
                break;
            }
            assert!(Instant::now() < deadline, "{known:?}");
        }
        release.send(()).expect("answer the second look");
        let found = rt.block_on(real.ask(WAIT, disk.look("/third")));
        assert_eq!(found.as_deref(), Some("/second"));
        drop(release);
    }
}
