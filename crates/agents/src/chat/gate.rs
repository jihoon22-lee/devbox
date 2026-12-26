//! Test stops between committed writes. No database or reservation lock is held here.
use super::fault::Fault;
use crate::AgentsService;
#[cfg(test)]
use std::sync::{Arc, Mutex};
#[cfg(test)]
use tokio::sync::Notify;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct Gate {
    points: Mutex<Vec<(Fault, Arc<Stop>)>>,
    pub(crate) before_scan_barrier: Mutex<Option<(usize, tokio::sync::oneshot::Sender<()>)>>,
}

#[cfg(test)]
struct Stop {
    reached: Notify,
    released: tokio::sync::watch::Sender<bool>,
}

#[cfg(test)]
pub(crate) struct Stopped(Arc<Stop>);

#[cfg(test)]
impl Stopped {
    pub(crate) async fn reached(&self) {
        tokio::time::timeout(
            std::time::Duration::from_secs(45),
            self.0.reached.notified(),
        )
        .await
        .expect("gate was not reached");
    }
    pub(crate) fn release(self) {
        self.0.released.send_replace(true);
    }
}

#[cfg(test)]
impl Gate {
    pub(crate) async fn before_scan_stop(&self, client: &devbox_harness::client::HostClient) {
        let ready = super::locked(&self.before_scan_barrier).take();
        if let Some((count, notify)) = ready {
            let _ = notify.send(());
            // Bounded by check_ending's deadline. The actor cannot drain the queue here.
            while client.queued().is_some_and(|n| n < count) {
                tokio::task::yield_now().await;
            }
        }
    }

    pub(crate) fn stop(&self, point: Fault) -> Stopped {
        let mut points = super::locked(&self.points);
        points.retain(|(p, _)| *p != point);
        let stop = Arc::new(Stop {
            reached: Notify::new(),
            released: tokio::sync::watch::channel(false).0,
        });
        points.push((point, stop.clone()));
        Stopped(stop)
    }

    async fn wait(&self, point: Fault) {
        let stop = super::locked(&self.points)
            .iter()
            .find(|(p, _)| *p == point)
            .map(|(_, s)| s.clone());
        if let Some(stop) = stop {
            stop.reached.notify_one();
            let _ = stop
                .released
                .subscribe()
                .wait_for(|&released| released)
                .await;
        }
    }
}

impl AgentsService {
    pub(crate) async fn at(&self, point: Fault) {
        #[cfg(debug_assertions)]
        if self.paths.instance.is_test() {
            #[cfg(test)]
            self.gate.wait(point).await;
            if let Some(dir) = std::env::var_os("DEVBOX_TEST_AGENTS_GATE") {
                let dir = std::path::PathBuf::from(dir);
                let name = point.name();
                let stop = dir.join(format!("{name}.stop"));
                if stop.exists() {
                    let _ = std::fs::write(dir.join(format!("{name}.reached")), b"");
                    while stop.exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                }
            }
        }
        self.reached(point);
    }
}
