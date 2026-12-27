#[test]
fn ranking_floor_spares_ties_and_name_alternatives() {
    use super::NameHint;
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
    use super::NameHint;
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
    use super::{FileScorer, NameHint};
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
use super::{FileScorer, fold, score};

#[test]
fn keeping_the_adjacent_letter_wins_a_tie() {
    let name = "CodeEditor.tsx";
    let mut scorer = FileScorer::new("ded", false);
    let (_, marks) = scorer.score(name).expect("match");
    let first = scorer
        .walk::<true, _>(name.as_bytes(), 0, true, false)
        .expect("first");
    let second = scorer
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
