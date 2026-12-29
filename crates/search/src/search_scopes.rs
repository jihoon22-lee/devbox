//! Partial results and warnings belong to the scope that produced them.
use super::*;

impl SearchService {
    pub(super) async fn notes_scope(
        &self,
        p: &Prepared,
        cancel: &CancellationToken,
        chunks: &Chunks,
        last: bool,
    ) -> bool {
        if !self.s.notes_enabled {
            return chunks
                .whole(
                    Scope::Notes,
                    Vec::new(),
                    false,
                    last,
                    &[SearchWarning::NotesDisabled],
                )
                .await;
        }
        let Ok(mode) = Self::mode(&p.text, &p.matcher, p.regex, p.case_sensitive) else {
            return chunks
                .whole(
                    Scope::Notes,
                    Vec::new(),
                    false,
                    last,
                    &[SearchWarning::ScanIncomplete],
                )
                .await;
        };
        let (hits, truncated) = match self.s.notes.search(mode, p.limit, cancel.clone()).await {
            Ok(found) => found,
            Err(_) => {
                tracing::warn!("search note index read failed");
                return !cancel.is_cancelled()
                    && chunks
                        .whole(
                            Scope::Notes,
                            Vec::new(),
                            false,
                            last,
                            &[SearchWarning::IndexUnavailable],
                        )
                        .await;
            }
        };
        let items = hits
            .into_iter()
            .map(|h| SearchHit {
                root: "vault".into(),
                path: h.path,
                title: Some(h.title),
                line: None,
                snippet: h.snippet,
                ranges_utf16: h.ranges_utf16,
                title_ranges_utf16: h.title_ranges_utf16,
                found: h.found,
                column_utf16: None,
            })
            .collect();
        !cancel.is_cancelled()
            && chunks
                .whole(Scope::Notes, items, truncated, last, &[])
                .await
    }

    pub(super) async fn files_scope(
        &self,
        p: &Prepared,
        cancel: &CancellationToken,
        chunks: &Chunks,
        last: bool,
    ) -> bool {
        let mut listings = Vec::new();
        let mut warnings = Vec::new();
        if p.include_vault_paths && !self.s.notes_enabled {
            warnings.push(SearchWarning::NotesDisabled);
        } else if p.include_vault_paths {
            match self.s.notes.paths().await {
                Ok(paths) => listings.push((
                    String::from("vault"),
                    crate::files::Listing {
                        names: Arc::new(paths),
                        ..Default::default()
                    },
                )),
                Err(_) => warnings.push(SearchWarning::IndexUnavailable),
            }
        }
        let mut truncated = false;
        if p.roots.is_none() {
            warnings.push(SearchWarning::ProjectsUnavailable);
        }
        for root in p.roots.as_deref().unwrap_or_default() {
            // Each listing may run `git` for up to its timeout; a closed stream stops here.
            if cancel.is_cancelled() {
                return false;
            }
            let Some(listing) = self
                .s
                .files
                .list_cancellable(
                    &root.path,
                    &self.s.settings.exclude,
                    &self.s.private,
                    cancel,
                )
                .await
            else {
                return false;
            };
            if listing.failed && !warnings.contains(&SearchWarning::ListingUnavailable) {
                warnings.push(SearchWarning::ListingUnavailable);
            }
            truncated |= listing.truncated;
            let id = format!("project:{}", root.id);
            listings.push((id, listing));
        }
        // Scoring 100,000 names takes a while: off the async threads, and cancellable.
        let (text, matcher, cancel) = (
            p.text.clone(),
            p.regex.then(|| p.matcher.clone()),
            cancel.clone(),
        );
        let (case_sensitive, limit) = (p.case_sensitive, p.limit);
        let ranked = tokio::task::spawn_blocking(move || {
            let candidates = listings.iter().flat_map(|(root, names)| names.paths(root));
            let ranked = crate::files::rank(
                &text,
                matcher.as_ref(),
                candidates,
                case_sensitive,
                limit,
                &cancel,
            );
            (!cancel.is_cancelled()).then_some(ranked)
        })
        .await;
        let (items, cut) = match ranked {
            Ok(Some(found)) => found,
            Ok(None) => return false,
            Err(_) => {
                warnings.push(SearchWarning::ScanIncomplete);
                (Vec::new(), false)
            }
        };
        chunks
            .whole(Scope::Files, items, truncated || cut, last, &warnings)
            .await
    }

    pub(super) async fn code_scope(
        &self,
        p: &Prepared,
        cancel: &CancellationToken,
        chunks: &Chunks,
        last: bool,
    ) -> bool {
        let Some(roots) = &p.roots else {
            return chunks
                .send(
                    Scope::Code,
                    Vec::new(),
                    false,
                    last,
                    &[SearchWarning::ProjectsUnavailable],
                )
                .await;
        };
        let roots = roots
            .iter()
            .map(|r| CodeRoot {
                root: format!("project:{}", r.id),
                path: r.path.clone(),
            })
            .collect();
        let (mut rx, walk) = self.walk(roots, p.matcher.clone(), p.limit, cancel.clone());
        while let Some(items) = rx.recv().await {
            if !chunks.send(Scope::Code, items, false, false, &[]).await {
                cancel.cancel();
                return false;
            }
        }
        let outcome = walk.await.unwrap_or(crate::code::Outcome {
            truncated: false,
            incomplete: true,
        });
        let warnings = outcome.incomplete.then_some(SearchWarning::ScanIncomplete);
        !cancel.is_cancelled()
            && chunks
                .send(
                    Scope::Code,
                    Vec::new(),
                    outcome.truncated,
                    last,
                    warnings.as_slice(),
                )
                .await
    }
}
