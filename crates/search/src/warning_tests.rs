use crate::fixture::*;
use crate::*;

fn issues(chunks: &[SearchChunk], scope: Scope) -> Vec<SearchWarning> {
    chunks
        .iter()
        .filter(|chunk| chunk.scope == scope)
        .flat_map(|chunk| chunk.warnings.iter().copied())
        .collect()
}

#[tokio::test]
async fn scope_warning_for_disabled_notes_is_limited_to_vault_searches() -> T {
    let mut s = fixture();
    s.index_note("needle.md", "needle", "needle").await?;
    write(&s.project("here").join("needle.rs"), "needle\n");
    std::sync::Arc::get_mut(&mut s.svc.s)
        .expect("owned fixture")
        .notes_enabled = false;
    let mut query = q("needle", &[Scope::Notes, Scope::Files, Scope::Code]);
    let global = s.run(query.clone()).await.map_err(|e| e.to_string())?;
    for scope in [Scope::Notes, Scope::Files] {
        assert_eq!(
            serde_json::to_string(&issues(&global, scope))?,
            r#"["notesDisabled"]"#
        );
    }
    assert!(found(&global, Scope::Notes).is_empty());
    assert!(issues(&global, Scope::Code).is_empty());
    for scope in [Scope::Files, Scope::Code] {
        assert_eq!(
            found(&global, scope),
            [("project:here".into(), "needle.rs".into())]
        );
    }
    query.project_ids = Some(vec!["here".into()]);
    let scoped = s.run(query).await.map_err(|e| e.to_string())?;
    assert_eq!(issues(&scoped, Scope::Notes), issues(&global, Scope::Notes));
    assert!(issues(&scoped, Scope::Files).is_empty());
    assert!(scoped.last().is_some_and(|c| c.done));
    Ok(())
}

#[tokio::test]
async fn scope_warning_for_project_list_retry_clears_only_the_recovered_scope() -> T {
    let mut s = fixture();
    write(&s.project("here").join("needle.rs"), "needle\n");
    let inner = std::sync::Arc::get_mut(&mut s.svc.s).expect("owned fixture");
    inner.notes_enabled = false;
    let available = inner.projects.clone();
    inner.projects = std::sync::Arc::new(|| Box::pin(async { None }));
    let query = q("needle", &[Scope::Files, Scope::Code]);
    let failed = s.run(query.clone()).await.map_err(|e| e.to_string())?;
    assert_eq!(
        issues(&failed, Scope::Files),
        [
            SearchWarning::NotesDisabled,
            SearchWarning::ProjectsUnavailable
        ]
    );
    assert_eq!(
        issues(&failed, Scope::Code),
        [SearchWarning::ProjectsUnavailable]
    );
    assert!(failed.iter().all(|c| c.items.is_empty() && !c.truncated));

    std::sync::Arc::get_mut(&mut s.svc.s)
        .expect("owned fixture")
        .projects = available;
    let retry = s.run(query).await.map_err(|e| e.to_string())?;
    assert_eq!(issues(&retry, Scope::Files), [SearchWarning::NotesDisabled]);
    assert!(issues(&retry, Scope::Code).is_empty());
    for scope in [Scope::Files, Scope::Code] {
        assert_eq!(
            found(&retry, scope),
            [("project:here".into(), "needle.rs".into())]
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_index_is_not_an_empty_search_and_other_results_survive() -> T {
    let s = fixture();
    s.index_note("needle.md", "needle", "needle").await?;
    write(&s.project("ok").join("needle.rs"), "needle\n");
    let request = q("needle", &[Scope::Notes, Scope::Files, Scope::Code]);
    let before = s.run(request.clone()).await.map_err(|e| e.to_string())?;
    assert!(before.iter().all(|c| {
        serde_json::to_value(c)
            .expect("chunk")
            .get("warnings")
            .is_none()
    }));
    s.index
        .write(|tx| tx.execute_batch("ALTER TABLE search_docs RENAME TO temporarily_absent"))
        .await?;
    let failed = s.run(request.clone()).await.map_err(|e| e.to_string())?;
    assert_eq!(
        issues(&failed, Scope::Notes),
        [SearchWarning::IndexUnavailable]
    );
    assert_eq!(
        issues(&failed, Scope::Files),
        [SearchWarning::IndexUnavailable]
    );
    assert!(issues(&failed, Scope::Code).is_empty());
    assert!(failed.last().is_some_and(|c| c.done));
    assert!(failed.iter().all(|c| !c.truncated));
    for scope in [Scope::Code, Scope::Files] {
        assert_eq!(
            found(&failed, scope),
            [("project:ok".into(), "needle.rs".into())]
        );
    }
    s.index
        .write(|tx| tx.execute_batch("ALTER TABLE temporarily_absent RENAME TO search_docs"))
        .await?;
    assert_eq!(s.run(request).await.map_err(|e| e.to_string())?, before);
    Ok(())
}

#[tokio::test]
async fn unavailable_project_is_independent_of_truncation_and_recovers_on_retry() -> T {
    let s = fixture();
    let missing = s.project("gone");
    std::fs::remove_dir(&missing)?;
    let live = s.project("ready");
    for i in 0..60 {
        write(&live.join(format!("needle{i}.rs")), "needle\n");
    }
    let mut request = q("needle", &[Scope::Files, Scope::Code]);
    request.limit = 51;
    let failed = s.run(request.clone()).await.map_err(|e| e.to_string())?;
    assert_eq!(
        issues(&failed, Scope::Files),
        [SearchWarning::ListingUnavailable]
    );
    assert_eq!(
        issues(&failed, Scope::Code),
        [SearchWarning::ScanIncomplete]
    );
    for scope in [Scope::Code, Scope::Files] {
        assert_eq!(found(&failed, scope).len(), 51);
        let end = failed
            .iter()
            .rfind(|c| c.scope == scope)
            .expect("last chunk");
        assert!(end.truncated && !end.warnings.is_empty());
    }
    write(&missing.join("needle.rs"), "needle");
    request.limit = 100;
    let restored = s.run(request).await.map_err(|e| e.to_string())?;
    assert!(
        restored
            .iter()
            .all(|c| c.warnings.is_empty() && !c.truncated)
    );
    assert_eq!(found(&restored, Scope::Files).len(), 61);
    assert_eq!(found(&restored, Scope::Code).len(), 61);
    Ok(())
}

#[tokio::test]
async fn git_listing_failure_keeps_other_hits_and_recovers_on_retry() -> T {
    let s = fixture();
    let repo = s.project("broken");
    git(&repo, &["init", "-q"]);
    let index = repo.join(".git/index");
    write(&index, "corrupt");
    std::fs::File::create(repo.join("needle-large.rs"))?.set_len(code::MAX_FILE_BYTES + 1)?;
    write(&repo.join("needle.rs"), "ok");
    write(&s.project("plain").join("needle.rs"), "ok");
    let request = q("needle-large", &[Scope::Files]);
    let empty = s.run(request.clone()).await.map_err(|e| e.to_string())?;
    assert!(found(&empty, Scope::Files).is_empty());
    assert_eq!(
        issues(&empty, Scope::Files),
        [SearchWarning::ListingUnavailable]
    );
    let partial = s
        .run(q("needle", &[Scope::Files]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&partial, Scope::Files),
        [
            ("project:broken".into(), "needle.rs".into()),
            ("project:plain".into(), "needle.rs".into())
        ]
    );
    assert_eq!(issues(&partial, Scope::Files), issues(&empty, Scope::Files));
    assert!(partial.iter().all(|chunk| !chunk.truncated));
    std::fs::remove_file(index)?;
    let retry = s.run(request).await.map_err(|e| e.to_string())?;
    assert!(issues(&retry, Scope::Files).is_empty());
    assert_eq!(
        found(&retry, Scope::Files),
        [("project:broken".into(), "needle-large.rs".into())]
    );
    Ok(())
}

#[tokio::test]
async fn git_listing_spawn_failure_distinguishes_nested_worktrees_from_plain_folders() -> T {
    let t = tempfile::tempdir()?;
    let config = files::GitConfig {
        program: t.path().join("missing-git"),
        ..Default::default()
    };
    let s = fixture_with(SearchSettings::default(), config, |_| vec![]);
    let plain = s.project("plain");
    write(&plain.join("needle.rs"), "ok");
    let request = q("needle", &[Scope::Files]);
    let normal = s.run(request.clone()).await.map_err(|e| e.to_string())?;
    assert!(issues(&normal, Scope::Files).is_empty());
    let nested = s.project("tree/src");
    git(
        &s.base.join("tree"),
        &["init", "-q", "--separate-git-dir=../meta"],
    );
    write(&nested.join("needle.rs"), "ok");
    let partial = s.run(request).await.map_err(|e| e.to_string())?;
    assert_eq!(found(&partial, Scope::Files).len(), 2);
    assert_eq!(
        issues(&partial, Scope::Files),
        [SearchWarning::ListingUnavailable]
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_ignore_rule_marks_the_scan_but_keeps_readable_files() -> T {
    let s = fixture();
    let live = s.project("partial");
    write(&live.join(".ignore"), b"[z-a]\n");
    write(&live.join("note.rs"), "needle\n");
    let chunks = s
        .run(q("needle", &[Scope::Code]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Code),
        [("project:partial".into(), "note.rs".into())]
    );
    assert_eq!(
        issues(&chunks, Scope::Code),
        [SearchWarning::ScanIncomplete]
    );
    Ok(())
}

#[tokio::test]
async fn file_names_can_report_index_and_project_failures_together() -> T {
    let s = fixture();
    s.index_note("ok.md", "needle", "needle").await?;
    s.index
        .write(|tx| tx.execute_batch("ALTER TABLE search_docs RENAME TO temporarily_absent"))
        .await?;
    for name in ["gone", "also-gone"] {
        std::fs::remove_dir(s.project(name))?;
    }
    write(&s.project("here").join("needle.md"), "needle\n");
    let chunks = s
        .run(q("needle", &[Scope::Files]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Files),
        [("project:here".into(), "needle.md".into())]
    );
    assert_eq!(
        issues(&chunks, Scope::Files),
        [
            SearchWarning::IndexUnavailable,
            SearchWarning::ListingUnavailable
        ]
    );
    assert!(chunks.last().is_some_and(|c| c.done && !c.truncated));
    assert!(chunks.iter().all(|c| {
        !serde_json::to_string(c)
            .expect("response")
            .contains("temporarily_absent")
    }));
    Ok(())
}
