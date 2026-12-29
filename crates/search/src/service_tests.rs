use crate::fixture::*;
use crate::*;

#[tokio::test]
async fn query_chunks_arrive_notes_then_files_then_code_and_end_done() -> T {
    let s = fixture();
    let p = s.project("p");
    write(&p.join("src/needle.rs"), "needle\n");
    s.index_note("needle.md", "t", "a needle").await?;
    let chunks = s
        .run(q("needle", &[Scope::Code, Scope::Files, Scope::Notes]))
        .await
        .map_err(|e| e.to_string())?;
    let scopes: Vec<Scope> = chunks.iter().map(|c| c.scope).collect();
    // Code chunks are sent while walking; the scope ends with an empty chunk.
    assert_eq!(
        scopes,
        [Scope::Notes, Scope::Files, Scope::Code, Scope::Code],
        "{chunks:?}"
    );
    let done: Vec<bool> = chunks.iter().map(|c| c.done).collect();
    assert_eq!(done, [false, false, false, true]);
    assert!(chunks[3].items.is_empty() && !chunks[3].truncated);
    assert_eq!(
        found(&chunks, Scope::Notes),
        [("vault".into(), "needle.md".into())]
    );
    assert_eq!(
        found(&chunks, Scope::Files),
        [
            ("project:p".into(), "src/needle.rs".into()),
            ("vault".into(), "needle.md".into())
        ]
    );
    assert_eq!(
        found(&chunks, Scope::Code),
        [("project:p".into(), "src/needle.rs".into())]
    );
    assert!(chunks.iter().all(|c| c.rev == "1"));
    // A scope with nothing found still reports once, so the screen knows it finished.
    let chunks = s
        .run(q("absent", &[Scope::Notes]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].done && chunks[0].items.is_empty());
    Ok(())
}

#[tokio::test]
async fn invalid_regex_is_rejected_with_position() {
    let s = fixture();
    let mut query = q("(a", &[Scope::Code]);
    query.regex = true;
    assert_eq!(
        s.run(query.clone()).await,
        Err(SearchError::InvalidRegex { position: 0 })
    );
    query.text = "가나(a".into();
    assert_eq!(
        s.run(query.clone()).await,
        Err(SearchError::InvalidRegex { position: 2 }),
        "UTF-16 offset"
    );
    query.text = "ab[".into();
    assert_eq!(
        s.run(query.clone()).await,
        Err(SearchError::InvalidRegex { position: 2 })
    );
    query.text = "(a".into();
    query.regex = false;
    assert!(s.run(query).await.is_ok(), "literal text is not a regex");
}

#[tokio::test]
async fn oversized_regex_programs_are_refused() {
    let s = fixture();
    let mut query = q("(\\w{50}){20}", &[Scope::Code]);
    query.regex = true;
    assert!(matches!(
        s.run(query).await,
        Err(SearchError::InvalidRegex { .. })
    ));
}

#[tokio::test]
async fn query_inputs_are_checked_before_any_work() {
    let s = fixture();
    s.project("p");
    let long = "a".repeat(MAX_TEXT_BYTES + 1);
    let ids = (0..=MAX_PROJECT_IDS)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>();
    let cases: Vec<(SearchQuery, SearchError)> = vec![
        (
            SearchQuery {
                limit: 0,
                ..q("x", &[Scope::Notes])
            },
            SearchError::InvalidInput,
        ),
        (
            SearchQuery {
                limit: MAX_QUERY_LIMIT + 1,
                ..q("x", &[Scope::Notes])
            },
            SearchError::InvalidInput,
        ),
        (q("x", &[]), SearchError::InvalidInput),
        (q("  ", &[Scope::Code]), SearchError::InvalidInput),
        (q("a\0", &[Scope::Code]), SearchError::InvalidInput),
        (q(&long, &[Scope::Code]), SearchError::InvalidInput),
        (
            SearchQuery {
                project_ids: Some(ids),
                ..q("x", &[Scope::Code])
            },
            SearchError::InvalidInput,
        ),
        (
            SearchQuery {
                project_ids: Some(vec!["nope".into()]),
                ..q("x", &[Scope::Code])
            },
            SearchError::ProjectNotFound,
        ),
    ];
    for (query, want) in cases {
        assert_eq!(
            s.run(query.clone()).await,
            Err(want),
            "{:?}",
            query.text.get(..8)
        );
    }
    let only = SearchQuery {
        project_ids: Some(vec!["p".into()]),
        ..q("x", &[Scope::Code])
    };
    assert!(s.run(only).await.is_ok());
}

#[tokio::test]
async fn project_ids_limit_code_and_file_names() -> T {
    let s = fixture();
    for id in ["a", "b"] {
        write(&s.project(id).join("needle.txt"), "needle\n");
    }
    s.index_note("needle.md", "note", "needle").await?;
    let chunks = s
        .run(SearchQuery {
            project_ids: Some(vec!["b".into()]),
            ..q("needle", &[Scope::Code, Scope::Files, Scope::Notes])
        })
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Notes),
        [("vault".into(), "needle.md".into())]
    );
    let want = [("project:b".to_string(), "needle.txt".to_string())];
    assert_eq!(found(&chunks, Scope::Code), want);
    assert_eq!(found(&chunks, Scope::Files), want);
    Ok(())
}

#[tokio::test]
async fn project_ids_exclude_vault_paths_before_the_quick_open_limit() -> T {
    let s = fixture();
    let p = s.project("p");
    write(&p.join("src/ts-alpha.ts"), "");
    write(&p.join("src/ts-beta.ts"), "");
    let mut query = q("ts", &[Scope::Files]);
    query.limit = 300;
    s.svc
        .index_notes(
            Vec::new(),
            (0..query.limit)
                .map(|i| IndexedNote {
                    path: format!("ts{i:03}.md"),
                    title: "note".into(),
                    body: String::new(),
                })
                .collect(),
        )
        .await;
    // In a global search these shorter vault paths fill the entire result window.
    let global = s.run(query.clone()).await.map_err(|e| e.to_string())?;
    let hits = found(&global, Scope::Files);
    assert_eq!(hits.len(), query.limit as usize);
    assert!(hits.iter().all(|(root, _)| root == "vault"));
    assert!(global.last().is_some_and(|c| c.done && c.truncated));

    query.project_ids = Some(vec!["p".into()]);
    let scoped = s.run(query).await.map_err(|e| e.to_string())?;
    let hits = found(&scoped, Scope::Files);
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits,
        [
            ("project:p".into(), "src/ts-alpha.ts".into()),
            ("project:p".into(), "src/ts-beta.ts".into())
        ]
    );
    assert!(scoped.last().is_some_and(|c| c.done && !c.truncated));
    Ok(())
}

#[tokio::test]
async fn project_ids_restrict_regex_file_names_even_for_all_or_no_projects() -> T {
    let s = fixture();
    for id in ["a", "b"] {
        write(&s.project(id).join("same.md"), "");
    }
    s.index_note("same.md", "note", "").await?;
    let mut query = q(r"^same\.md$", &[Scope::Files]);
    query.regex = true;
    query.project_ids = Some(vec!["a".into(), "b".into()]);
    let chunks = s.run(query.clone()).await.map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Files),
        [
            ("project:a".into(), "same.md".into()),
            ("project:b".into(), "same.md".into())
        ]
    );
    query.project_ids = Some(Vec::new());
    let empty = s.run(query).await.map_err(|e| e.to_string())?;
    assert_eq!(empty.len(), 1);
    assert!(empty[0].done && empty[0].items.is_empty() && !empty[0].truncated);
    Ok(())
}

#[tokio::test]
async fn regex_and_case_sensitive_note_search_scan_stored_text() -> T {
    let s = fixture();
    s.index_note("upper.md", "u", "Foo bar").await?;
    s.index_note("lower.md", "l", "foo bar").await?;
    let mut query = q("Foo", &[Scope::Notes]);
    query.case_sensitive = true;
    let chunks = s.run(query).await.map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Notes),
        [("vault".into(), "upper.md".into())]
    );
    let hit = &chunks[0].items[0];
    assert_eq!(hl(&hit.snippet, hit.ranges_utf16[0]), "Foo");
    let mut query = q("f[o]+ b", &[Scope::Notes]);
    query.regex = true;
    let chunks = s.run(query).await.map_err(|e| e.to_string())?;
    assert_eq!(found(&chunks, Scope::Notes).len(), 2);
    // Punctuation-only text has no FTS term; it is matched literally.
    s.index_note("arrow.md", "a", "x -> y").await?;
    let chunks = s
        .run(q("->", &[Scope::Notes]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Notes),
        [("vault".into(), "arrow.md".into())]
    );
    Ok(())
}

#[tokio::test]
async fn trash_and_temp_files_are_not_searched() -> T {
    let s = fixture();
    for path in [".trash/2026-10-23/n.md", "a/.devbox-tmp-1/n.md"] {
        s.index_note(path, "needle", "needle").await?;
    }
    s.index_note("needle.md", "needle", "needle").await?;
    let p = s.project("p");
    for rel in [
        ".trash/needle.rs",
        "a/.devbox-tmp-1/needle.rs",
        "src/needle.rs",
    ] {
        write(&p.join(rel), "needle\n");
    }
    let chunks = s
        .run(q("needle", &[Scope::Notes, Scope::Files, Scope::Code]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Notes),
        [("vault".into(), "needle.md".into())]
    );
    assert_eq!(
        found(&chunks, Scope::Files),
        [
            ("project:p".into(), "src/needle.rs".into()),
            ("vault".into(), "needle.md".into())
        ]
    );
    assert_eq!(
        found(&chunks, Scope::Code),
        [("project:p".into(), "src/needle.rs".into())]
    );
    Ok(())
}

#[tokio::test]
async fn private_folders_inside_a_project_are_not_searched() -> T {
    let s = fixture_with(
        SearchSettings::default(),
        files::GitConfig::default(),
        |base| vec![base.join("p/data")],
    );
    let p = s.project("p");
    write(&p.join("data/needle.json"), "needle\n");
    write(&p.join("src/needle.rs"), "needle\n");
    let chunks = s
        .run(q("needle", &[Scope::Files, Scope::Code]))
        .await
        .map_err(|e| e.to_string())?;
    let want = [("project:p".to_string(), "src/needle.rs".to_string())];
    assert_eq!(found(&chunks, Scope::Files), want);
    assert_eq!(found(&chunks, Scope::Code), want);
    Ok(())
}

#[tokio::test]
async fn saved_searches_round_trip_and_are_bounded() -> T {
    let s = fixture();
    let saved = s
        .svc
        .save(SaveSearch {
            name: "내 검색".into(),
            query: q("needle", &[Scope::Notes]),
        })
        .await
        .map_err(fail)?;
    let list = s.svc.saved(NoParams {}).await.map_err(fail)?;
    assert_eq!(list.rev, saved.rev);
    assert_eq!(list.items.len(), 1);
    assert_eq!(
        (list.items[0].id.as_str(), list.items[0].name.as_str()),
        (saved.id.as_str(), "내 검색")
    );
    assert_eq!(list.items[0].query, q("needle", &[Scope::Notes]));
    s.svc
        .unsave(SavedId {
            id: saved.id.clone(),
        })
        .await
        .map_err(fail)?;
    assert!(
        s.svc
            .saved(NoParams {})
            .await
            .map_err(fail)?
            .items
            .is_empty()
    );
    assert_eq!(
        s.svc.unsave(SavedId { id: saved.id }).await.map_err(fail),
        Err(SearchError::NotFound)
    );
    for (name, query) in [
        ("", q("x", &[Scope::Notes])),
        ("a\nb", q("x", &[Scope::Notes])),
        (&"가".repeat(MAX_NAME_CHARS + 1), q("x", &[Scope::Notes])),
        (
            "ok",
            SearchQuery {
                limit: 0,
                ..q("x", &[Scope::Notes])
            },
        ),
        ("ok", q("", &[Scope::Notes])),
    ] {
        let r = s
            .svc
            .save(SaveSearch {
                name: name.into(),
                query,
            })
            .await
            .map_err(fail);
        assert_eq!(r.map(|_| ()), Err(SearchError::InvalidInput), "{name:?}");
    }
    for i in 0..MAX_SAVED {
        s.svc
            .save(SaveSearch {
                name: format!("s{i}"),
                query: q("x", &[Scope::Notes]),
            })
            .await
            .map_err(fail)?;
    }
    let over = s
        .svc
        .save(SaveSearch {
            name: "over".into(),
            query: q("x", &[Scope::Notes]),
        })
        .await
        .map_err(fail);
    assert_eq!(over.map(|_| ()), Err(SearchError::InvalidInput));
    assert_eq!(
        s.svc.saved(NoParams {}).await.map_err(fail)?.items.len(),
        MAX_SAVED
    );
    Ok(())
}

#[tokio::test]
async fn file_listing_stops_when_the_query_is_cancelled() {
    let t = tempfile::tempdir().expect("fixture");
    let git = files::GitConfig {
        program: script(&t.path().join("git"), "sleep 1"),
        ..files::GitConfig::default()
    };
    let s = fixture_with(SearchSettings::default(), git, |_| Vec::new());
    for id in ["a", "b", "c"] {
        s.project(id);
    }
    let cancel = tokio_util::sync::CancellationToken::new();
    let (tx, _rx) = tokio::sync::mpsc::channel(16);
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        stop.cancel();
    });
    let started = std::time::Instant::now();
    s.svc
        .run(q("x", &[Scope::Files]), cancel, tx)
        .await
        .map_err(fail)
        .expect("run");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1800),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn notes_disabled_blocks_search_notes_and_omits_stale_vault_hits_from_query() -> T {
    let s = fixture();
    let p = s.project("p1");
    write(&p.join("needle.rs"), "fn needle() {}\n");
    s.index_note("needle.md", "needle", "stale note body needle")
        .await?;

    let list = s.projects.clone();
    let roots: ProjectRoots = std::sync::Arc::new(move || {
        let list = list.lock().expect("fixture projects").clone();
        Box::pin(async move { Some(list) })
    });
    let mut cfg = SearchConfig::new(
        SearchSettings::default(),
        s.index.clone(),
        s.db.clone(),
        s.hub.clone(),
        roots,
    );
    cfg.notes_enabled = false;
    let svc = SearchService::new(cfg).expect("disabled search");
    assert!(matches!(
        svc.notes(NotesQuery {
            text: "needle".into(),
            limit: 10,
        })
        .await,
        Err(devbox_protocol::Fail::Domain(SearchError::NotesDisabled))
    ));

    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    svc.run(
        q("needle", &[Scope::Notes, Scope::Files]),
        tokio_util::sync::CancellationToken::new(),
        tx,
    )
    .await
    .map_err(fail)?;
    let mut hits = Vec::new();
    while let Some(chunk) = rx.recv().await {
        hits.extend(chunk.items);
    }
    assert!(hits.iter().all(|h| h.root != "vault"), "{hits:?}");
    assert!(hits.iter().any(|h| h.path == "needle.rs"), "{hits:?}");
    Ok(())
}

#[tokio::test]
async fn replay_survives_exit_between_schema_commit_and_service_start() -> T {
    let mut s = fixture();
    s.svc.retain(Vec::new(), true).await;
    s.index
        .ensure_domain("search", 1, "CREATE TABLE search_old(id INTEGER);")?;
    // Simulate process exit as soon as the new schema transaction commits.
    assert!(
        s.index
            .ensure_domain("search", crate::fts::SCHEMA_VERSION, SEARCH_SCHEMA)?
    );
    assert!(!s.base.join("search-reindex").exists());
    s.reopen();
    assert!(s.svc.rebuilt(), "no file marker exists after this crash");
    s.svc.retain(Vec::new(), true).await;
    s.reopen();
    assert!(!s.svc.rebuilt(), "a clean empty feed must also finish");
    Ok(())
}

#[tokio::test]
async fn replay_requires_every_indexable_path_in_the_final_list() -> T {
    let mut s = fixture();
    let paths = vec!["a.md".into(), "b.md".into(), ".trash/skip.md".into()];
    s.index_note("a.md", "memo", "서버API").await?;
    s.svc.retain(paths.clone(), true).await;
    std::fs::remove_file(s.base.join("search-reindex"))?;
    s.reopen();
    assert!(s.svc.rebuilt(), "the second note has not arrived yet");
    s.index_note("a.md", "memo", "서버API").await?;
    assert_eq!(s.svc.rev(), 0, "keep rows from the interrupted feed");
    s.index_note("b.md", "memo", "서버API").await?;
    s.svc.retain(paths, true).await;
    s.reopen();
    assert!(!s.svc.rebuilt());
    assert_eq!(s.notes("서버API", 10).await?.items.len(), 2);
    Ok(())
}

#[tokio::test]
async fn replay_keeps_database_state_after_failed_batches_or_retain() -> T {
    use std::sync::atomic::Ordering::SeqCst;
    for fail_retain in [false, true] {
        let mut s = fixture();
        s.index_note("a.md", "memo", "서버API").await?;
        // Existing rows cannot prove their latest updates were received.
        s.index_note("b.md", "memo", "old content").await?;
        s.svc.s.fail_writes.store(!fail_retain, SeqCst);
        s.index_note("b.md", "memo", "서버API").await?;
        s.svc.s.fail_writes.store(fail_retain, SeqCst);
        s.svc.retain(vec!["a.md".into(), "b.md".into()], true).await;
        // Failures keep the file marker, but the database alone must also suffice.
        std::fs::remove_file(s.base.join("search-reindex"))?;
        s.reopen();
        assert!(s.svc.rebuilt(), "failed retain: {fail_retain}");
        s.index_note("b.md", "memo", "서버API").await?;
        s.svc.retain(vec!["a.md".into(), "b.md".into()], true).await;
        s.reopen();
        assert!(!s.svc.rebuilt());
        assert_eq!(s.notes("서버API", 10).await?.items.len(), 2);
    }
    Ok(())
}

#[tokio::test]
async fn replay_completion_and_pruning_roll_back_together() -> T {
    let mut s = fixture();
    s.index_note("gone.md", "memo", "서버API").await?;
    s.index
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER search_reject_completion BEFORE DELETE ON search_replay
             BEGIN SELECT RAISE(ABORT, 'test'); END;",
            )
        })
        .await?;
    s.svc.retain(Vec::new(), true).await;
    assert_eq!(s.notes("서버API", 10).await?.items.len(), 1);
    std::fs::remove_file(s.base.join("search-reindex"))?;
    s.index
        .write(|tx| tx.execute_batch("DROP TRIGGER search_reject_completion"))
        .await?;
    s.reopen();
    assert!(s.svc.rebuilt());
    s.svc.retain(Vec::new(), true).await;
    s.reopen();
    assert!(!s.svc.rebuilt());
    assert!(s.notes("서버API", 10).await?.items.is_empty());
    Ok(())
}

#[tokio::test]
async fn partial_replay_prunes_once_and_only_completion_clears_the_file_marker() -> T {
    let mut s = fixture();
    s.index_note("gone.md", "old", "서버API").await?;
    s.svc.retain(vec!["gone.md".into()], true).await;
    let marker = s.base.join("search-reindex");
    std::fs::write(&marker, b"")?;
    s.reopen();
    assert!(s.svc.rebuilt());
    s.svc.retain(Vec::new(), false).await;
    assert!(s.notes("서버API", 10).await?.items.is_empty());
    assert_eq!(s.svc.rev(), 1);
    s.svc.retain(Vec::new(), false).await;
    assert!(marker.is_file());
    assert_eq!(s.svc.rev(), 1);
    s.svc.retain(Vec::new(), true).await;
    assert!(!marker.exists());
    assert_eq!(s.svc.rev(), 1);
    s.reopen();
    assert!(!s.svc.rebuilt());
    Ok(())
}
