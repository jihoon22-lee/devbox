//! A redirected stderr can itself be a file in WSL. Never wait on that file
//! while starting WSL or driving its bridge. Only startup milestones and the
//! single first-paint report go through this queue, never RPC or frame traffic.
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

enum Entry {
    Line(String),
    Flush(mpsc::Sender<bool>, usize),
}

const PHASES: usize = 256;

pub struct TraceOutput {
    tx: mpsc::SyncSender<Entry>,
    queued: Arc<AtomicUsize>,
    dropped: AtomicUsize,
}

impl TraceOutput {
    pub fn new(mut sink: impl Write + Send + 'static) -> Self {
        // Reconnects must leave room for first paint and a final flush.
        let (tx, rx) = mpsc::sync_channel(PHASES + 2);
        let queued = Arc::new(AtomicUsize::new(0));
        let pending = queued.clone();
        // A single writer preserves order. Never hold the stderr lock while
        // waiting for a new line, including when a failed start has no paint.
        let _ = std::thread::Builder::new()
            .name("devbox-start-trace".into())
            .spawn(move || {
                let mut batch = String::new();
                let mut ok = true;
                while let Ok(first) = rx.recv() {
                    let mut flush = None;
                    for entry in std::iter::once(first).chain(rx.try_iter().take(31)) {
                        match entry {
                            Entry::Line(line) => {
                                pending.fetch_sub(1, Relaxed);
                                batch.push_str(&line);
                                batch.push('\n');
                            }
                            Entry::Flush(done, dropped) => {
                                if dropped > 0 {
                                    batch.push_str(&format!(
                                        "start-trace-dropped count={dropped}\n"
                                    ));
                                }
                                flush = Some(done);
                                break;
                            }
                        }
                    }
                    if !batch.is_empty() {
                        ok &= sink.write_all(batch.as_bytes()).is_ok();
                        batch.clear();
                    }
                    if let Some(done) = flush {
                        ok &= sink.flush().is_ok();
                        let _ = done.send(ok);
                        ok = true;
                    }
                }
            });
        Self {
            tx,
            queued,
            dropped: AtomicUsize::new(0),
        }
    }

    pub fn record(&self, line: String) {
        let limit = PHASES + usize::from(line.starts_with("first-data-painted "));
        if self
            .queued
            .fetch_update(Relaxed, Relaxed, |n| (n < limit).then_some(n + 1))
            .is_err()
        {
            self.dropped.fetch_add(1, Relaxed);
            return;
        }
        let dropped = self.dropped.swap(0, Relaxed);
        let line = if dropped == 0 {
            line
        } else {
            format!("start-trace-dropped count={dropped}\n{line}")
        };
        // Even a disconnected writer must not acquire stderr from the UI
        // thread. The in-memory timings stay available via startup_timings.
        if self.tx.try_send(Entry::Line(line)).is_err() {
            self.queued.fetch_sub(1, Relaxed);
            self.dropped.fetch_add(dropped + 1, Relaxed);
        }
    }

    /// Wait for previously submitted lines only. A permanently stuck output
    /// handle must not prevent the application from exiting.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (done, wait) = mpsc::channel();
        let dropped = self.dropped.swap(0, Relaxed);
        if self.tx.try_send(Entry::Flush(done, dropped)).is_err() {
            self.dropped.fetch_add(dropped, Relaxed);
            return false;
        }
        wait.recv_timeout(timeout) == Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    const WAIT: Duration = Duration::from_secs(5);

    struct Stalled {
        entered: Option<mpsc::Sender<()>>,
        release: mpsc::Receiver<()>,
        written: mpsc::Sender<Vec<u8>>,
    }

    impl Write for Stalled {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if let Some(entered) = self.entered.take() {
                entered.send(()).unwrap();
                self.release.recv().unwrap();
            }
            self.written.send(bytes.to_vec()).unwrap();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stalled_output_does_not_hold_up_a_retry_paint_or_reconnect() {
        let (entered, stalled) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (written, log) = mpsc::channel();
        let output = TraceOutput::new(Stalled {
            entered: Some(entered),
            release: gate,
            written,
        });
        let lines = [
            "start-phase run=42 phase=supervise elapsed_ms=10",
            "start-phase run=42 phase=distro elapsed_ms=15",
            "start-phase run=42 phase=supervise elapsed_ms=2500",
            "start-phase run=42 phase=bridge elapsed_ms=2600",
            "first-data-painted run=42 elapsed_ms=2700 visible=false",
            "start-phase run=42 phase=bridge elapsed_ms=3000",
        ];
        let (recorded, ready) = mpsc::channel();
        let producer = std::thread::spawn(move || {
            output.record(lines[0].into());
            // The failed attempt must reach the sink before any paint or exit.
            stalled.recv_timeout(WAIT).unwrap();
            for line in &lines[1..] {
                output.record((*line).into());
            }
            assert!(!output.flush(Duration::ZERO));
            recorded.send(()).unwrap();
            assert!(output.flush(WAIT));
        });
        let result = ready.recv_timeout(WAIT);
        assert!(log.try_recv().is_err());
        release.send(()).unwrap();
        producer.join().unwrap();
        result.expect("recording waited for the first stderr write");
        let bytes: Vec<u8> = log.try_iter().flatten().collect();
        assert_eq!(String::from_utf8(bytes).unwrap(), lines.join("\n") + "\n");
    }

    #[test]
    fn a_stalled_sink_bounds_reconnects_and_preserves_the_paint_and_flush() {
        let (entered, stalled) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (written, log) = mpsc::channel();
        let output = TraceOutput::new(Stalled {
            entered: Some(entered),
            release: gate,
            written,
        });
        let (recorded, ready) = mpsc::channel();
        let producer = std::thread::spawn(move || {
            output.record("start-phase run=4 phase=supervise elapsed_ms=1".into());
            stalled.recv_timeout(WAIT).unwrap();
            for n in 0..10_000 {
                output.record(format!("start-phase run=4 phase=bridge elapsed_ms={n}"));
            }
            output.record("first-data-painted run=4 elapsed_ms=10000 visible=true".into());
            recorded.send(()).unwrap();
            output.flush(WAIT)
        });
        let progress = ready.recv_timeout(WAIT);
        release.send(()).unwrap();
        assert!(producer.join().unwrap());
        progress.expect("the producer waited on a full queue");
        let bytes: Vec<u8> = log.try_iter().flatten().collect();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text.matches("phase=bridge").count(), 256);
        assert!(text.ends_with("start-trace-dropped count=9744\nfirst-data-painted run=4 elapsed_ms=10000 visible=true\n"));
    }

    #[test]
    fn exit_flushes_an_incomplete_attempt_without_a_paint() {
        let (written, log) = mpsc::channel();
        let (_release, gate) = mpsc::channel();
        let output = TraceOutput::new(Stalled {
            entered: None,
            release: gate,
            written,
        });
        output.record("start-phase run=2 phase=supervise elapsed_ms=50".to_owned());
        output.record("start-phase run=2 phase=distro elapsed_ms=57".to_owned());
        assert!(output.flush(WAIT));
        let bytes: Vec<u8> = log.try_iter().flatten().collect();
        assert_eq!(bytes, b"start-phase run=2 phase=supervise elapsed_ms=50\nstart-phase run=2 phase=distro elapsed_ms=57\n");
    }

    #[test]
    fn a_sink_error_is_reported_and_does_not_stop_later_reconnects() {
        struct InterruptOnce(bool, mpsc::Sender<Vec<u8>>);
        impl Write for InterruptOnce {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    return Err(io::Error::other("fixture output unavailable"));
                }
                let n = bytes.len().min(7);
                self.1.send(bytes[..n].to_vec()).unwrap();
                Ok(n)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (written, log) = mpsc::channel();
        let output = TraceOutput::new(InterruptOnce(false, written));
        output.record("start-phase run=3 phase=distro elapsed_ms=15".into());
        assert!(!output.flush(WAIT));
        let mut expected = String::new();
        for ms in 500..600 {
            let line = format!("start-phase run=3 phase=bridge elapsed_ms={ms}");
            expected.push_str(&line);
            expected.push('\n');
            output.record(line);
        }
        assert!(output.flush(WAIT));
        let bytes: Vec<u8> = log.try_iter().flatten().collect();
        assert_eq!(bytes, expected.as_bytes());
    }

    #[test]
    fn startup_and_paint_do_not_write_stderr_on_the_supervisor_or_ui_thread() {
        let source = include_str!("../platform/paint_trace.rs");
        let phase = source.split_once("pub fn start_phase(").unwrap().1;
        let phase = phase.split_once("#[tauri::command]").unwrap().0;
        let paint = source.split_once("pub fn first_data_painted(").unwrap().1;
        for callback in [phase, paint] {
            assert!(!callback.contains("eprintln!("), "synchronous trace output");
            assert!(callback.contains("OUTPUT.record("));
        }
    }

    #[test]
    fn the_final_exit_drains_phases_even_when_no_window_ever_painted() {
        let flat = |source: &str| {
            source
                .lines()
                .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
                .flat_map(str::split_whitespace)
                .collect::<String>()
        };
        let source = flat(include_str!("../lib.rs"));
        let event_loop = source.split_once(".run(|app,event|{").unwrap().1;
        let (_, final_exit) = event_loop
            .split_once("iflettauri::RunEvent::Exit=event{")
            .unwrap();
        let (exit, requested) = final_exit
            .split_once("}elseiflettauri::RunEvent::ExitRequested{api,..}=event{")
            .unwrap();

        // Final Exit cannot wait for a destructor or depend on the window ever painting.
        // Main-window destruction also shuts down MCP, but does not end the event loop.
        assert_eq!(
            exit,
            concat!(
                "platform::mcp_window::shutdown(app);",
                "platform::paint_trace::finish();"
            )
        );
        assert_eq!(event_loop.matches("mcp_window::shutdown(").count(), 1);
        assert_eq!(source.matches("paint_trace::finish(").count(), 1);
        assert!(requested.contains("if!platform::quit::approved(app){api.prevent_exit();"));
        assert!(requested.contains(".begin_exit(app.clone()){api.prevent_exit();"));

        let trace = flat(include_str!("../platform/paint_trace.rs"));
        let finish = trace
            .split_once("pubfnfinish(){")
            .unwrap()
            .1
            .split_once('}')
            .unwrap()
            .0;
        assert!(finish.contains("OUTPUT.flush("));
    }
}
