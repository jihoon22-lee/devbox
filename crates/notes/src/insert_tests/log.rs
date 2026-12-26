//! An internal cause that the answer does not name leaves one line without a place or a text.
use super::*;
use std::fmt::Write as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing::span;

/// Keeps every field of every event as one text.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);
impl Visit for Log {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let mut out = self.0.lock().expect("log");
        write!(out, "{}={value:?};", field.name()).expect("a string takes every write");
    }
}
impl tracing::Subscriber for Log {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}
const LINE: &str = "message=a note insert met an internal error;";

#[tokio::test]
async fn a_failed_write_is_logged_by_its_kind() {
    let mut n = fixture(&[(NOTE, "keep\n")]).await;
    let ops = n.vault().join("ops");
    if std::fs::metadata(&ops).expect("folder").uid() == 0 {
        return; // Nothing is refused to root.
    }
    for (target, kind) in [
        (shown(&n, NOTE).await, "existing"),
        (new_note("ops", "private"), "new"),
    ] {
        // The folder took the trial, and closes right before the write.
        let closing = ops.clone();
        before_first_write(&mut n, move || {
            std::fs::set_permissions(&closing, std::fs::Permissions::from_mode(0o555))
                .expect("closed");
        });
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        let p = request(&n, target, TEXT);
        let answer = insert(&n, &p).await;
        drop(guard);
        std::fs::set_permissions(&ops, std::fs::Permissions::from_mode(0o755)).expect("opened");
        assert_eq!(domain(answer), NotesError::AppendUncertain);
        let logged = log.0.lock().expect("log").clone();
        assert_eq!(logged, format!("{LINE}kind=\"{kind}\";error=\"write\";"));
    }
}

#[tokio::test]
async fn a_failed_refresh_is_logged_by_its_kind() {
    let n = fixture(&[(NOTE, "keep\n")]).await;
    // Only this fixture's rebuildable index is changed.
    rusqlite::Connection::open(n.data.join("index.db"))
        .expect("owned index")
        .execute_batch(
            "CREATE TRIGGER owned_refresh_failure BEFORE INSERT ON notes_files
             BEGIN SELECT RAISE(ABORT, 'private refresh failure'); END;",
        )
        .expect("owned refresh failure");
    for (target, kind) in [
        (shown(&n, NOTE).await, "existing"),
        (new_note("ops", "private"), "new"),
    ] {
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        insert(&n, &request(&n, target, TEXT))
            .await
            .expect("inserted");
        drop(guard);
        let logged = log.0.lock().expect("log").clone();
        assert_eq!(logged, format!("{LINE}kind=\"{kind}\";error=\"refresh\";"));
    }
}
