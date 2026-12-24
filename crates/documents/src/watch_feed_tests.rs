use super::*;
use std::sync::Mutex;

fn overflow() -> notify::Result<notify::Event> {
    let event = notify::Event::new(notify::EventKind::Other);
    Ok(event.set_flag(notify::event::Flag::Rescan))
}

#[test]
fn a_kernel_overflow_asks_for_a_look_and_wakes_the_reader() {
    let (tx, mut rx) = mpsc::channel(1);
    let signals = Signals::default();
    forward(&tx, &signals, overflow());
    assert!(signals.kernel.load(Ordering::SeqCst));
    assert!(rx.try_recv().is_ok_and(|message| message.paths.is_empty()));
}

#[test]
fn a_full_channel_is_not_taken_for_a_lost_watch() {
    let (tx, _rx) = mpsc::channel(1);
    let signals = Signals::default();
    for _ in 0..2 {
        forward(&tx, &signals, Ok(notify::Event::default()));
    }
    assert!(signals.cut.load(Ordering::SeqCst));
    assert!(!signals.kernel.load(Ordering::SeqCst));
}

#[test]
fn a_batch_has_a_bound_and_keeps_what_happened_to_a_path() {
    let mut batch = Batch::new();
    let paths = |n| (0..n).map(|i| PathBuf::from(format!("/p/{i}"))).collect();
    let gone = Message {
        paths: paths(10),
        how: GONE,
    };
    assert!(extend_capped(&mut batch, gone, 4), "paths were left out");
    assert_eq!(batch.len(), 4);
    let arrived = Message {
        paths: paths(4),
        how: ARRIVED,
    };
    assert!(!extend_capped(&mut batch, arrived, 4));
    assert!(batch.values().all(|how| *how == GONE | ARRIVED));
}

/// A vault where watching and reading again each overflow the queue once more.
struct Restless {
    tx: mpsc::Sender<Message>,
    signals: Arc<Signals>,
    looks: Mutex<Vec<Instant>>,
    again: AtomicUsize,
}

impl Look for Restless {
    fn check(&self, _: Batch) -> bool {
        false
    }
    fn watch_again(&self) {
        self.again.fetch_add(1, Ordering::SeqCst);
        forward(&self.tx, &self.signals, overflow());
    }
    fn look_again(&self) {
        let mut looks = self.looks.lock().expect("looks");
        looks.push(Instant::now());
        if looks.len() < 10 {
            forward(&self.tx, &self.signals, overflow());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn looks_that_go_on_come_ever_further_apart() {
    let (tx, rx) = mpsc::channel(8);
    let signals = Arc::new(Signals::default());
    let vault = Arc::new(Restless {
        tx: tx.clone(),
        signals: signals.clone(),
        looks: Mutex::default(),
        again: AtomicUsize::new(0),
    });
    tokio::spawn(run(rx, signals.clone(), Arc::downgrade(&vault)));
    forward(&tx, &signals, overflow());
    tokio::time::sleep(Duration::from_secs(3_600)).await;

    let looks = vault.looks.lock().expect("looks").clone();
    // The tenth asked for no more, and no other came: watching again is not a loop.
    assert_eq!(looks.len(), 10);
    assert_eq!(vault.again.load(Ordering::SeqCst), 10);
    let gaps: Vec<u64> = looks.windows(2).map(|w| (w[1] - w[0]).as_secs()).collect();
    for (gap, pause) in gaps.iter().zip([1, 2, 4, 8, 16, 32, 64, 64, 64]) {
        assert!((pause..=pause + 2).contains(gap), "{gaps:?}");
    }
    // Long after, one is immediate again.
    let asked = Instant::now();
    forward(&tx, &signals, overflow());
    tokio::time::sleep(Duration::from_secs(5)).await;
    let last = *vault.looks.lock().expect("looks").last().expect("a look");
    assert!(last - asked < Duration::from_secs(2), "{:?}", last - asked);
}
