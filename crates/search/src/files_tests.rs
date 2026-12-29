use crate::files::{self, FileNames, GitConfig, Listed, ls_files, score};
use crate::fixture::*;
use crate::*;
use std::time::{Duration, Instant};

#[tokio::test]
async fn blank_title_note_is_found_by_file_name() -> T {
    let s = fixture();
    // The notes index gives a blank title the file name (AR-F10); the path is the vault path.
    s.index_note("ideas/idea.md", "idea", "---\ntitle: \"\"\n---\n")
        .await?;
    s.index_note("other.md", "other", "body").await?;
    let chunks = s
        .run(q("idea", &[Scope::Files]))
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        found(&chunks, Scope::Files),
        [("vault".to_string(), "ideas/idea.md".to_string())]
    );
    let hit = &chunks[0].items[0];
    assert_eq!(hl(&hit.snippet, hit.ranges_utf16[0]), "idea", "{hit:?}");
    Ok(())
}

#[test]
fn fuzzy_score_prefers_substrings_and_word_starts() {
    let s = |q: &str, p: &str| score(q, p, false).map(|(n, _)| n);
    assert!(s("search", "docs/search-notes.md") > s("search", "assets/s_e_a_r_c_h.png"));
    assert!(s("sn", "docs/search-notes.md") > s("sn", "docs/assign.md"));
    assert!(s("idea", "idea.md") > s("idea", "ideas/long/idea-old.txt"));
    assert_eq!(s("zz", "src/main.rs"), None);
    assert_eq!(
        score("IDEA", "notes/idea.md", false).map(|(_, r)| r),
        Some(vec![(6, 10)])
    );
    assert_eq!(score("IDEA", "notes/idea.md", true), None, "case-sensitive");
}

#[test]
fn fuzzy_score_only_prefers_word_starts_that_allow_the_remaining_query() {
    let ranges = |query: &str, path: &str| score(query, path, false).map(|x| x.1);
    assert_eq!(ranges("ame", "README.md"), Some(vec![(2, 3), (4, 6)]));
    assert_eq!(ranges(" a M e ", "🚀README.md"), Some(vec![(4, 5), (6, 8)]));
    assert_eq!(
        ranges("가나다", "😀가_나_다.나"),
        Some(vec![(2, 3), (4, 5), (6, 7)])
    );
    assert_eq!(
        ranges("abc", "xa_a_B_c.a"),
        Some(vec![(3, 4), (5, 6), (7, 8)])
    );
    assert_eq!(
        ranges("aaab", "axaxaxb.a"),
        Some(vec![(0, 1), (2, 3), (4, 5), (6, 7)])
    );
    assert_eq!(ranges("aaab", "axa.b"), None);
    assert_eq!(ranges("  ", "abc"), None);
    assert_eq!(score("ame", "README.md", true), None);
}

#[test]
fn fuzzy_score_agrees_with_an_independent_subsequence_oracle() {
    let mut wrong = 0;
    let mut checked = 0;
    for mut code in 0..4usize.pow(6) {
        let mut path = String::new();
        for _ in 0..6 {
            path.push(['a', 'B', 'b', '_'][code % 4]);
            code /= 4;
        }
        for query in ["aaa", "aab", "aba", "abb", "baa", "bab", "bba", "bbb"] {
            let mut haystack = path.bytes().map(|b| b.to_ascii_lowercase());
            let exists = query.bytes().all(|c| haystack.any(|x| x == c));
            let found = score(query, &path, false);
            checked += 1;
            wrong += usize::from(exists != found.is_some());
            if let Some((_, ranges)) = found {
                let highlight: String = ranges
                    .iter()
                    .map(|&(from, to)| &path[from as usize..to as usize])
                    .collect();
                assert_eq!(highlight.to_ascii_lowercase(), query);
            }
        }
    }
    assert_eq!(wrong, 0, "{wrong} mismatches in {checked} combinations");
}

#[test]
fn fuzzy_score_favors_a_filename_prefix_and_a_compact_basename_match() {
    let value = |q: &str, p: &str| score(q, p, false).expect("valid match").0;
    assert!(
        value("search", "app/src/features/editor/SearchPanel.tsx")
            > value("search", "src/QuickSearch.tsx")
    );
    assert!(
        value("fc", "deep/project/src/features/forms/FormChooser.tsx")
            > value("fc", "fast/code.rs")
    );
    assert!(value("abc", "src/a_b_c.rs") > value("abc", "src/a_verylong_b_other_c.rs"));
    let (_, hit) = score("rd", "repo/docs/src/ReadData.ts", false).expect("basename");
    assert_eq!(hit, [(14, 15), (18, 19)]);
}

#[test]
fn fuzzy_score_caps_long_interior_gaps_across_the_whole_basename() {
    let value = |q: &str, p: &str| score(q, p, false).expect("valid match").0;
    // Same gaps and path lengths, only the word boundaries differ.
    assert_eq!(value("abc", "axBxC") - value("abc", "axbxc"), 40);
    assert_eq!(value("abc", "axxBxxC") - value("abc", "axxbxxc"), 80);
    assert_eq!(
        value("abc", "axxxxBxxxxC") - value("abc", "axxxxbxxxxc"),
        160
    );
    assert_eq!(value("ab", "a/xxB") - value("ab", "a/xxb"), 20);
}

#[test]
fn fuzzy_overlapping_matches_keep_the_best_basename_and_prefer_a_literal_path() {
    let (_, ranges) = score("aba", "ababa/ABaba.ts", false).expect("overlapping matches");
    assert_eq!(ranges, [(6, 9)]);
    assert_eq!(
        score("aba", "ababa/ABaba.ts", true)
            .expect("case-sensitive")
            .1,
        [(8, 11)]
    );
    let (_, ranges) = score("🚀/a", "dir/🚀/app", false).expect("directory match");
    assert_eq!(ranges, [(4, 8)]);
    assert!(score("x", &"é".repeat(128), false).is_none());
}

#[test]
fn fuzzy_highlight_offsets_survive_non_bmp_letters_and_the_range_limit() {
    let (points, hit) = score("문제", "문서📁과제", false).expect("interior gap");
    assert_eq!(hit, [(0, 1), (5, 6)]);
    assert_eq!(
        points,
        score("문제", "문서함과제", false).expect("same gap").0
    );
    let (_, hit) = score("📁노트", "경로/📁노트.md", false).expect("unicode substring");
    assert_eq!(hit, [(3, 7)]);
    let (_, hit) = score("β다", "경로/😀Β_🚀다.txt", false).expect("unicode subsequence");
    assert_eq!(hit, [(5, 6), (9, 10)]);
    let (_, hit) = score(&"x".repeat(50), &"x_".repeat(50), true).expect("long subsequence");
    assert_eq!(hit.len(), crate::snippet::MAX_RANGES);
    assert_eq!(hit.last(), Some(&(62, 63)));
}

#[test]
fn spaced_queries_prefer_literal_paths_and_names_before_truncation() {
    let candidates: Vec<_> = (0..350).map(|i| format!("p{i}/readme.ts")).collect();
    let literal = "src/read me.ts";
    for query in ["read me.ts", "src/read me.ts", "  READ ME  "] {
        let paths = candidates.iter().map(String::as_str).chain([
            "src/readme.ts",
            "src/read me.tsx",
            literal,
        ]);
        let (hits, cut) = files::rank(
            query,
            None,
            paths.map(|path| ("root", path)),
            false,
            1,
            &tokio_util::sync::CancellationToken::new(),
        );
        assert!(cut);
        assert_eq!(hits[0].path, literal, "{query}");
    }
}

#[test]
fn spaced_queries_keep_exact_names_above_shorter_literals_and_compact_hits() {
    let query = "work list";
    let points = |path: &str| score(query, path, false).expect("match").0;
    let deep = "src/".repeat(80);
    assert!(points(&format!("{deep}work list")) > points("work list.md"));
    assert!(points(&format!("{deep}my work list.md")) > points("worklist"));
}

#[test]
fn spaced_queries_highlight_the_best_literal_span_in_utf16() {
    let path = "📦/설정　파일/🚀설정　파일.md";
    let (_, hit) = score("설정　파일", path, false).expect("basename substring");
    assert_eq!(hit, [(11, 16)]);
    let (_, hit) = score("A  A  B", "a  a  a  b", false).expect("overlapping prefix");
    assert_eq!(hit, [(3, 10)]);
    assert_eq!(score("A  A  B", "a  a  a  b", true), None);
}

#[test]
fn spaced_queries_keep_the_compact_fallback_and_range_limit() {
    for path in ["readme.ts", "src/ReadMe.ts", "Read_Me.ts", "read  me.ts"] {
        assert_eq!(score("read me", path, false), score("readme", path, false));
    }
    let compact = score("readme", "readme.ts", false).expect("compact");
    assert!(compact.0 > score("readme", "read me.ts", false).expect("fuzzy").0);
    let (_, hit) = score(&"x ".repeat(50), &"x_".repeat(50), true).expect("long subsequence");
    assert_eq!(hit.len(), crate::snippet::MAX_RANGES);
    assert_eq!(hit.last(), Some(&(62, 63)));
}

#[test]
fn rank_keeps_the_best_within_limit() {
    let candidates: Vec<_> = (0..10)
        .map(|i| ("vault".to_string(), format!("x{i}/note.md")))
        .chain([("vault".to_string(), "note.md".to_string())])
        .collect();
    let (hits, truncated) = files::rank(
        "note",
        None,
        candidates
            .iter()
            .map(|(root, path)| (root.as_str(), path.as_str())),
        false,
        3,
        &tokio_util::sync::CancellationToken::new(),
    );
    assert_eq!(hits.len(), 3);
    assert!(truncated);
    assert_eq!(hits[0].path, "note.md");
}

fn repo(base: &std::path::Path) -> std::path::PathBuf {
    let repo = base.join("repo");
    write(&repo.join("a.txt"), "a\n");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-qm", "init"]);
    repo
}

#[tokio::test]
async fn ls_files_runs_no_repository_fsmonitor_hook() {
    let t = tempfile::tempdir().expect("fixture");
    let repo = repo(t.path());
    let marker = t.path().join("MARK");
    let hook = script(
        &t.path().join("hook.sh"),
        &format!("touch '{}'\nexit 1", marker.display()),
    );
    git(
        &repo,
        &[
            "config",
            "core.fsmonitor",
            hook.to_str().expect("utf-8 path"),
        ],
    );
    let listed = ls_files(&GitConfig::default(), &repo).await;
    assert_eq!(listed, Listed::Files(vec!["a.txt".into()], false));
    assert!(!marker.exists(), "the repository's fsmonitor hook ran");
}

#[tokio::test]
async fn ls_files_is_time_and_size_bounded() {
    let t = tempfile::tempdir().expect("fixture");
    let dir = t.path();
    let slow = GitConfig {
        program: script(&dir.join("slow"), "sleep 5"),
        timeout: Duration::from_millis(200),
        ..GitConfig::default()
    };
    let started = Instant::now();
    assert_eq!(ls_files(&slow, dir).await, Listed::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );

    let many = GitConfig {
        program: script(
            &dir.join("many"),
            "i=0; while [ $i -lt 1000 ]; do printf 'f%d\\0' $i; i=$((i+1)); done",
        ),
        max_files: 10,
        ..GitConfig::default()
    };
    match ls_files(&many, dir).await {
        Listed::Files(names, truncated) => assert_eq!((names.len(), truncated), (10, true)),
        other => panic!("{other:?}"),
    }
    let wide = GitConfig {
        program: script(
            &dir.join("wide"),
            "head -c 300000 /dev/zero | tr '\\0' 'a'; printf '\\0b\\0'",
        ),
        max_output: 1000,
        ..GitConfig::default()
    };
    match ls_files(&wide, dir).await {
        Listed::Files(names, truncated) => {
            assert!(truncated && names.len() <= 1, "{}", names.len())
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn file_names_skip_hidden_internal_excluded_and_private_and_walk_non_git_folders() {
    let t = tempfile::tempdir().expect("fixture");
    let repo = t.path().join("repo");
    for rel in [
        ".env",
        ".github/ci.yml",
        "dist/a.js",
        "data/x.db",
        "src/ok.rs",
    ] {
        write(&repo.join(rel), "x\n");
    }
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "init"]);
    let names = FileNames::new(GitConfig::default());
    let listing = names
        .list(&repo, &["**/dist/**".into()], &[repo.join("data")])
        .await;
    assert_eq!(*listing.names, ["src/ok.rs"]);

    let plain = t.path().join("plain");
    for rel in [".secret", "b/c.txt", ".trash/d.md"] {
        write(&plain.join(rel), "x\n");
    }
    let listing = names.list(&plain, &[], &[]).await;
    assert_eq!(
        *listing.names,
        ["b/c.txt"],
        "a folder without Git is walked"
    );
}

#[tokio::test]
async fn file_name_listing_is_cached_for_the_ttl() {
    let t = tempfile::tempdir().expect("fixture");
    let count = t.path().join("count");
    let git = GitConfig {
        program: script(
            &t.path().join("git"),
            &format!("echo x >> '{}'\nprintf 'a.txt\\0'", count.display()),
        ),
        ..GitConfig::default()
    };
    let calls = || {
        std::fs::read_to_string(&count)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    };
    let names = FileNames::new(git.clone());
    let first = names.list(t.path(), &[], &[]).await;
    let listing = names.list(t.path(), &[], &[]).await;
    assert!(std::sync::Arc::ptr_eq(&first.hints, &listing.hints));
    assert_eq!(first.hints.len(), first.names.len());
    assert_eq!(
        (calls(), listing.names.as_slice()),
        (1, ["a.txt".to_string()].as_slice())
    );
    let fresh = FileNames::new(GitConfig {
        ttl: Duration::ZERO,
        ..git
    });
    fresh.list(t.path(), &[], &[]).await;
    fresh.list(t.path(), &[], &[]).await;
    assert_eq!(calls(), 3);
    // A listing cannot carry old matches over to a new set of exclusions.
    let excluded = names.list(t.path(), &["a.txt".to_owned()], &[]).await;
    assert!(excluded.names.is_empty());
    let hidden = names.list(t.path(), &[], &[t.path().join("a.txt")]).await;
    assert!(hidden.names.is_empty());
}

#[tokio::test]
async fn folder_excludes_apply_to_git_file_names_like_code_search() {
    let t = tempfile::tempdir().expect("fixture");
    let repo = t.path().join("repo");
    for rel in ["dist/a.js", "build/b.js", "web/dist/c.js", "src/ok.js"] {
        write(&repo.join(rel), "needle\n");
    }
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "init"]);
    let exclude = ["dist/".to_string(), "build".to_string()];
    let names = FileNames::new(GitConfig::default());
    let listing = names.list(&repo, &exclude, &[]).await;
    assert_eq!(*listing.names, ["src/ok.js"]);
    let walked = crate::code::list(
        &repo,
        &exclude,
        &[],
        100,
        &tokio_util::sync::CancellationToken::new(),
    )
    .0;
    assert_eq!(walked, ["src/ok.js"], "code search excludes the same files");
}

#[test]
fn rank_stops_when_cancelled() {
    let candidates: Vec<(String, String)> = (0..200_000)
        .map(|i| ("vault".to_string(), format!("d{}/note{i}.md", i % 97)))
        .collect();
    let cancel = tokio_util::sync::CancellationToken::new();
    let paths = || {
        candidates
            .iter()
            .map(|(root, path)| (root.as_str(), path.as_str()))
    };
    let (hits, _) = files::rank("note", None, paths(), false, 10, &cancel);
    assert_eq!(hits.len(), 10, "control");
    cancel.cancel();
    let (hits, _) = files::rank("note", None, paths(), false, 10, &cancel);
    assert!(hits.is_empty(), "a cancelled ranking returns nothing");
}

#[tokio::test]
async fn ls_files_timeout_kills_the_whole_process_group() {
    let t = tempfile::tempdir().expect("fixture");
    let pid_file = t.path().join("child.pid");
    // The fake git leaves a background child holding no pipe of ours; only a
    // process-group kill reaches it.
    let git = GitConfig {
        program: script(
            &t.path().join("git"),
            &format!(
                "sleep 30 >/dev/null 2>&1 &\necho $! > '{}'\nsleep 30",
                pid_file.display()
            ),
        ),
        timeout: Duration::from_millis(300),
        ..GitConfig::default()
    };
    assert_eq!(ls_files(&git, t.path()).await, Listed::TimedOut);
    let pid = std::fs::read_to_string(&pid_file).expect("child pid");
    let stat = format!("/proc/{}/stat", pid.trim());
    let deadline = Instant::now() + Duration::from_secs(3);
    let alive = || {
        std::fs::read_to_string(&stat)
            .map(|s| {
                !s.split(") ")
                    .nth(1)
                    .is_some_and(|rest| rest.starts_with('Z'))
            })
            .unwrap_or(false)
    };
    while alive() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(), "the git helper's child survived");
}

#[tokio::test]
async fn file_name_listing_is_dropped_when_its_ttl_passes_and_listed_again_on_use() {
    let t = tempfile::tempdir().expect("fixture");
    let count = t.path().join("count");
    let names = FileNames::new(GitConfig {
        program: script(
            &t.path().join("git"),
            &format!("echo x >> '{}'\nprintf 'a.txt\\0'", count.display()),
        ),
        ttl: Duration::from_millis(300),
        ..GitConfig::default()
    });
    let started = Instant::now();
    let listing = names.list(t.path(), &[], &[]).await;
    // The cache holds the only other reference to the names.
    let cached = std::sync::Arc::downgrade(&listing.names);
    drop(listing);
    assert!(cached.upgrade().is_some(), "cached for the ttl");
    while cached.upgrade().is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the listing outlived its ttl without a search"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "dropped early"
    );
    let again = names.list(t.path(), &[], &[]).await;
    let calls = std::fs::read_to_string(&count).expect("call count");
    assert_eq!(
        (calls.lines().count(), again.names.as_slice()),
        (2, ["a.txt".to_string()].as_slice())
    );
}

#[tokio::test]
async fn ls_files_includes_untracked_non_ignored_and_deduplicates_intent_to_add() {
    let t = tempfile::tempdir().expect("fixture");
    let repo = repo(t.path());
    write(&repo.join(".gitignore"), "ignored.txt\n");
    write(&repo.join("untracked.rs"), "fn u() {}\n");
    write(&repo.join("intent.rs"), "fn i() {}\n");
    write(&repo.join("ignored.txt"), "secret\n");
    git(&repo, &["add", "-N", "intent.rs"]);
    let Listed::Files(mut names, truncated) = ls_files(&GitConfig::default(), &repo).await else {
        panic!("expected repo listing");
    };
    assert!(!truncated);
    names.sort();
    assert_eq!(
        names,
        vec![".gitignore", "a.txt", "intent.rs", "untracked.rs"]
    );
}

#[tokio::test]
async fn timed_out_file_listing_is_not_cached() {
    let t = tempfile::tempdir().expect("fixture");
    let count = t.path().join("count");
    let names = FileNames::new(GitConfig {
        program: script(
            &t.path().join("git"),
            &format!(
                "echo x >> '{0}'\nif [ \"$(wc -l < '{0}')\" -eq 1 ]; then sleep 2; fi\nprintf 'ok.rs\\0'",
                count.display()
            ),
        ),
        timeout: Duration::from_millis(150),
        ttl: Duration::from_secs(30),
        ..GitConfig::default()
    });
    let first = names.list(t.path(), &[], &[]).await;
    assert!(first.failed && !first.truncated && first.names.is_empty());
    let second = names.list(t.path(), &[], &[]).await;
    assert!(!second.failed && !second.truncated);
    assert_eq!(second.names.as_slice(), ["ok.rs".to_string()]);
}

#[tokio::test]
async fn a_failed_walk_is_not_an_empty_or_capped_listing_and_is_not_cached() {
    let t = tempfile::tempdir().expect("fixture");
    let root = t.path().join("missing");
    let names = FileNames::new(GitConfig {
        program: script(&t.path().join("git"), "exit 1"),
        max_files: 1,
        ..GitConfig::default()
    });
    let missing = names.list(&root, &[], &[]).await;
    assert!(missing.failed && !missing.truncated && missing.names.is_empty());
    write(&root.join("a.rs"), "ok");
    write(&root.join("b.rs"), "ok");
    let capped = names.list(&root, &[], &[]).await;
    assert!(!capped.failed && capped.truncated);
    assert_eq!(capped.names.as_slice(), ["a.rs"]);
    let empty = t.path().join("empty");
    std::fs::create_dir(&empty).expect("folder");
    let listed = names.list(&empty, &[], &[]).await;
    assert!(!listed.failed && !listed.truncated && listed.names.is_empty());
    let partial = t.path().join("partial");
    write(&partial.join(".ignore"), "[z-a]\n");
    write(&partial.join("visible.rs"), "ok");
    let broken = names.list(&partial, &[], &[]).await;
    assert!(broken.failed && !broken.truncated);
    assert_eq!(broken.names.as_slice(), ["visible.rs"]);
    write(&partial.join(".ignore"), "");
    assert!(!names.list(&partial, &[], &[]).await.failed);
}

#[tokio::test]
async fn cancelling_a_listing_does_not_wait_for_git_or_cache_its_output() {
    let t = tempfile::tempdir().expect("fixture");
    let marker = t.path().join("running");
    let program = script(
        &t.path().join("git"),
        &format!(
            "if [ ! -e '{0}' ]; then touch '{0}'; sleep 30; fi\nprintf 'ok.rs\\0'",
            marker.display()
        ),
    );
    let names = FileNames::new(GitConfig {
        program,
        timeout: Duration::from_secs(30),
        ..GitConfig::default()
    });
    let cancel = tokio_util::sync::CancellationToken::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        let cancel_when_launched = async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            cancel.cancel();
        };
        let (listing, ()) = tokio::join!(
            names.list_cancellable(t.path(), &[], &[], &cancel),
            cancel_when_launched
        );
        assert!(listing.is_none());
    })
    .await
    .expect("cancelled before timeout");
    let result = names.list(t.path(), &[], &[]).await;
    assert_eq!(result.names.as_slice(), ["ok.rs"]);
    assert!(!result.failed);
}
