use crate::files;
use tokio_util::sync::CancellationToken;

// Frozen before tuning from c06291eb. One directory followed by up to eight
// names per TSV row. No dependency on local git, project data or network.
pub(super) fn paths() -> Vec<String> {
    let mut names = Vec::new();
    for row in include_str!("../tests/fixtures/file-catalog.tsv").lines() {
        let mut fields = row.split('\t');
        let dir = fields.next().expect("directory");
        for name in fields {
            names.push(if dir == "." {
                name.to_owned()
            } else {
                format!("{dir}/{name}")
            });
        }
    }
    names
}

pub(super) fn ranked(paths: &[String], text: &str, limit: usize) -> (Vec<String>, bool) {
    let candidates = paths.iter().map(|p| ("root", p.as_str()));
    let (hits, cut) = files::rank(
        text,
        None,
        candidates,
        false,
        limit,
        &CancellationToken::new(),
    );
    (hits.into_iter().map(|hit| hit.path).collect(), cut)
}

#[test]
fn file_top_five_on_200_fixed_queries() {
    // 50 examples of each: word fragments, skipped letters, infix and prefix.
    // Each row gives one expected path, even when the query is ambiguous.
    let names = paths();
    assert_eq!(names.len(), 2247);
    let mut total = 0;
    let mut top_one = 0;
    let mut hits = 0;
    for row in include_str!("../tests/fixtures/file-queries.tsv").lines() {
        let mut fields = row.split('\t');
        let _kind = fields.next().expect("kind");
        let text = fields.next().expect("query");
        let expected = fields.next().expect("expected path");
        assert!(names.iter().any(|p| p == expected));
        let (top, _) = ranked(&names, text, 5);
        total += 1;
        let hit = top.iter().any(|p| p == expected);
        // Permit improvements only on the eight original misses.
        if !hit {
            assert!(
                [87, 143, 145, 159, 163, 176, 178, 187].contains(&total),
                "line {total}"
            );
        }
        top_one += usize::from(top.first().is_some_and(|p| p == expected));
        hits += usize::from(hit);
    }
    assert_eq!(total, 200);
    eprintln!("devbox-metric {}", serde_json::json!({"fileTop5": hits}));
    assert!(
        top_one >= 140,
        "only {top_one} of {total} labels ranked first"
    );
    assert!(
        hits >= 195,
        "only {hits} of {total} labels in the first five"
    );
}

#[test]
fn the_first_candidate_after_a_full_batch_can_still_win_a_tie() {
    let mut names: Vec<_> = (1..=64).map(|n| format!("src/{n:02}.rs")).collect();
    names.push("src/00.rs".to_owned());
    let (hits, cut) = ranked(&names, "src", 5);
    assert!(cut);
    assert_eq!(
        hits,
        [
            "src/00.rs",
            "src/01.rs",
            "src/02.rs",
            "src/03.rs",
            "src/04.rs"
        ]
    );
    let (all, cut) = ranked(&names, "src", names.len());
    assert!(!cut);
    assert_eq!(&all[..5], hits);
}

#[test]
fn file_initials_beat_a_shorter_name_with_a_long_interior_gap() {
    let names = ["session.rs", "src/features/editor/search_notes.rs"].map(String::from);
    let (hits, _) = ranked(&names, "sn", 2);
    assert_eq!(hits, ["src/features/editor/search_notes.rs", "session.rs"]);
}

#[test]
fn a_literal_folder_does_not_hide_initials_in_the_file_name() {
    for parent in ["aa/hc", "한글/hc", "aa/xx"] {
        let path = format!("{parent}/HTTPClient.rs");
        let names = [
            "hc.rs",
            "cache/ahc.rs",
            "cache/bhc.rs",
            "cache/chc.rs",
            "cache/dhc.rs",
            "cache/ehc.rs",
            &path,
        ]
        .map(String::from);
        let (hits, _) = ranked(&names, "hc", 5);
        assert_eq!(hits[0], "hc.rs");
        assert!(hits.contains(&path), "{path} missing from {hits:?}");
        assert_eq!(ranked(&names, " hc\t", 5).0, hits);
    }
}

#[test]
fn acronyms_can_find_initials_without_displacing_a_direct_name_or_losing_files() {
    let names = [
        "hc.rs",
        "cache/ahc.rs",
        "cache/bhc.rs",
        "cache/chc.rs",
        "cache/dhc.rs",
        "cache/ehc.rs",
        "network/HTTPClient.rs",
        "데이터/health_check.ts",
    ]
    .map(String::from);
    let (full, truncated) = ranked(&names, "hc", names.len());
    assert!(!truncated);
    assert_eq!(full[0], "hc.rs");
    assert!(
        full[..5]
            .iter()
            .any(|path| path.ends_with("/HTTPClient.rs"))
    );
    assert!(
        full[..5]
            .iter()
            .any(|path| path.ends_with("/health_check.ts"))
    );
    assert_eq!(
        full.iter().collect::<std::collections::HashSet<_>>().len(),
        names.len()
    );
    let mut reversed = names.clone();
    reversed.reverse();
    for n in 0..=names.len() {
        let (prefix, cut) = ranked(&reversed, "hc", n);
        assert_eq!(prefix, full[..n]);
        assert_eq!(cut, n < names.len());
    }
}

#[test]
fn one_missing_letter_and_typed_case_can_find_a_stem_beyond_the_score_cutoff() {
    let names = [
        "SER_CH_A.rs",
        "SER_CH_B.rs",
        "SER_CH_C.rs",
        "SER_CH_D.rs",
        "SER_CH_E.rs",
        "a/very/long/folder/containing/the/complete/filename/search.rs",
    ]
    .map(String::from);
    let (best, cut) = ranked(&names, "serch", 5);
    assert!(cut && best.contains(&names[5]));
    let matches = files::rank(
        "serch",
        None,
        names.iter().map(|s| ("x", s.as_str())),
        true,
        5,
        &CancellationToken::new(),
    )
    .0;
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].path, names[5]);
    let marked: String = matches[0]
        .ranges_utf16
        .iter()
        .map(|&(a, b)| &matches[0].path[a as usize..b as usize])
        .collect();
    assert_eq!(marked, "serch");
}

#[test]
fn regex_highlights_only_nonempty_matches_and_counts_utf16_on_the_final_hits() {
    let matcher = crate::compile("🚀|가|$", true, false).expect("pattern");
    let (hits, cut) = files::rank(
        "🚀|가|$",
        Some(&matcher),
        [("z", "other"), ("a", "📁/🚀_가.md")],
        false,
        1,
        &CancellationToken::new(),
    );
    assert!(!cut);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].ranges_utf16, [(3, 5), (6, 7)]);
}

#[test]
fn explicit_separator_completions_do_not_show_only_the_shortest_siblings() {
    let paths = [
        "task/route-a.json",
        "task/route-b.json",
        "task/route-c.json",
        "task/route-d.json",
        "task/route-e.json",
        "task/route-archive-session.json",
        "task/route-export-events.json",
    ]
    .map(String::from);
    let (all, cut) = ranked(&paths, "route-", paths.len());
    assert!(!cut);
    assert_eq!(all[..3], paths[..3]);
    assert!(all[..5].contains(&paths[5]) && all[..5].contains(&paths[6]));
    let mut reversed = paths.clone();
    reversed.reverse();
    for n in 1..=paths.len() {
        assert_eq!(ranked(&reversed, "route-", n).0, all[..n]);
    }
}

#[test]
fn a_compact_word_deep_in_the_project_can_displace_a_longer_completion() {
    let mut paths = [
        "preview.rs",
        "previewer.rs",
        "previewing.rs",
        "viewsheet.rs",
        "viewstate.rs",
        "panel_view.rs",
    ]
    .map(String::from);
    paths[5] = format!("{}panel_view.rs", "deep/".repeat(30));
    let (top, cut) = ranked(&paths, "view", 5);
    assert!(cut);
    assert_eq!(top[0], "viewsheet.rs");
    assert!(top.contains(&paths[5]));
}

#[test]
fn preserving_typed_case_can_promote_an_equally_compact_word() {
    let paths = [
        "StateA.rs",
        "StateB.rs",
        "StateC.rs",
        "StateD.rs",
        "StateE.rs",
        "module/submodule/stateF.rs",
    ]
    .map(String::from);
    let (top, cut) = ranked(&paths, "state", 5);
    assert!(cut);
    assert_eq!(top[0], paths[0]);
    assert!(top.contains(&paths[5]));
}

#[test]
fn cancelling_an_active_ranking_stops_before_consuming_the_next_batch() {
    let cancel = CancellationToken::new();
    let mut reads = 0;
    let rows = (0..1_000).map(|_| {
        reads += 1;
        if reads == 4 {
            cancel.cancel();
        }
        ("root", "notes/simpleName.txt")
    });
    let (hits, cut) = files::rank("sn", None, rows, false, 5, &cancel);
    assert!(hits.is_empty() && !cut);
    assert!(reads <= 68, "read {reads} candidates");
}

#[test]
fn a_bounded_ranking_keeps_the_same_prefix_across_limits_and_projects() {
    let paths: Vec<_> = (0..80)
        .map(|i| {
            let stem = match i % 4 {
                0 => format!("RowContent{i}"),
                1 => format!("search_results_{i}"),
                2 => format!("route-{i}"),
                _ => format!("가😀/runConfig{i}"),
            };
            format!("folder-{}/{stem}.rs", i % 7)
        })
        .collect();
    let token = CancellationToken::new();
    for query in ["rc", "row", "route-", "가😀", "folder-4/", ".rs"] {
        let entries = paths
            .iter()
            .enumerate()
            .map(|(i, s)| (if i % 2 == 0 { "first" } else { "last" }, s.as_str()));
        let (all, cut) = files::rank(query, None, entries.clone(), false, paths.len(), &token);
        assert!(!cut);
        for limit in [0, 1, 3, 4, 5, 6, 12, 31, 32, 33, 50, 80] {
            let (next, cut) = files::rank(query, None, entries.clone().rev(), false, limit, &token);
            assert_eq!(cut, all.len() > limit);
            assert_eq!(next, all[..limit.min(all.len())]);
        }
    }
}

#[test]
fn file_top_five_spreads_near_ties_without_losing_sibling_files() {
    let names = [
        "web.ts",
        "web.md",
        "web.css",
        "web.test.ts",
        "web.module.css",
        "webConstants.ts",
        "webComponent.ts",
        "webPanel.ts",
        "webSettings.ts",
    ]
    .map(String::from);
    let (all, cut) = ranked(&names, "web", 20);
    assert!(!cut);
    let mut copy = all.clone();
    copy.sort();
    let mut expected = names.to_vec();
    expected.sort();
    assert_eq!(copy, expected);
    assert_eq!(all[0], "web.md");
    assert!(all[..5].iter().any(|name| name == "webComponent.ts"));
    for n in 1..names.len() {
        let (first, cut) = ranked(&names, "web", n);
        assert!(cut);
        assert_eq!(first, all[..n]);
    }
}

#[test]
fn file_top_five_keeps_strong_matches_ahead_of_weak_ones() {
    let names = [
        "aaa/one.rs",
        "bbb/one.rs",
        "ccc/one.rs",
        "ddd/one.rs",
        "eee/one.rs",
        "o_n_e.rs",
        "one/miss.rs",
    ]
    .map(String::from);
    let (hits, cut) = ranked(&names, "one", 5);
    assert!(cut);
    assert!(hits.iter().all(|p| p.ends_with("/one.rs")));
}

#[test]
fn file_recall_on_every_three_letter_subsequence_of_the_frozen_stems() {
    let mut checked = 0;
    for path in paths() {
        let stem = std::path::Path::new(&path)
            .file_stem()
            .expect("name")
            .to_str()
            .expect("utf8");
        let letters: Vec<_> = stem
            .bytes()
            .filter(u8::is_ascii_alphabetic)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let mut queries = std::collections::BTreeSet::new();
        for (i, &first) in letters.iter().enumerate() {
            for (j, &second) in letters.iter().enumerate().skip(i + 1) {
                for &third in &letters[j + 1..] {
                    queries.insert([first, second, third]);
                }
            }
        }
        for bytes in queries {
            let q = std::str::from_utf8(&bytes).expect("ASCII query");
            assert!(
                files::score(q, &path, false).is_some(),
                "missed {q} in {path}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 367_927);
    eprintln!(
        "devbox-metric {}",
        serde_json::json!({"fileRecall": checked})
    );
}

#[test]
#[ignore = "pnpm perf measures an optimized search crate against fixed inputs"]
fn measure_filename_search() {
    use std::{hint::black_box, time::Instant};
    let mut names = paths();
    names.sort_unstable();
    let candidates: Vec<_> = (0..100_000)
        .map(|i| format!("project-{i}/{}", names[i % names.len()]))
        .collect();
    let measure = |work: &dyn Fn()| {
        let mut times = Vec::with_capacity(30);
        for i in 0..33 {
            let begin = Instant::now();
            work();
            let ms = begin.elapsed().as_secs_f64() * 1000.0;
            if i >= 3 {
                times.push(ms);
            }
        }
        times
    };
    let scores = measure(&|| {
        let matches = candidates
            .iter()
            .filter(|p| files::score(black_box("src"), p, false).is_some())
            .count();
        assert_eq!(matches, 86_383);
    });
    let mut scattered = measure(&|| {
        let matches = candidates
            .iter()
            .filter(|p| files::score(black_box("seacos"), p, false).is_some())
            .count();
        assert!(black_box(matches) > 0);
    });
    scattered.sort_by(f64::total_cmp);
    eprintln!(
        "scattered basename median {:.3} ms",
        (scattered[14] + scattered[15]) / 2.0
    );
    let token = CancellationToken::new();
    let ranking = measure(&|| {
        let entries = candidates.iter().map(|p| ("project:fixture", p.as_str()));
        let (hits, truncated) = files::rank(black_box("src"), None, entries, false, 50, &token);
        assert!(truncated);
        assert_eq!(black_box(hits).len(), 50);
    });
    eprintln!(
        "devbox-metric {}",
        serde_json::json!({"fileScore100k": scores, "top50of100k": ranking})
    );
}

#[test]
fn rank_is_stable_across_roots_and_regex_keeps_its_strict_order() {
    let entries = [
        ("z", "web.ts"),
        ("a", "web.ts"),
        ("c", "web.aa"),
        ("d", "webLong.rs"),
    ];
    let token = CancellationToken::new();
    let regex = crate::compile("web", true, false).expect("regex");
    let (hits, cut) = files::rank("web", Some(&regex), entries, false, 3, &token);
    assert!(cut);
    assert_eq!(
        hits.iter().map(|h| h.root.as_str()).collect::<Vec<_>>(),
        ["c", "a", "z"]
    );
    let (full, _) = files::rank("web", None, entries, false, 4, &token);
    assert_eq!(full[1].path, "webLong.rs");
    for n in 0..=4 {
        let (some, cut) = files::rank("web", None, entries.into_iter().rev(), false, n, &token);
        assert_eq!(some, full[..n]);
        assert_eq!(cut, n < 4);
    }
}

#[test]
fn explicit_filename_query_keeps_both_direct_hits() {
    let names = ["a/web.ts", "b/web.ts", "web.tsx"].map(String::from);
    let (first, cut) = ranked(&names, "web.ts", 2);
    assert!(cut);
    assert_eq!(first, ["a/web.ts", "b/web.ts"]);
}

#[test]
fn mixed_case_spelling_cannot_displace_a_direct_prefix() {
    let names = [
        "main-a.rs",
        "main-b.rs",
        "main-c.rs",
        "main-d.rs",
        "main-e.rs",
        "More_really_long_and_interesting_name.rs",
    ]
    .map(String::from);
    for limit in [5, 50] {
        let (hits, _) = ranked(&names, "Main", limit);
        assert_eq!(&hits[..5], &names[..5]);
    }
}

#[test]
fn a_word_start_beats_an_adjacent_letter_when_the_whole_match_is_better() {
    let names = ["teardown.py", "treeRows.ts"].map(String::from);
    assert!(ranked(&names, "trow", 2).0.first() == Some(&names[1]));
    assert_eq!(
        files::score("trow", &names[1], false).expect("match").1,
        [(0, 1), (4, 7)]
    );
}

#[test]
fn a_match_across_folders_is_scored_as_before() {
    assert_eq!(
        files::score("sd", "src/docs.rs", false),
        Some((23, vec![(0, 1), (4, 5)]))
    );
}
