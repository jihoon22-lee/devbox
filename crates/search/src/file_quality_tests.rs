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
        hits >= 192,
        "only {hits} of {total} labels in the first five"
    );
}

#[test]
fn file_initials_beat_a_shorter_name_with_a_long_interior_gap() {
    let names = ["session.rs", "src/features/editor/search_notes.rs"].map(String::from);
    let (hits, _) = ranked(&names, "sn", 2);
    assert_eq!(hits, ["src/features/editor/search_notes.rs", "session.rs"]);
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
