//! The real watcher over a temporary vault: notes that arrive or leave with their folder,
//! and bursts it cannot keep up with.
use super::*;
use devbox_core::{HubMessage, HubReceiver};
use std::collections::HashMap;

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
    let tmp = tempfile::tempdir().expect("owned fixture");
    let base = tmp.path().canonicalize().expect("canonical fixture");
    let (vault, outside) = (base.join("vault"), base.join("outside"));
    std::fs::create_dir_all(&vault).expect("vault");
    std::fs::create_dir_all(&outside).expect("outside");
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
    // A burst this size may overflow the queue: then everything is looked at again.
    v.told(&under("in", &rels, true)).await;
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

    // A folder that only changed its permissions is walked again: known bytes stay quiet.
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
    let again = async {
        while let Some(message) = v.rx.recv().await {
            assert!(!matches!(message, HubMessage::Resync), "a second look");
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), again).await;
}

#[test]
fn a_kernel_overflow_asks_for_a_look_and_wakes_the_reader() {
    let (tx, mut rx) = mpsc::channel(1);
    let missed = AtomicBool::new(false);
    let overflow =
        notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
    forward(&tx, &missed, Ok(overflow));
    assert!(missed.load(Ordering::SeqCst));
    assert_eq!(rx.try_recv().ok(), Some(Vec::new()));
}
