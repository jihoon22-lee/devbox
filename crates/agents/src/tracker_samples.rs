//! Negative evidence for a late report from a conversation not identified at send
//! time. No file is opened, no session is selected, and names are never retained.
use super::{FileId, Stamp, safe_path};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const ENTRIES_PER_DIR: usize = 96;
const MAX_SAVED: usize = 24;
const BUDGET: Duration = Duration::from_millis(25);
const DAY_MS: i64 = 86_400_000;

#[cfg(test)]
tokio::task_local! {
    static TEST_BUDGET: Duration;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Samples(Vec<(FileId, u64)>);

impl Samples {
    /// Exercise either outcome of collection without substituting the samples.
    #[cfg(test)]
    pub(crate) async fn with_test_budget<F: std::future::Future>(
        budget: Duration,
        f: F,
    ) -> F::Output {
        TEST_BUDGET.scope(budget, f).await
    }

    /// Called outside the action lock. A slow mount cannot delay the final pane
    /// check indefinitely. The worker checks the same deadline between entries.
    pub(crate) async fn capture(root: PathBuf, at_ms: i64) -> Self {
        let budget = BUDGET;
        #[cfg(test)]
        let budget = TEST_BUDGET.try_with(|value| *value).unwrap_or(budget);
        let deadline = Instant::now() + budget;
        let mut job = tokio::task::spawn_blocking(move || Self::read(&root, at_ms, deadline));
        match tokio::time::timeout(budget, &mut job).await {
            Ok(Ok(samples)) => samples,
            _ => {
                job.abort();
                Self::default()
            }
        }
    }

    fn read(root: &Path, at_ms: i64, deadline: Instant) -> Self {
        let mut files = Vec::new();
        let today = at_ms.div_euclid(DAY_MS);
        // Codex may use a local date on either side of UTC midnight. Visit only
        // these explicit directories and flat rollouts, never the session tree.
        let dirs = [
            day_dir(root, today),
            root.to_owned(),
            day_dir(root, today - 1),
            day_dir(root, today + 1),
        ];
        'dirs: for dir in dirs {
            if Instant::now() >= deadline {
                break;
            }
            if safe_path(&dir).is_err() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.take(ENTRIES_PER_DIR).flatten() {
                if Instant::now() >= deadline {
                    break 'dirs;
                }
                if !entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
                {
                    continue;
                }
                // DirEntry::metadata does not follow symlinks.
                if let Ok(meta) = entry.metadata()
                    && meta.is_file()
                {
                    files.push(Stamp::new(&meta));
                }
            }
        }
        // Recency affects only which offsets fit in the bounded sample. A
        // candidate still needs independent launch and primary verification.
        files.sort_unstable_by_key(|file| Reverse(file.modified_ms));
        Self(
            files
                .into_iter()
                .take(MAX_SAVED)
                .map(|s| (s.file, s.len))
                .collect(),
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn includes_start(&self, stamp: &Stamp, offset: u64) -> Option<bool> {
        let (_, end) = self.0.iter().find(|(file, _)| stamp.file.matches(file))?;
        Some(stamp.len >= *end && offset < *end)
    }
}

/// Inverse of tracker::utc_ms for the date portion. March begins each Gregorian year.
fn day_dir(root: &Path, unix_day: i64) -> PathBuf {
    let days = unix_day + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let ordinal = day - (365 * year + year / 4 - year / 100);
    let month = (5 * ordinal + 2) / 153;
    let dom = ordinal - (153 * month + 2) / 5 + 1;
    let year = era * 400 + year + i64::from(month >= 10);
    let month = if month < 10 { month + 3 } else { month - 9 };
    root.join(format!("{year:04}/{month:02}/{dom:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::utc_ms;
    use std::{fs, io::Write};

    fn read(root: &Path) -> Samples {
        Samples::read(
            root,
            utc_ms("2028-01-01T00:00:00Z").expect("new year"),
            Instant::now() + Duration::from_secs(2),
        )
    }

    fn stamp(path: &Path) -> Stamp {
        Stamp::new(&fs::metadata(path).expect("owned metadata"))
    }

    #[test]
    fn the_default_capture_expires_if_no_worker_can_read_the_file() {
        let root = tempfile::tempdir().expect("owned");
        let path = root.path().join("rollout-owned.jsonl");
        fs::write(&path, "owned metadata").expect("fixture");
        tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .expect("fixture runtime")
            .block_on(async {
                let capture = || Samples::capture(root.path().to_owned(), crate::service::now_ms());
                let observed = Samples::with_test_budget(Duration::from_secs(2), capture()).await;
                assert_eq!(observed.includes_start(&stamp(&path), 0), Some(true));

                // The task-local override ended. Keep the only worker busy until
                // the normal deadline expires, then release it even on a failure.
                assert!(TEST_BUDGET.try_with(|_| ()).is_err());
                assert_eq!(BUDGET, Duration::from_millis(25));
                let (started, ready) = tokio::sync::oneshot::channel();
                let (release, block) = std::sync::mpsc::channel();
                let busy = tokio::task::spawn_blocking(move || {
                    started.send(()).expect("started");
                    block.recv_timeout(Duration::from_secs(5)).expect("unblock");
                });
                ready.await.expect("queue occupied");
                let sample = capture().await;
                release.send(()).expect("release worker");
                busy.await.expect("worker done");
                assert!(sample.is_empty(), "no worker reached the file");
            });
    }

    #[test]
    fn day_paths_include_both_sides_of_midnight_and_leap_day() {
        let root = Path::new("sessions");
        for date in [
            "1970-01-01",
            "2000-02-29",
            "2027-12-31",
            "2028-01-01",
            "2028-02-29",
            "2100-03-01",
        ] {
            let at = utc_ms(&format!("{date}T23:59:59.999Z")).expect("valid date");
            assert_eq!(
                day_dir(root, at / DAY_MS),
                root.join(date.replace('-', "/"))
            );
        }
    }

    #[test]
    fn sample_only_visits_flat_files_and_three_explicit_dates() {
        let owned = tempfile::tempdir().expect("owned");
        let root = owned.path();
        for dir in [
            "2027/12/31",
            "2028/01/01",
            "2028/01/02",
            "2027/12/30",
            "2028/01/03",
            "other",
            "",
        ] {
            let folder = root.join(dir);
            fs::create_dir_all(&folder).expect("owned directory");
            fs::write(folder.join("rollout-no-messages.jsonl"), "opaque bytes")
                .expect("owned file");
        }
        fs::create_dir(root.join("rollout-folder.jsonl")).expect("not a file");
        fs::write(root.join("unrelated.jsonl"), "ignored").expect("owned");
        let sample = read(root);
        assert_eq!(sample.0.len(), 4);
        for dir in ["2027/12/31", "2028/01/01", "2028/01/02", ""] {
            assert_eq!(
                sample.includes_start(&stamp(&root.join(dir).join("rollout-no-messages.jsonl")), 1),
                Some(true)
            );
        }
        assert!(
            Samples::read(root, 0, Instant::now()).is_empty(),
            "deadline"
        );
    }

    #[cfg(unix)]
    #[test]
    fn samples_never_follow_links_or_inspect_special_files() {
        use std::os::unix::fs::symlink;
        let owned = tempfile::tempdir().expect("owned");
        let root = owned.path().join("sessions");
        fs::create_dir(&root).expect("sessions");
        let outside = owned.path().join("hidden");
        fs::create_dir_all(outside.join("01/01")).expect("owned outside");
        let file = outside.join("01/01/rollout-other.jsonl");
        fs::write(&file, "opaque").expect("owned outside");
        symlink(&file, root.join("rollout-other.jsonl")).expect("file link");
        symlink(&outside, root.join("2028")).expect("directory link");
        let _socket = std::os::unix::net::UnixDatagram::bind(root.join("rollout-socket.jsonl"))
            .expect("owned socket");
        assert!(read(&root).is_empty());
        let linked_root = owned.path().join("linked");
        symlink(outside.join("01/01"), &linked_root).expect("linked root");
        assert!(read(&linked_root).is_empty());
    }

    #[test]
    fn only_prior_offsets_in_the_same_untruncated_file_are_covered() {
        let owned = tempfile::tempdir().expect("owned");
        let path = owned.path().join("rollout-first.jsonl");
        fs::write(&path, "old\n").expect("initial metadata");
        let sample = read(owned.path());
        let saved = serde_json::to_string(&sample).expect("persist");
        let restored: Samples = serde_json::from_str(&saved).expect("restore");
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .expect("open"),
            "later"
        )
        .expect("append");
        assert_eq!(restored.includes_start(&stamp(&path), 3), Some(true));
        assert_eq!(restored.includes_start(&stamp(&path), 4), Some(false));
        fs::write(&path, "a").expect("truncate");
        assert_eq!(restored.includes_start(&stamp(&path), 0), Some(false));
        fs::rename(&path, owned.path().join("retired")).expect("move out");
        fs::write(&path, "more contents than before").expect("new file");
        assert_eq!(restored.includes_start(&stamp(&path), 0), None);
    }

    #[test]
    fn the_retained_sample_is_small_and_has_no_filenames_or_text() {
        let owned = tempfile::tempdir().expect("owned");
        for n in 0..ENTRIES_PER_DIR + 1 {
            let path = owned.path().join(format!("rollout-sentinel-{n}.jsonl"));
            fs::write(path, "sensitive sentinel body").expect("owned file");
        }
        let retained = read(owned.path());
        assert_eq!(retained.0.len(), MAX_SAVED);
        let text = serde_json::to_string(&retained).expect("metadata");
        assert!(text.len() < 4096);
        assert!(!text.contains("sentinel") && !text.contains("rollout-") && !text.contains("body"));
    }
}
