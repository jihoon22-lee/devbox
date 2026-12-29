use super::{FileScorer, NameHint, ShortWord, fold, score};

#[test]
fn short_word_suffixes_can_stop_at_the_last_slash() {
    let path = b"aa/Ba_bA";
    let word = ShortWord::new("aba", false).expect("short word");
    let mut latest = [0; 3];
    assert_eq!(word.locate::<true>(path, |i, at| latest[i] = at), Some(4));
    assert_eq!(latest, [4, 6, 7]);
    let exact = ShortWord::new("aBa", true).expect("case sensitive");
    assert_eq!(exact.locate::<true>(path, |_, _| {}), None);
    assert_eq!(exact.locate::<false>(path, |_, _| {}), Some(1));
    assert_eq!(word.locate::<true>(b"aba", |_, _| {}), Some(0));
    assert_eq!(word.locate::<true>(b"aba/", |_, _| {}), None);
}

#[test]
fn fixed_queries_keep_general_scores_and_the_full_rank_prefix() {
    use crate::file_quality_tests::{paths, ranked};

    let names = paths();
    let queries = include_str!("../tests/fixtures/file-queries.tsv")
        .lines()
        .map(|row| row.split('\t').nth(1).expect("query"));
    // Frequent short queries fill the heap early enough to prune later names.
    for query in queries.chain(["a", "AA", "src"]) {
        let (all, truncated) = ranked(&names, query, names.len());
        let (top, cut) = ranked(&names, query, 5);
        assert!(!truncated);
        assert_eq!(cut, all.len() > 5, "{query}");
        assert_eq!(top, all[..5.min(all.len())], "{query}");
        let mut general = FileScorer::new(query, false);
        for path in all {
            let expected = general.score(&path).expect("ranked candidate");
            assert_eq!(score(query, &path, false), Some(expected), "{query} {path}");
        }
    }
}

#[test]
fn ranking_floor_spares_ties_and_name_alternatives() {
    let mut scorer = FileScorer::new("src", false);
    let folder = "workspace/src/rsc.ts";
    let points = scorer.score(folder).expect("folder hit").0;
    for cached in [true, false] {
        let hint = |path| cached.then(|| NameHint::new(path));
        scorer.floor = points;
        assert_eq!(
            scorer
                .points_with(folder, hint(folder))
                .expect("tied folder")
                .0,
            points
        );
        scorer.floor = points + 1;
        assert_eq!(scorer.points_with(folder, hint(folder)), None);
        // A low ordinary score can still be the best spelling or initials.
        for name in [
            "very/long/prefix/SourceRunConfig.ts",
            "long/path/src/src.ts",
            "한글/SRC.rs",
        ] {
            let score = scorer.score(name).expect("full score").0;
            assert_eq!(
                scorer.points_with(name, hint(name)).map(|v| v.0),
                Some(score)
            );
        }
    }
}

#[test]
fn scattered_folder_hits_can_skip_name_comparisons_but_keep_all_path_hits() {
    let mut scorer = FileScorer::new("src", false);
    for (path, consider) in [
        ("s_r/c.md", false),
        ("src/service.rs", true),
        ("s/r/c", false),
    ] {
        let (points, compare) = scorer.points(path).expect("path hit");
        assert_eq!(points, scorer.score(path).expect("rendered hit").0);
        assert_eq!(compare, consider, "{path}");
    }
}

#[test]
fn a_letter_mask_cannot_replace_the_full_match() {
    for (query, path, matched) in [
        ("src", "32c", false),
        ("aaa", "aa-rs", false),
        ("abcdefgz", "a_bCDe_fgZ", true),
        ("abcdefgz", "a_bCDe_fg:", false),
        ("abcdefgh", "ABCDefgh", true),
    ] {
        let mut scorer = FileScorer::new(query, false);
        let cached = scorer.points_with(path, Some(NameHint::new(path)));
        assert_eq!(cached.is_some(), matched);
        assert_eq!(scorer.score(path), score(query, path, false));
        assert_eq!(cached.map(|v| v.0), scorer.score(path).map(|v| v.0));
    }
}

#[test]
fn cached_boundaries_are_identical_to_uncached_for_short_and_unicode_names() {
    for path in [
        "src/testFoo.test.ts",
        "Kelvin/한국🙂.js",
        "a___a/aaAT",
        "a/aBAAA",
        "x/.foo",
        "src/",
        "a/B123Foo",
        "x/12345678912345678_abc",
        "src/HTTPServer",
    ] {
        for text in [
            "src", "aaa", "At", "K", "ke", "F", "f", "abc", "ts", "http", "testFoo", "test foo",
            "한국", "/",
        ] {
            for case in [true, false] {
                let mut scorer = FileScorer::new(text, case);
                let cached = scorer.points_with(path, Some(NameHint::new(path)));
                assert_eq!(cached, scorer.points(path), "{path} {text} {case}");
                assert_eq!(cached.map(|hit| hit.0), scorer.score(path).map(|hit| hit.0));
            }
        }
    }
}

#[test]
fn cached_floor_keeps_name_ties_across_the_hint_length_limit() {
    for size in [65_534, 65_535, 65_536] {
        for tail in [
            "/src",
            "/SourceRunConfig.rs",
            "/src/read.ts",
            "/src/한글_src",
        ] {
            let path = "x".repeat(size - tail.len()) + tail;
            let hint = NameHint::new(&path);
            let mut scorer = FileScorer::new("src", false);
            let points = scorer.score(&path).expect("match").0;
            for floor in [points, points + 1, i64::MAX] {
                scorer.floor = floor;
                let cached = scorer.points_with(&path, Some(hint));
                assert_eq!(cached, scorer.points(&path), "{size} {tail} {floor}");
                if floor == points || tail != "/src/read.ts" {
                    assert_eq!(cached.map(|hit| hit.0), Some(points), "{size} {tail}");
                }
            }
        }
    }
}

#[test]
fn keeping_the_adjacent_letter_wins_a_tie() {
    let name = "CodeEditor.tsx";
    let mut scorer = FileScorer::new("ded", false);
    let (_, marks) = scorer.score(name).expect("match");
    let matcher = scorer.fuzzy_matcher();
    let first = matcher
        .walk::<true, _>(name.as_bytes(), 0, true, false)
        .expect("first");
    let second = matcher
        .walk::<true, _>(name.as_bytes(), 0, true, true)
        .expect("second");
    assert_eq!(first.score, second.score);
    assert_eq!(second.ranges, [(2, 3), (4, 6)]);
    assert_eq!(marks, [(2, 4), (5, 6)]);
}

#[test]
fn scoring_without_highlights_agrees_with_rendered_results_and_reuses_unicode_scratch() {
    for query in ["a", "ab", "a b", "가😁", "éΣ", "🙂𐐨", "Δ", "abc"] {
        for sensitive in [true, false] {
            let mut scorer = FileScorer::new(query, sensitive);
            for path in [
                "가나/가_😁.md",
                "project/A_B.html",
                "🙂_𐐀",
                "éΣ",
                "😀a b c",
                "",
            ] {
                assert_eq!(
                    scorer.points(path).map(|v| v.0),
                    scorer.score(path).map(|(n, _)| n)
                );
            }
            let capacity = scorer.unicode.capacity();
            assert!(capacity > 0);
            let _ = scorer.points("가나");
            assert_eq!(scorer.unicode.capacity(), capacity);
        }
    }
}

#[test]
fn short_ascii_search_agrees_with_the_general_matcher() {
    for text in [
        "a", "B", "aba", "a_", "x.T", "src", "ho-st", "HTTP", "rs", "u0", " a ",
    ] {
        for case in [false, true] {
            let mut scorer = FileScorer::new(text, case);
            for path in [
                "",
                "a",
                "_aB_a",
                "aba/baba/ABABA.rs",
                "a-x.T",
                "src/tmp/main.rs",
                "src/project/Src.ts",
                "src/srcHTTP/src.rs",
                "ho-st.rs",
                "T/u0.c",
                "AAbaABAaBa",
                "u0/",
            ] {
                let expected = scorer.match_path::<true, _>(path.as_bytes());
                assert_eq!(score(text, path, case), expected);
                assert_eq!(scorer.points(path).map(|v| v.0), expected.map(|v| v.0));
            }
        }
    }
}

#[test]
fn folding_matches_unicode_for_every_scalar_including_hangul() {
    for c in '\0'..=char::MAX {
        assert_eq!(
            fold(c, false),
            c.to_lowercase().next().unwrap_or(c),
            "{c:?}"
        );
        assert_eq!(fold(c, true), c, "{c:?}");
    }
}

#[test]
fn mixed_hangul_names_keep_case_accents_and_utf16_ranges() {
    let path = "📦/가É Σ𐐀힣.ts";
    let exact = score("가É Σ𐐀힣", path, true).expect("literal");
    assert_eq!(exact.1, [(3, 10)]);
    assert_eq!(score("가é σ𐐨힣", path, false), Some(exact));
    assert_eq!(score("가é σ𐐨힣", path, true), None);
    assert_eq!(score("가e σ𐐨힣", path, false), None);
}
