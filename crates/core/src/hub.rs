use devbox_protocol::Topic;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::Notify;

pub const QUEUE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubMessage {
    Event { rev: u64, payload: Arc<str> },
    Resync,
}

#[derive(Default)]
struct State {
    events: VecDeque<HubMessage>,
    lagged: bool,
    publisher_closed: bool,
}

#[derive(Default)]
struct Sub {
    state: Mutex<State>,
    notify: Notify,
}

// Publish snapshots the list to wake without a lock. Only a concurrent membership change copies it.
type Registry = Mutex<HashMap<Arc<str>, Arc<Vec<Arc<Sub>>>>>;

#[derive(Default)]
pub struct Hub {
    subs: Arc<Registry>,
}

pub struct HubReceiver {
    sub: Arc<Sub>,
    topic: Arc<str>,
    registry: Weak<Registry>,
}

impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self, topic: &str) -> HubReceiver {
        let sub = Arc::new(Sub::default());
        let topic: Arc<str> = topic.into();
        let mut subs = self.subs.lock().expect("hub lock");
        Arc::make_mut(subs.entry(topic.clone()).or_default()).push(sub.clone());
        HubReceiver {
            sub,
            topic,
            registry: Arc::downgrade(&self.subs),
        }
    }

    pub fn publish<T: Topic>(&self, rev: u64, payload: &T::Payload) {
        let payload: Arc<str> = serde_json::to_string(payload)
            .expect("topic payloads serialize")
            .into();
        let subs = self.subs.lock().expect("hub lock");
        let Some(list) = subs.get(T::NAME).cloned() else {
            return;
        };
        // Queue under the registry lock to preserve publication order across subscribers.
        for sub in list.iter() {
            let mut state = sub.state.lock().expect("subscription lock");
            // Pending resync subsumes every publication until it is consumed.
            if !state.lagged {
                if state.events.len() == QUEUE {
                    state.events.clear();
                    state.lagged = true;
                } else {
                    state.events.push_back(HubMessage::Event {
                        rev,
                        payload: payload.clone(),
                    });
                }
            }
        }
        drop(subs);
        for sub in list.iter() {
            sub.notify.notify_one();
        }
    }

    /// Tells every subscriber of the topic to read again, when what changed cannot be
    /// published one by one.
    pub fn resync<T: Topic>(&self) {
        let subs = self.subs.lock().expect("hub lock");
        for sub in subs.get(T::NAME).into_iter().flat_map(|list| list.iter()) {
            let mut state = sub.state.lock().expect("subscription lock");
            state.events.clear();
            state.lagged = true;
            drop(state);
            sub.notify.notify_one();
        }
    }

    pub fn subscriber_count(&self, topic: &str) -> usize {
        self.subs
            .lock()
            .expect("hub lock")
            .get(topic)
            .map_or(0, |list| list.len())
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let subs = std::mem::take(&mut *self.subs.lock().expect("hub lock"));
        for sub in subs.values().flat_map(|list| list.iter()) {
            sub.state
                .lock()
                .expect("subscription lock")
                .publisher_closed = true;
            sub.notify.notify_one();
        }
    }
}

impl HubReceiver {
    pub async fn recv(&mut self) -> Option<HubMessage> {
        loop {
            let notified = self.sub.notify.notified();
            {
                let mut state = self.sub.state.lock().expect("subscription lock");
                // The same lock orders overflow, resync consumption and new events.
                if state.lagged {
                    state.lagged = false;
                    return Some(HubMessage::Resync);
                }
                if let Some(event) = state.events.pop_front() {
                    return Some(event);
                }
                if state.publisher_closed {
                    return None;
                }
            }
            // notify_one retains a permit if publication precedes this await.
            notified.await;
        }
    }
}

impl Drop for HubReceiver {
    fn drop(&mut self) {
        let Some(registry) = self.registry.upgrade() else {
            return;
        };
        let mut subs = registry.lock().expect("hub lock");
        if let Some(list) = subs.get_mut(&self.topic) {
            if list.len() == 1 {
                subs.remove(&self.topic);
            } else if let Some(index) = list.iter().position(|sub| Arc::ptr_eq(sub, &self.sub)) {
                Arc::make_mut(list).swap_remove(index);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devbox_protocol::topic;
    use serde::Serialize;
    use std::future::{Future, poll_fn};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    #[derive(Serialize, devbox_protocol::ts_rs::TS)]
    #[ts(crate = "devbox_protocol::ts_rs")]
    struct Ping {
        n: u32,
    }
    topic!(PingTopic = "test.ping", Ping);

    fn event(n: u32) -> Option<HubMessage> {
        Some(HubMessage::Event {
            rev: n.into(),
            payload: format!("{{\"n\":{n}}}").into(),
        })
    }

    async fn receive(receiver: &mut HubReceiver) -> Option<HubMessage> {
        tokio::time::timeout(Duration::from_secs(5), receiver.recv())
            .await
            .expect("receiver made progress")
    }

    async fn receive_after_waiting(
        mut receiver: HubReceiver,
        ready: tokio::sync::oneshot::Sender<()>,
    ) -> Option<HubMessage> {
        let mut ready = Some(ready);
        let mut receive = std::pin::pin!(receiver.recv());
        tokio::time::timeout(
            Duration::from_secs(5),
            poll_fn(|cx| {
                let result = receive.as_mut().poll(cx);
                if result.is_pending()
                    && let Some(ready) = ready.take()
                {
                    ready.send(()).expect("test coordinator alive");
                }
                result
            }),
        )
        .await
        .expect("waiting receiver woke")
    }

    #[tokio::test]
    async fn delivers_events_in_order_to_matching_topics_only() {
        let hub = Hub::new();
        let mut a = hub.subscribe("test.ping");
        let mut other = hub.subscribe("test.other");
        for n in 1..=2 {
            hub.publish::<PingTopic>(n.into(), &Ping { n });
        }
        assert_eq!(receive(&mut a).await, event(1));
        assert_eq!(receive(&mut a).await, event(2));
        drop(hub);
        assert_eq!(receive(&mut other).await, None);
    }

    #[tokio::test]
    async fn overflow_coalesces_and_fast_subscriber_is_unaffected() {
        let hub = Hub::new();
        let mut slow = hub.subscribe("test.ping");
        let mut fast = hub.subscribe("test.ping");
        for n in 0..(QUEUE as u32 + 50) {
            hub.publish::<PingTopic>(n.into(), &Ping { n });
            assert_eq!(receive(&mut fast).await, event(n));
        }
        assert_eq!(receive(&mut slow).await, Some(HubMessage::Resync));
        hub.publish::<PingTopic>(999, &Ping { n: 999 });
        assert_eq!(receive(&mut slow).await, event(999));
        drop(hub);
        assert_eq!(receive(&mut slow).await, None);
    }

    #[tokio::test]
    async fn exactly_queue_events_do_not_overflow() {
        let hub = Hub::new();
        let mut receiver = hub.subscribe("test.ping");
        for n in 0..QUEUE as u32 {
            hub.publish::<PingTopic>(n.into(), &Ping { n });
        }
        for n in 0..QUEUE as u32 {
            assert_eq!(receive(&mut receiver).await, event(n));
        }
    }

    #[test]
    fn quiet_topics_release_every_receiver_without_a_publish_or_count() {
        let hub = Hub::new();
        let keep = hub.subscribe("test.ping");
        for _ in 0..10_000 {
            drop(hub.subscribe("test.ping"));
        }
        let retained = hub.subs.lock().expect("hub lock")["test.ping"].len() - 1;
        assert_eq!(retained, 0, "retained after drop");
        drop(keep);
        assert!(hub.subs.lock().expect("hub lock").is_empty());
    }

    #[test]
    fn publication_releases_registry_before_waking_a_receiver() {
        use std::task::{Context, Wake, Waker};
        struct Unsubscribe(Arc<Hub>, Mutex<Option<HubReceiver>>);
        impl Wake for Unsubscribe {
            fn wake(self: Arc<Self>) {
                // Test a synchronous unsubscribe without deadlocking if the lock is still held.
                if self.0.subs.try_lock().is_ok() {
                    self.1.lock().expect("another receiver").take();
                }
            }
        }
        let hub = Arc::new(Hub::new());
        let mut first = hub.subscribe("test.ping");
        let second = hub.subscribe("test.ping");
        let third = hub.subscribe("test.ping");
        let waker = Waker::from(Arc::new(Unsubscribe(hub.clone(), Mutex::new(Some(second)))));
        let mut cx = Context::from_waker(&waker);
        {
            let mut recv = std::pin::pin!(first.recv());
            assert!(recv.as_mut().poll(&mut cx).is_pending());
            hub.publish::<PingTopic>(1, &Ping { n: 1 });
            assert_eq!(
                recv.as_mut().poll(&mut cx),
                std::task::Poll::Ready(event(1))
            );
        }
        assert_eq!(
            hub.subscriber_count("test.ping"),
            2,
            "unsubscribe during wake"
        );
        drop(first);
        assert_eq!(hub.subscriber_count("test.ping"), 1);
        drop(third);
        assert_eq!(hub.subscriber_count("test.ping"), 0);
    }

    #[test]
    fn dropped_receivers_are_removed() {
        let hub = Hub::new();
        drop(hub.subscribe("test.ping"));
        hub.publish::<PingTopic>(1, &Ping { n: 1 });
        assert_eq!(hub.subscriber_count("test.ping"), 0);
        drop(hub.subscribe("test.ping"));
        assert_eq!(hub.subscriber_count("test.ping"), 0);
    }

    #[tokio::test]
    async fn resync_drops_what_is_pending_and_wakes_every_subscriber_of_the_topic() {
        let hub = Hub::new();
        let mut behind = hub.subscribe("test.ping");
        let waiting = hub.subscribe("test.ping");
        let mut other = hub.subscribe("test.other");
        let (ready, registered) = tokio::sync::oneshot::channel();
        let waiter = tokio::spawn(receive_after_waiting(waiting, ready));
        registered.await.expect("receiver registered");
        hub.resync::<PingTopic>();
        assert_eq!(waiter.await.expect("waiter task"), Some(HubMessage::Resync));
        // What was pending is dropped; a later publication is covered until it is read.
        let mut late = hub.subscribe("test.ping");
        hub.publish::<PingTopic>(1, &Ping { n: 1 });
        hub.resync::<PingTopic>();
        assert_eq!(receive(&mut late).await, Some(HubMessage::Resync));
        assert_eq!(receive(&mut behind).await, Some(HubMessage::Resync));
        hub.publish::<PingTopic>(2, &Ping { n: 2 });
        assert_eq!(receive(&mut late).await, event(2));
        assert_eq!(receive(&mut behind).await, event(2));
        drop(hub);
        assert_eq!(receive(&mut other).await, None);
    }

    #[tokio::test]
    async fn hub_drop_drains_pending_events_and_resync_then_closes() {
        let hub = Hub::new();
        let mut receiver = hub.subscribe("test.ping");
        hub.publish::<PingTopic>(1, &Ping { n: 1 });
        drop(hub);
        assert_eq!(receive(&mut receiver).await, event(1));
        assert_eq!(receive(&mut receiver).await, None);
        let hub = Hub::new();
        let mut receiver = hub.subscribe("test.ping");
        for n in 0..=QUEUE as u32 {
            hub.publish::<PingTopic>(n.into(), &Ping { n });
        }
        drop(hub);
        assert_eq!(receive(&mut receiver).await, Some(HubMessage::Resync));
        assert_eq!(receive(&mut receiver).await, None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn racing_publish_recv_preserves_resync_boundary_and_wakeups() {
        for _ in 0..64 {
            let hub = Arc::new(Hub::new());
            let mut receiver = hub.subscribe("test.ping");
            for n in 0..=QUEUE as u32 {
                hub.publish::<PingTopic>(n.into(), &Ping { n });
            }
            let barrier = Arc::new(Barrier::new(2));
            let publisher = {
                let hub = hub.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    hub.publish::<PingTopic>(1000, &Ping { n: 1000 });
                })
            };
            barrier.wait();
            assert_eq!(receive(&mut receiver).await, Some(HubMessage::Resync));
            publisher.join().expect("publisher completed");
            hub.publish::<PingTopic>(1001, &Ping { n: 1001 });
            let next = receive(&mut receiver).await;
            if next == event(1000) {
                assert_eq!(receive(&mut receiver).await, event(1001));
            } else {
                assert_eq!(next, event(1001));
            }
            // Exercise a receiver waiting before publication and before hub shutdown.
            let waiting = hub.subscribe("test.ping");
            let (ready, registered) = tokio::sync::oneshot::channel();
            let waiter = tokio::spawn(receive_after_waiting(waiting, ready));
            registered.await.expect("receiver registered its waker");
            hub.publish::<PingTopic>(1002, &Ping { n: 1002 });
            assert_eq!(waiter.await.expect("waiter completed"), event(1002));
            let closing = hub.subscribe("test.other");
            let (ready, registered) = tokio::sync::oneshot::channel();
            let waiter = tokio::spawn(receive_after_waiting(closing, ready));
            registered.await.expect("receiver registered its waker");
            drop(hub);
            assert_eq!(waiter.await.expect("close waiter completed"), None);
        }
    }
}
