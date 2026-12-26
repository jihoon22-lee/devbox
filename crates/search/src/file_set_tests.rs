use super::file_quality_tests::{paths, ranked};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};
const KINDS: [&str; 4] = ["initials", "fragments", "deletions", "subsequence"];
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn unseen() -> PathBuf {
    std::env::var_os("DEVBOX_UNSEEN")
        .expect("DEVBOX_UNSEEN")
        .into()
}

struct Query {
    line: usize,
    new: bool,
    kind: String,
    text: String,
    expected: String,
    v105: Option<usize>,
    border: bool,
}

struct Set {
    old: Vec<String>,
    new: Vec<String>,
    queries: Vec<Query>,
}

fn parse(line: &str, n: usize, extra: bool) -> Result<Query, (usize, &'static str)> {
    let mut fields = line.split('\t');
    let mut next = |key| {
        fields
            .next()
            .filter(|v| !v.trim().is_empty())
            .ok_or((n, key))
    };
    let new = if extra {
        false
    } else {
        match next("catalog")? {
            "old" => false,
            "new" => true,
            _ => return Err((n, "catalog")),
        }
    };
    let kind = next("kind")?;
    if !KINDS.contains(&kind) {
        return Err((n, "kind"));
    }
    let text = next("query")?;
    let expected = next("expected")?;
    let (v105, border) = if extra {
        let place = match next("v105")? {
            "-" => None,
            v @ ("1" | "2" | "3" | "4" | "5") => v.parse().ok(),
            _ => return Err((n, "v105")),
        };
        let marked = match next("border")? {
            "1" => true,
            "-" => false,
            _ => return Err((n, "border")),
        };
        (place, marked)
    } else {
        (None, false)
    };
    if fields.next().is_some() {
        return Err((n, if extra { "border" } else { "expected" }));
    }
    Ok(Query {
        line: n,
        new,
        kind: kind.into(),
        text: text.into(),
        expected: expected.into(),
        v105,
        border,
    })
}

fn catalog(dir: &Path) -> Vec<String> {
    let mut names = vec![];
    for (i, line) in std::fs::read_to_string(dir.join("catalog.tsv"))
        .expect("catalog")
        .lines()
        .enumerate()
    {
        let n = i + 1;
        let mut parts = line.split('\t');
        let folder = parts.next().expect("folder");
        assert!(
            !folder.is_empty() && !folder.starts_with('/') && !folder.ends_with('/'),
            "{n} folder"
        );
        let before = names.len();
        for name in parts {
            assert!(!name.is_empty() && !name.contains('/'), "{n} name");
            names.push(if folder == "." {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            });
        }
        assert!(names.len() > before, "{n} name");
    }
    names
}

fn read(dir: &Path, extra: bool) -> Set {
    let old = paths();
    let new = if extra { vec![] } else { catalog(dir) };
    let lists = [&old, &new].map(|names| names.iter().collect::<HashSet<_>>());
    let file = if extra {
        "file-queries-extra.tsv"
    } else {
        "queries.tsv"
    };
    let queries = std::fs::read_to_string(dir.join(file))
        .expect("queries")
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let q = parse(line, i + 1, extra).unwrap_or_else(|(n, c)| panic!("{n} {c}"));
            assert!(
                lists[usize::from(q.new)].contains(&q.expected),
                "{} expected",
                q.line
            );
            q
        })
        .collect();
    Set { old, new, queries }
}

#[derive(Default)]
struct Scores {
    first: usize,
    five: usize,
    misses: Vec<usize>,
    lost: Vec<usize>,
    lost_first: Vec<usize>,
}

fn count(set: &Set) -> Scores {
    let mut scores = Scores::default();
    let mut groups = BTreeMap::new();
    for q in &set.queries {
        let names = if q.new { &set.new } else { &set.old };
        let (top, _) = ranked(names, &q.text, 5);
        let first = usize::from(top.first() == Some(&q.expected));
        let five = usize::from(top.contains(&q.expected));
        scores.first += first;
        scores.five += five;
        if first == 0 && q.v105 == Some(1) {
            scores.lost_first.push(q.line);
        }
        if five == 0 {
            scores.misses.push(q.line);
            if q.v105.is_some() {
                scores.lost.push(q.line)
            }
        }
        let group = groups.entry(q.kind.as_str()).or_insert([0; 3]);
        group[0] += first;
        group[1] += five;
        group[2] += 1;
    }
    groups.insert("total", [scores.first, scores.five, set.queries.len()]);
    for (kind, [first, five, total]) in groups {
        eprintln!("{kind} first={first} five={five} total={total}");
    }
    eprintln!("misses {:?}", scores.misses);
    scores
}

fn regression(all: bool) {
    const KNOWN_MISSES: &[usize] = &[];
    let mut set = read(&fixtures(), true);
    assert_eq!(set.queries.len(), 2000);
    assert_eq!(
        set.queries.iter().filter(|q| q.v105.is_some()).count(),
        1479
    );
    assert_eq!(set.queries.iter().filter(|q| q.border).count(), 229);
    if !all {
        set.queries.retain(|q| q.border)
    }
    let scores = count(&set);
    assert_eq!(scores.lost, KNOWN_MISSES);
    assert_eq!(scores.lost_first, KNOWN_MISSES);
    // Frozen fixture line numbers identify hits without printing search inputs.
    let restored: Vec<_> = set
        .queries
        .iter()
        .filter(|q| q.v105.is_none() && !scores.misses.contains(&q.line))
        .map(|q| q.line)
        .collect();
    for line in [
        545, 596, 671, 900, 923, 957, 1587, 1688, 1723, 1816, 1864, 1865, 1870,
    ] {
        assert!(restored.contains(&line), "line {line}");
    }
    if all {
        assert!(scores.five >= 1492);
    }
}

#[test]
fn queries_found_by_v105_stay_in_the_first_five() {
    regression(false)
}

#[test]
#[ignore]
fn every_extra_query_keeps_its_v105_hit() {
    regression(true)
}

#[test]
#[ignore]
fn count_unseen_queries() {
    count(&read(&unseen(), false));
}

#[test]
#[ignore]
fn unseen_queries_have_the_agreed_form() {
    let dir = unseen();
    let set = read(&dir, false);
    let exclusions = std::fs::read_to_string(dir.join("exclude.tsv")).expect("exclude");
    let excluded: HashSet<_> = exclusions
        .lines()
        .map(|line| line.split_once('\t').expect("query expected"))
        .collect();
    let mut kinds = BTreeMap::new();
    let mut catalogs = [0; 2];
    for q in &set.queries {
        assert!(
            !excluded.contains(&(q.text.as_str(), q.expected.as_str())),
            "{} query",
            q.line
        );
        let total = kinds.entry(&q.kind).or_insert(0);
        *total += 1;
        assert!(*total <= 500, "{} kind", q.line);
        catalogs[usize::from(q.new)] += 1;
        assert!(catalogs[usize::from(q.new)] <= 1000, "{} catalog", q.line);
    }
    assert!(set.queries.len() == 2000, "{} query", set.queries.len() + 1);
}

#[test]
fn the_count_reads_the_agreed_form() {
    let mut set = read(&fixtures().join("form"), false);
    assert_eq!(set.new.len(), 20);
    assert_eq!(set.queries.len(), 4);
    let result = count(&set);
    assert_eq!((result.first, result.five), (4, 4));
    set.queries[0].expected = "docs/elm.md".into();
    assert_eq!(count(&set).misses, [1]);
    assert_eq!(
        parse("old\tinitials\txyz", 3, false).err(),
        Some((3, "expected"))
    );
    assert_eq!(parse("bad", 4, false).err(), Some((4, "catalog")));
}

#[test]
fn quick_open_inputs_keep_rank_and_marks() {
    let mut names = paths();
    names.extend(
        [
            "docs/설정API 안내.md",
            "app/src/features/agents/새 화면.tsx",
        ]
        .map(String::from),
    );
    for (i, (query, expected, marks)) in [
        (
            "agents/watch",
            "crates/agents/src/watch.rs",
            vec!["agents/", "watch"],
        ),
        (
            "crates/search/files",
            "crates/search/src/files.rs",
            vec!["crates/search/", "files"],
        ),
        ("설정api", "docs/설정API 안내.md", vec!["설정API"]),
        ("설정 안내", "docs/설정API 안내.md", vec!["설정", "안내"]),
        (
            "새화면",
            "app/src/features/agents/새 화면.tsx",
            vec!["새", "화면"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (hits, _) = crate::files::rank(
            query,
            None,
            names.iter().map(|p| ("root", p.as_str())),
            false,
            1,
            &tokio_util::sync::CancellationToken::new(),
        );
        let hit = hits.first().expect("first hit");
        assert!(hit.path == expected, "case {i}");
        let actual: Vec<_> = hit
            .ranges_utf16
            .iter()
            .map(|&span| crate::fixture::hl(&hit.path, span))
            .collect();
        assert!(actual == marks, "case {i}");
    }
    assert!(ranked(&names, "watch.rs:12", 1).0.is_empty());
}
