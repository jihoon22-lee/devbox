//! Real note and search services on an owned vault and two temporary databases.
use super::*;
use devbox_search::{Scope, SearchQuery};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

struct Fixture {
    home: tempfile::TempDir,
    index: IndexDb,
    db: Db,
    pause: Option<Arc<tokio::sync::Barrier>>,
}

impl Fixture {
    fn new() -> anyhow::Result<Self> {
        let home = tempfile::tempdir()?;
        let base = home.path();
        fs::create_dir_all(base.join("notes/sub"))?;
        fs::write(base.join("notes/sub/ghost.md"), "삭제API")?;
        fs::write(base.join("notes/other.md"), "복원API")?;
        fs::write(base.join("notes/kept.md"), "유지API")?;
        let index = IndexDb::open(&base.join("index.db"))?;
        let db = Db::open(
            &base.join("devbox.db"),
            &base.join("backups"),
            "1.0.0",
            devbox_search::MIGRATIONS,
        )?;
        Ok(Self {
            home,
            index,
            db,
            pause: None,
        })
    }

    fn marker(&self) -> PathBuf {
        self.home.path().join("search-reindex")
    }

    async fn pending(&self) -> anyhow::Result<bool> {
        Ok(self
            .index
            .read(|tx| {
                tx.query_row("SELECT EXISTS(SELECT 1 FROM search_replay)", [], |row| {
                    row.get(0)
                })
            })
            .await?)
    }

    async fn start(&self, hide: Option<&str>) -> anyhow::Result<Knowledge> {
        let services = self.services(hide, Arc::new(Hub::new()))?;
        tokio::time::timeout(Duration::from_secs(5), services.notes.start()).await??;
        Ok(services)
    }

    fn services(&self, hide: Option<&str>, hub: Arc<Hub>) -> anyhow::Result<Knowledge> {
        let base = self.home.path();
        let mut config = SearchConfig::new(
            SearchSettings::default(),
            self.index.clone(),
            self.db.clone(),
            hub.clone(),
            Arc::new(|| Box::pin(async { Some(Vec::new()) })),
        );
        config.replay_marker = Some(self.marker());
        let settings = NotesSettings::from_table(&Default::default(), base)?;
        config.vault = Some(settings.vault.clone());
        let search = Arc::new(SearchService::new(config)?);
        let vault = settings.vault.clone();
        let roots: Roots = Arc::new(move || {
            let path = vault.clone();
            Box::pin(async move {
                vec![Root {
                    id: "vault".into(),
                    path,
                }]
            })
        });
        let documents = Arc::new(DocumentsService::new(DocumentsConfig::new(
            base.join("data"),
            roots,
            hub.clone(),
        )));
        let mut config = NotesConfig::new(
            settings,
            documents.clone(),
            self.index.clone(),
            hub,
            pc_name(Some("test".into())),
            base.join("rename"),
        );
        let sink = SearchSink(search.clone());
        config.sink = match hide {
            Some(rel) => Arc::new(HideAfterScan(sink, base.join("notes").join(rel))),
            None => match &self.pause {
                Some(pause) => Arc::new(PauseBatch(sink, pause.clone())),
                None => Arc::new(sink),
            },
        };
        config.replay_sink = search.rebuilt();
        let notes = Arc::new(NotesService::new(config)?);
        Ok(Knowledge {
            documents,
            notes,
            search,
        })
    }
}

// Hide a file or directory after rescan has read the vault and before replay lists it.
struct HideAfterScan(SearchSink, PathBuf);
impl NoteSink for HideAfterScan {
    fn indexed(&self, source: Vec<u8>, notes: Vec<SinkNote>) -> BoxFuture<()> {
        if self.1.exists() {
            fs::rename(&self.1, self.1.with_file_name(".hidden")).expect("hide fixture path");
        }
        self.0.indexed(source, notes)
    }
    fn removed(&self, paths: Vec<String>) -> BoxFuture<()> {
        self.0.removed(paths)
    }
    fn retain(&self, paths: Vec<String>, complete: bool) -> BoxFuture<()> {
        self.0.retain(paths, complete)
    }
}

async fn hits(s: &SearchService, scope: Scope, text: &str) -> usize {
    let query = SearchQuery {
        text: text.into(),
        scopes: vec![scope],
        regex: false,
        case_sensitive: false,
        project_ids: None,
        limit: 10,
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    s.run(query, tokio_util::sync::CancellationToken::new(), tx)
        .await
        .expect("fixture query");
    let chunk = rx.recv().await.expect("search response");
    assert!(chunk.done && !chunk.truncated);
    chunk.items.len()
}

async fn visibility(s: &SearchService) -> (usize, usize, usize, usize) {
    (
        hits(s, Scope::Notes, "삭제API").await,
        hits(s, Scope::Files, "ghost").await,
        hits(s, Scope::Notes, "복원API").await,
        hits(s, Scope::Notes, "유지API").await,
    )
}

#[tokio::test]
async fn scope_warning_for_unavailable_projects_preserves_the_vault() -> anyhow::Result<()> {
    // This fixture migrates search only. The projects table is deliberately absent.
    let f = Fixture::new()?;
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(ProjectsService::new(
        f.db.clone(),
        hub.clone(),
        f.home.path().to_owned(),
        Vec::new(),
    ));
    let search = SearchService::new(SearchConfig::new(
        SearchSettings::default(),
        f.index.clone(),
        f.db.clone(),
        hub,
        project_roots(projects),
    ))?;
    search
        .index_notes(
            Vec::new(),
            vec![IndexedNote {
                path: "needle.md".into(),
                title: "needle".into(),
                body: "needle".into(),
            }],
        )
        .await;
    for ids in [None, Some(vec!["p1".to_owned()]), Some(Vec::new())] {
        let query = SearchQuery {
            text: "needle".into(),
            scopes: vec![Scope::Notes, Scope::Files, Scope::Code],
            regex: false,
            case_sensitive: false,
            project_ids: ids.clone(),
            limit: 10,
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        search
            .run(query, tokio_util::sync::CancellationToken::new(), tx)
            .await
            .expect("scope failure stays in stream");
        let mut seen = Vec::new();
        while let Some(chunk) = rx.recv().await {
            seen.push(chunk.scope);
            let needs_projects =
                chunk.scope != Scope::Notes && ids.as_ref().is_none_or(|ids| !ids.is_empty());
            let expected = if needs_projects {
                r#"["projectsUnavailable"]"#
            } else {
                "[]"
            };
            assert_eq!(serde_json::to_string(&chunk.warnings)?, expected);
            let vault =
                chunk.scope == Scope::Notes || (chunk.scope == Scope::Files && ids.is_none());
            assert_eq!(chunk.items.len(), usize::from(vault));
            assert!(chunk.items.iter().all(|hit| hit.root == "vault"));
            assert!(!chunk.truncated);
            assert_eq!(chunk.done, chunk.scope == Scope::Code);
        }
        assert_eq!(seen, [Scope::Notes, Scope::Files, Scope::Code]);
    }
    Ok(())
}

#[tokio::test]
async fn replay_prunes_failed_removal_while_another_note_is_unreadable() -> anyhow::Result<()> {
    let f = Fixture::new()?;
    if fs::metadata(f.home.path())?.uid() == 0 {
        return Ok(()); // Root can still read mode-000 files.
    }
    let first = f.start(None).await?;
    assert_eq!(visibility(&first.search).await, (1, 1, 1, 1));
    assert!(!f.pending().await?);
    f.index
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_removal BEFORE DELETE ON search_docs
         BEGIN SELECT RAISE(ABORT, 'test'); END;",
            )
        })
        .await?;
    fs::remove_file(first.notes.vault().join("sub/ghost.md"))?;
    first.notes.rescan().await.expect("note removal succeeds");
    f.index
        .write(|tx| tx.execute_batch("DROP TRIGGER reject_removal"))
        .await?;
    let known: bool = f
        .index
        .read(|tx| {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM notes_files WHERE path='sub/ghost.md')",
                [],
                |row| row.get(0),
            )
        })
        .await?;
    assert!(!known && f.marker().is_file());
    assert_eq!(visibility(&first.search).await, (1, 1, 1, 1));
    let other = first.notes.vault().join("other.md");
    drop(first);
    let original = fs::metadata(&other)?.permissions();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o000))?;
    assert!(fs::read(&other).is_err());
    let mut partial = Vec::new();
    for _ in 0..3 {
        let next = f.start(None).await?;
        assert!(next.search.rebuilt());
        partial.push((
            visibility(&next.search).await,
            f.pending().await?,
            f.marker().is_file(),
        ));
    }
    fs::set_permissions(&other, original)?;
    assert_eq!(partial, [((0, 0, 0, 1), true, true); 3]);
    fs::remove_file(f.marker())?; // The database alone must now suffice.
    let restored = f.start(None).await?;
    assert!(restored.search.rebuilt());
    assert_eq!(visibility(&restored.search).await, (0, 0, 1, 1));
    assert_eq!(fs::read_to_string(other)?, "복원API");
    assert!(!f.pending().await? && !f.marker().exists());
    assert!(!f.start(None).await?.search.rebuilt());
    Ok(())
}

#[tokio::test]
async fn replay_recovers_the_same_bytes_after_a_temporary_omission() -> anyhow::Result<()> {
    for rel in ["sub", "sub/ghost.md"] {
        let f = Fixture::new()?;
        let partial = f.start(Some(rel)).await?;
        assert_eq!(visibility(&partial.search).await, (0, 0, 1, 1));
        let missing = partial.notes.vault().join(rel);
        fs::rename(missing.with_file_name(".hidden"), &missing)?;
        drop(partial);
        let restored = f.start(None).await?;
        assert_eq!(visibility(&restored.search).await, (1, 1, 1, 1));
        assert!(restored.search.rebuilt());
        assert_eq!(
            fs::read_to_string(restored.notes.vault().join("sub/ghost.md"))?,
            "삭제API"
        );
        assert!(!f.pending().await? && !f.marker().exists());
        assert!(!f.start(None).await?.search.rebuilt());
    }
    Ok(())
}

#[tokio::test]
async fn lag_and_an_unreadable_folder_do_not_block_search_or_simple_moves() -> anyhow::Result<()> {
    use devbox_documents::{ClaimDocument, DocKey, DocKind, DocPolicy, Expect, SaveDocument};
    use devbox_notes::{RenameNote, RenameState};
    let f = Fixture::new()?;
    if fs::metadata(f.home.path())?.uid() == 0 {
        return Ok(());
    }
    drop(f.start(None).await?);
    let hub = Arc::new(Hub::new());
    // No background consumer. Rename synchronously catches up the snapshot.
    let k = f.services(None, hub.clone())?;
    let blocked = k.notes.vault().join("unrelated");
    fs::create_dir(&blocked)?;
    let mode = fs::metadata(&blocked)?.permissions();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000))?;
    assert!(fs::read_dir(&blocked).is_err());
    k.notes.rescan().await.expect("partial scan");
    let claim = k
        .documents
        .claim(
            Default::default(),
            ClaimDocument {
                key: DocKey {
                    root: "vault".into(),
                    path: "other.md".into(),
                },
                policy: DocPolicy {
                    kind: DocKind::Note,
                },
                window_id: "owned".into(),
            },
        )
        .await
        .expect("claim")
        .expect("active lease");
    let lease_id = claim.lease_id.expect("editor");
    let mut rev = claim.rev;
    let limit = devbox_documents::COMMIT_HISTORY as u64 + 1;
    let mut events = hub.subscribe("search.changed");
    for seq in 1..=limit {
        let saved = k
            .documents
            .save(SaveDocument {
                lease_id: lease_id.clone(),
                seq,
                base_rev: rev,
                expect: Expect::Present,
                text: format!("---\ntitle: Latest{seq}\n---\n저장API{seq}"),
            })
            .await
            .expect("durable save");
        rev = Some(saved.rev);
    }
    assert!(k.documents.committed_since(0).paths.is_none());
    let simple = k
        .notes
        .rename(RenameNote {
            path: "kept.md".into(),
            new_path: "moved.md".into(),
            rewrite_links: false,
        })
        .await;
    fs::set_permissions(&blocked, mode)?;
    assert_eq!(hits(&k.search, Scope::Notes, "복원API").await, 0);
    assert_eq!(
        hits(&k.search, Scope::Notes, &format!("저장API{limit}")).await,
        1
    );
    assert_eq!(
        k.notes.title("other.md").await.expect("visible"),
        Some(format!("Latest{limit}"))
    );
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(2), events.recv()).await?,
        Some(devbox_core::HubMessage::Event { rev: 1, .. })
    ));
    let op = simple.expect("simple move");
    assert_eq!(
        k.notes.wait_rename(&op.op_id).await.expect("status").state,
        RenameState::Done
    );
    assert_eq!(
        fs::read_to_string(k.notes.vault().join("moved.md"))?,
        "유지API"
    );
    assert_eq!(hits(&k.search, Scope::Files, "moved").await, 1);
    Ok(())
}

#[tokio::test]
async fn look_swapped_vault_hides_hits_before_and_after_the_scan() -> anyhow::Result<()> {
    let f = Fixture::new()?;
    let a = f.start(None).await?;
    assert_eq!(hits(&a.search, Scope::Notes, "삭제API").await, 1);
    assert!(!f.pending().await?);
    drop(a);
    let base = f.home.path();
    fs::rename(base.join("notes"), base.join("previous"))?;
    fs::create_dir(base.join("notes"))?;
    fs::write(base.join("notes/new.md"), "새노트API")?;
    let b = f.services(None, Arc::new(Hub::new()))?;
    assert!(!b.search.rebuilt());
    assert_eq!(hits(&b.search, Scope::Notes, "삭제API").await, 0);
    b.notes.start().await?;
    assert_eq!(hits(&b.search, Scope::Notes, "삭제API").await, 0);
    assert_eq!(hits(&b.search, Scope::Notes, "새노트API").await, 1);
    Ok(())
}

// Stop with the old text in hand, and again after search received it but
// before notes can notice the swap or start indexing the new vault.
struct PauseBatch(SearchSink, Arc<tokio::sync::Barrier>);
impl NoteSink for PauseBatch {
    fn indexed(&self, source: Vec<u8>, notes: Vec<SinkNote>) -> BoxFuture<()> {
        let stop = notes.iter().any(|note| note.path == "privateAPI.md");
        let pause = self.1.clone();
        let send = self.0.indexed(source, notes);
        Box::pin(async move {
            if stop {
                pause.wait().await;
                pause.wait().await;
            }
            send.await;
            if stop {
                pause.wait().await;
                pause.wait().await;
            }
        })
    }
    fn removed(&self, paths: Vec<String>) -> BoxFuture<()> {
        self.0.removed(paths)
    }
}

#[tokio::test]
async fn handoff_in_flight_drops_old_text_and_rescans() -> anyhow::Result<()> {
    let mut f = Fixture::new()?;
    let pause = Arc::new(tokio::sync::Barrier::new(2));
    f.pause = Some(pause.clone());
    let k = f.services(None, Arc::new(Hub::new()))?;
    k.notes.rescan().await.expect("first scan");
    let notes = k.notes.clone();
    let write = tokio::spawn(async move {
        notes
            .create(devbox_notes::CreateNote {
                folder: String::new(),
                title: "privateAPI".into(),
                template: None,
            })
            .await
    });
    let step = || tokio::time::timeout(Duration::from_secs(10), pause.wait());
    step().await?;
    let base = f.home.path();
    fs::rename(base.join("notes"), base.join("previous"))?;
    fs::create_dir(base.join("notes"))?;
    fs::write(base.join("notes/new.md"), "새노트API")?;
    step().await?;
    step().await?;
    let before = hits(&k.search, Scope::Notes, "privateAPI").await;
    step().await?;
    let _ = write.await?;
    assert_eq!(before, 0);
    assert_eq!(hits(&k.search, Scope::Notes, "새노트API").await, 1);
    assert_eq!(hits(&k.search, Scope::Notes, "privateAPI").await, 0);
    Ok(())
}

#[tokio::test]
async fn handoff_to_an_empty_vault_invalidates_mounted_searches() -> anyhow::Result<()> {
    let f = Fixture::new()?;
    let hub = Arc::new(Hub::new());
    let k = f.services(None, hub.clone())?;
    k.notes.rescan().await.expect("first scan");
    let mut events = hub.subscribe("search.changed");
    let rev = k.search.rev();
    let base = f.home.path();
    fs::rename(base.join("notes"), base.join("previous"))?;
    fs::create_dir(base.join("notes"))?;
    k.notes.rescan().await.expect("empty scan");
    assert!(k.search.rev() > rev);
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(2), events.recv()).await?,
        Some(devbox_core::HubMessage::Event { rev: changed, .. }) if changed > rev
    ));
    assert_eq!(hits(&k.search, Scope::Notes, "삭제API").await, 0);
    Ok(())
}

#[tokio::test]
async fn damaged_index_still_starts_the_daemon_and_refills_note_search() -> anyhow::Result<()> {
    struct Home(PathBuf);
    impl devbox_core::Env for Home {
        fn var(&self, key: &str) -> Option<String> {
            (key == "HOME").then(|| self.0.display().to_string())
        }

        fn uid(&self) -> u32 {
            self.0.metadata().expect("home").uid()
        }
    }

    for damage in ["text", "middle", "wal"] {
        let home = tempfile::tempdir()?;
        let instance = format!("test-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let paths = Paths::resolve(
            devbox_core::Instance::parse(&instance)?,
            &Home(home.path().to_owned()),
        )?;
        paths.ensure_dirs()?;
        fs::create_dir_all(paths.home.join("notes"))?;
        fs::write(paths.home.join("notes/memo.md"), "복원API")?;
        let path = &paths.index_db_path;
        fs::write(paths.data_dir.join("index.db.broken"), "previous")?;
        if damage == "text" {
            fs::write(path, "damaged")?;
        } else {
            let index = IndexDb::open(path)?;
            index.ensure_domain(
                "sample",
                1,
                "CREATE TABLE sample_data(v);
                WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<100)
                INSERT INTO sample_data SELECT randomblob(3000) FROM n;",
            )?;
            drop(index);
            let wal = paths.data_dir.join("index.db-wal");
            // The writer thread checkpoints when its final sender goes away.
            tokio::time::timeout(Duration::from_secs(30), async {
                while wal.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await?;
            if damage == "middle" {
                let mut bytes = fs::read(path)?;
                let page = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
                let offset = bytes.len() / page / 2 * page;
                bytes[offset..offset + page].fill(0);
                fs::write(path, bytes)?;
                let live = IndexDb::open(path)?;
                let scan = live
                    .read(|tx| {
                        tx.query_row("SELECT sum(length(v)) FROM sample_data", [], |r| {
                            r.get::<_, i64>(0)
                        })
                    })
                    .await;
                assert!(scan.is_err());
                assert!(paths.data_dir.join("index.db.rebuild").exists());
            } else {
                fs::write(&wal, "unreadable")?;
                fs::set_permissions(wal, fs::Permissions::from_mode(0o000))?;
            }
        }
        let original = fs::read(path)?;
        let services = crate::build_services(paths.clone())?;
        assert_eq!(fs::read(paths.data_dir.join("index.db.broken"))?, original);
        assert!(services.search.rebuilt());
        services.notes.start().await?;
        assert_eq!(
            hits(&services.search, Scope::Notes, "복원API").await,
            1,
            "{damage}"
        );
    }
    Ok(())
}
