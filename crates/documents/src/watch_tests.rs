//! The real watcher over a temporary vault: notes that arrive or leave with their folder,
//! and bursts it cannot keep up with.
use super::*;
use devbox_core::{HubMessage, HubReceiver};
use std::collections::HashMap;
use std::time::Duration;

struct Vault {
    _tmp: tempfile::TempDir,
    vault: PathBuf,
    outside: PathBuf,
    watch: Arc<Watch>,
    rx: HubReceiver,
    /// Every path told so far, awaited or not.
    seen: Vec<String>,
}
fn watched() -> Vault {
    watched_in(tempfile::tempdir().expect("owned fixture"), |_| {})
}
/// `fill` writes into the vault before it is watched.
fn watched_in(tmp: tempfile::TempDir, fill: impl FnOnce(&Path)) -> Vault {
    let base = tmp.path().canonicalize().expect("canonical fixture");
    let (vault, outside) = (base.join("vault"), base.join("outside"));
    std::fs::create_dir_all(&vault).expect("vault");
    std::fs::create_dir_all(&outside).expect("outside");
    fill(&vault);
    let hub = Arc::new(Hub::new());
    let rx = hub.subscribe("documents.changed");
    let watch = Arc::new(Watch::new(hub, Arc::new(AtomicU64::new(0))));
    watch.start();
    watch.watch_vault("vault", &vault);
    Vault {
        _tmp: tmp,
        vault,
        outside,
        watch,
        rx,
        seen: Vec::new(),
    }
}
fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("fixture folder");
    std::fs::write(path, text).expect("fixture note");
}
/// 200 notes in nested folders below `root`, as paths relative to it.
fn two_hundred(root: &Path) -> Vec<String> {
    (0..200)
        .map(|i| {
            let rel = format!("a{}/b{}/n{i}.md", i % 4, i % 5);
            put(&root.join(&rel), "x\n");
            rel
        })
        .collect()
}

enum Told {
    /// `(path, present)` of every awaited change.
    All,
    Resync,
}
impl Vault {
    /// Waits until each of `want` was published (a later one for a path wins).
    async fn told(&mut self, want: &[(String, bool)]) -> Told {
        let mut missing: HashMap<&str, bool> =
            want.iter().map(|(p, here)| (p.as_str(), *here)).collect();
        let limit = Duration::from_secs(10);
        let all = async {
            while !missing.is_empty() {
                match self.rx.recv().await.expect("hub") {
                    HubMessage::Resync => return Told::Resync,
                    HubMessage::Event { payload, .. } => {
                        let change: DocumentChanged =
                            serde_json::from_str(&payload).expect("change");
                        let path = change.key.path.as_str();
                        self.seen.push(path.into());
                        if missing.get(path) == Some(&change.rev.is_some()) {
                            missing.remove(path);
                        }
                    }
                }
            }
            Told::All
        };
        let told = tokio::time::timeout(limit, all).await;
        match told {
            Ok(told) => told,
            Err(_) => panic!(
                "{} changes never told, such as {:?}",
                missing.len(),
                missing.keys().next()
            ),
        }
    }
    async fn each(&mut self, want: &[(String, bool)]) {
        assert!(matches!(self.told(want).await, Told::All), "resync instead");
    }
    /// Takes what still comes, further looks included, until nothing has for a while.
    async fn drain(&mut self) {
        while let Ok(Some(_)) =
            tokio::time::timeout(Duration::from_millis(2_500), self.rx.recv()).await
        {}
    }
    /// Records what still comes until nothing has for a while.
    async fn settle(&mut self) {
        while let Ok(Some(message)) =
            tokio::time::timeout(Duration::from_millis(600), self.rx.recv()).await
        {
            let HubMessage::Event { payload, .. } = message else {
                panic!("resync instead");
            };
            let change: DocumentChanged = serde_json::from_str(&payload).expect("change");
            self.seen.push(change.key.path);
        }
    }
}
fn under(folder: &str, rels: &[String], here: bool) -> Vec<(String, bool)> {
    rels.iter()
        .map(|rel| (format!("{folder}/{rel}"), here))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_copied_in_with_their_folders_are_all_told() {
    let mut v = watched();
    let rels = two_hundred(&v.vault.join("in"));
    // A burst this size may overflow the queue: then everything is looked at again, and
    // every folder has its watch afterwards.
    if matches!(v.told(&under("in", &rels, true)).await, Told::Resync) {
        v.drain().await;
    }
    let mut next = Vec::new();
    for i in 0..20 {
        let rel = format!("in/a{}/b{}/later.md", i % 4, i % 5);
        put(&v.vault.join(&rel), "y\n");
        next.push((rel, true));
    }
    v.each(&next).await;
}

#[tokio::test]
async fn a_folder_moved_in_out_or_renamed_tells_its_notes() {
    let mut v = watched();
    let rels = two_hundred(&v.outside.join("f"));
    // Neither hidden folders nor links are part of the vault.
    put(&v.outside.join("f/.obsidian/no.md"), "x\n");
    put(&v.outside.join("elsewhere/no.md"), "x\n");
    std::os::unix::fs::symlink(v.outside.join("elsewhere"), v.outside.join("f/link"))
        .expect("fixture link");

    std::fs::rename(v.outside.join("f"), v.vault.join("in")).expect("move in");
    v.each(&under("in", &rels, true)).await;
    v.settle().await;

    // A folder that only changed its permissions tells nothing again.
    let before = v.seen.len();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o750);
    std::fs::set_permissions(v.vault.join("in"), mode).expect("fixture permissions");
    put(&v.vault.join("in/new.md"), "x\n");
    v.each(&[("in/new.md".into(), true)]).await;
    v.settle().await;
    assert_eq!(v.seen[before..], ["in/new.md"]);
    std::fs::remove_file(v.vault.join("in/new.md")).expect("remove the note");
    v.each(&[("in/new.md".into(), false)]).await;

    std::fs::rename(v.vault.join("in"), v.vault.join("renamed")).expect("rename");
    let mut want = under("renamed", &rels, true);
    want.push(("in".into(), false));
    v.each(&want).await;

    std::fs::rename(v.vault.join("renamed"), v.outside.join("f")).expect("move out");
    v.each(&[("renamed".into(), false)]).await;
    // And again: what was last known there must not hide the return or the next leave.
    std::fs::rename(v.outside.join("f"), v.vault.join("renamed")).expect("move in again");
    v.each(&under("renamed", &rels, true)).await;
    std::fs::rename(v.vault.join("renamed"), v.outside.join("f")).expect("move out again");
    v.each(&[("renamed".into(), false)]).await;

    v.settle().await;
    let outside_the_vault = |path: &&String| path.contains("no.md") || path.contains("link/");
    assert_eq!(v.seen.iter().find(outside_the_vault), None);
}

#[tokio::test]
async fn an_open_document_in_a_folder_that_leaves_and_arrives_hears_of_it() {
    let mut v = watched();
    let abs = v.vault.join("f/open.md");
    put(&abs, "one\n");
    let hash = disk_rev(&abs).flatten().map(|rev| rev.hash);
    let key = DocKey {
        root: "vault".into(),
        path: "f/open.md".into(),
    };
    v.watch.add(&key, abs.clone(), hash);

    std::fs::rename(v.vault.join("f"), v.outside.join("old")).expect("move out");
    v.each(&[("f/open.md".into(), false)]).await;
    put(&v.outside.join("new/open.md"), "two\n");
    std::fs::rename(v.outside.join("new"), v.vault.join("f")).expect("move in");
    v.each(&[("f/open.md".into(), true)]).await;
}

/// The test's one thread writes without letting the watcher drain: the queue overflows.
#[tokio::test]
async fn a_burst_larger_than_the_queue_ends_in_one_look_over_everything() {
    let mut v = watched();
    let rels: Vec<String> = (0..2_000).map(|i| format!("n{i}.md")).collect();
    for rel in &rels {
        put(&v.vault.join(rel), "x\n");
    }
    let want: Vec<(String, bool)> = rels.into_iter().map(|rel| (rel, true)).collect();
    assert!(matches!(v.told(&want).await, Told::Resync), "no resync");
    // Longer than the pause before a next look, so a postponed one shows too.
    let again = async {
        while let Some(message) = v.rx.recv().await {
            assert!(!matches!(message, HubMessage::Resync), "a second look");
        }
    };
    let _ = tokio::time::timeout(feed::FIRST_PAUSE * 4, again).await;
}

/// Watching a watched vault again opens every folder while the thread that reads events
/// is busy with it: with more folders than half the kernel queue, that overflows again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_look_over_a_vault_of_many_folders_asks_for_no_other() {
    let limit = std::fs::read_to_string("/proc/sys/fs/inotify/max_queued_events");
    let limit: usize = limit.expect("limit").trim().parse().expect("number");
    let count = limit / 2 + 808;
    // Not in /tmp, which is memory; the guard removes it also when the test fails.
    let tmp = tempfile::Builder::new()
        .prefix("devbox-watch-")
        .tempdir_in("/var/tmp")
        .expect("owned fixture");
    let mut v = watched_in(tmp, |vault| {
        for i in 0..count {
            std::fs::create_dir(vault.join(format!("d{i}"))).expect("fixture folder");
        }
    });

    v.watch.overflow();
    let first = tokio::time::timeout(Duration::from_secs(60), v.rx.recv()).await;
    assert_eq!(first.expect("a look"), Some(HubMessage::Resync));
    // A reader now opens every folder, as the notes' rescan does.
    for entry in std::fs::read_dir(&v.vault).expect("vault") {
        let mut inner = std::fs::read_dir(entry.expect("entry").path()).expect("folder");
        assert!(inner.next().is_none());
    }
    // Longer than the pause before a next look, so a postponed one shows too.
    let second = tokio::time::timeout(feed::FIRST_PAUSE * 8, v.rx.recv()).await;
    assert!(second.is_err(), "a second look: {second:?}");
    put(&v.vault.join("d0/after.md"), "x\n");
    v.each(&[("d0/after.md".into(), true)]).await;
}

#[tokio::test]
async fn only_a_folder_that_was_created_or_moved_in_is_walked() {
    let v = watched();
    let folder = v.vault.join("f");
    put(&folder.join("sub/n.md"), "x\n");
    let walked = |how| {
        v.watch
            .expand(&Batch::from([(folder.clone(), how)]))
            .0
            .contains(&folder.join("sub/n.md"))
    };
    assert!(!walked(0), "a change of attributes");
    assert!(walked(ARRIVED));
    // A child is walked when the folder above it is in the batch for another reason.
    let batch = Batch::from([(folder.clone(), 0), (folder.join("sub"), ARRIVED)]);
    assert!(v.watch.expand(&batch).0.contains(&folder.join("sub/n.md")));
}

#[tokio::test]
async fn a_folder_swapped_for_another_of_its_name_has_everything_read_again() {
    let mut v = watched();
    put(&v.vault.join("f/old.md"), "x\n");
    v.each(&[("f/old.md".into(), true)]).await;
    v.settle().await;
    put(&v.outside.join("new/new.md"), "y\n");
    std::fs::rename(v.vault.join("f"), v.outside.join("old")).expect("move out");
    std::fs::rename(v.outside.join("new"), v.vault.join("f")).expect("move in");
    assert!(matches!(
        v.told(&[("f/old.md".into(), false)]).await,
        Told::Resync
    ));
}

#[tokio::test]
async fn a_folder_that_cannot_be_read_whole_has_everything_read_again() {
    use std::os::unix::fs::PermissionsExt;
    let mut v = watched();
    put(&v.outside.join("f/shut/n.md"), "x\n");
    let shut = v.outside.join("f/shut");
    let mode = |m| std::fs::Permissions::from_mode(m);
    std::fs::set_permissions(&shut, mode(0o000)).expect("fixture permissions");
    std::fs::rename(v.outside.join("f"), v.vault.join("f")).expect("move in");
    let told = v.told(&[("f/shut/n.md".into(), true)]).await;
    std::fs::set_permissions(v.vault.join("f/shut"), mode(0o700)).expect("restore");
    assert!(matches!(told, Told::Resync));

    let mut budget = 1;
    put(&v.vault.join("two/a.md"), "x\n");
    put(&v.vault.join("two/b.md"), "x\n");
    assert!(!notes_below(&v.vault.join("two"), &mut HashSet::new(), &mut budget).1);
}
