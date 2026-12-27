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
struct Scores<'a> {
    first: usize,
    five: usize,
    by_kind: BTreeMap<&'a str, [usize; 3]>,
    misses: Vec<usize>,
    lost: Vec<usize>,
    lost_first: Vec<usize>,
}

fn count(set: &Set) -> Scores<'_> {
    let mut scores = Scores::default();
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
        let group = scores.by_kind.entry(q.kind.as_str()).or_insert([0; 3]);
        group[0] += first;
        group[1] += five;
        group[2] += 1;
    }
    scores
        .by_kind
        .insert("total", [scores.first, scores.five, set.queries.len()]);
    for (kind, [first, five, total]) in &scores.by_kind {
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
        assert!(scores.first >= 881);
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
fn regression_v110_queries_keep_their_top_five_hits() {
    // One-based lines of the frozen queries.tsv whose targets fell outside the first five.
    const KNOWN_MISSES: &[usize] = &[
        1, 5, 6, 10, 11, 13, 14, 22, 23, 24, 26, 27, 28, 33, 34, 36, 37, 40, 41, 45, 47, 48, 49,
        50, 57, 62, 65, 67, 68, 69, 70, 73, 74, 77, 78, 79, 81, 84, 85, 86, 88, 89, 96, 98, 100,
        101, 102, 103, 105, 111, 112, 113, 114, 116, 118, 119, 120, 122, 126, 129, 130, 131, 132,
        133, 134, 135, 137, 141, 143, 144, 152, 153, 157, 160, 169, 174, 181, 185, 194, 197, 202,
        205, 206, 208, 211, 212, 215, 220, 224, 225, 226, 227, 230, 232, 233, 235, 237, 238, 239,
        241, 242, 248, 256, 257, 259, 260, 269, 270, 278, 279, 285, 287, 288, 289, 290, 291, 292,
        293, 296, 297, 300, 303, 306, 312, 315, 317, 318, 319, 322, 332, 333, 334, 337, 339, 341,
        345, 347, 351, 352, 356, 359, 361, 363, 364, 366, 370, 373, 374, 375, 382, 384, 390, 399,
        400, 401, 403, 404, 407, 408, 411, 414, 417, 418, 420, 421, 428, 429, 431, 432, 435, 438,
        441, 442, 443, 445, 450, 452, 453, 460, 463, 470, 482, 487, 490, 491, 492, 499, 500, 504,
        510, 514, 515, 517, 519, 521, 522, 523, 524, 525, 527, 532, 533, 534, 540, 543, 545, 547,
        551, 556, 558, 559, 563, 565, 566, 567, 573, 574, 575, 577, 579, 580, 583, 584, 585, 586,
        587, 588, 589, 591, 593, 595, 597, 601, 605, 608, 609, 611, 613, 619, 622, 629, 633, 634,
        636, 637, 638, 640, 643, 644, 650, 652, 657, 658, 659, 666, 671, 672, 673, 674, 675, 677,
        678, 683, 689, 690, 692, 695, 697, 698, 699, 707, 712, 713, 715, 717, 721, 722, 726, 728,
        729, 733, 734, 736, 740, 742, 744, 747, 748, 749, 751, 752, 755, 756, 758, 760, 761, 762,
        767, 769, 772, 777, 778, 780, 785, 791, 793, 794, 795, 796, 799, 805, 808, 809, 813, 814,
        818, 819, 821, 823, 840, 843, 845, 846, 852, 860, 863, 864, 865, 866, 868, 871, 875, 876,
        879, 883, 884, 888, 892, 896, 901, 902, 903, 907, 910, 911, 919, 921, 929, 933, 937, 940,
        942, 946, 952, 954, 956, 957, 962, 963, 964, 965, 968, 970, 971, 972, 978, 980, 982, 985,
        986, 990, 991, 993, 995, 1004, 1008, 1012, 1015, 1016, 1018, 1019, 1020, 1022, 1023, 1028,
        1030, 1031, 1034, 1036, 1038, 1041, 1042, 1043, 1045, 1052, 1054, 1055, 1059, 1060, 1061,
        1064, 1065, 1066, 1067, 1076, 1077, 1079, 1081, 1085, 1086, 1087, 1094, 1095, 1097, 1100,
        1101, 1102, 1105, 1107, 1110, 1111, 1115, 1116, 1117, 1124, 1126, 1127, 1129, 1136, 1139,
        1141, 1146, 1149, 1152, 1158, 1159, 1165, 1169, 1170, 1173, 1175, 1177, 1179, 1180, 1181,
        1183, 1184, 1185, 1189, 1190, 1192, 1194, 1198, 1200, 1201, 1204, 1209, 1213, 1215, 1216,
        1218, 1219, 1220, 1227, 1231, 1233, 1235, 1240, 1241, 1244, 1247, 1249, 1251, 1257, 1258,
        1261, 1269, 1270, 1275, 1277, 1279, 1280, 1283, 1288, 1291, 1292, 1293, 1295, 1296, 1297,
        1300, 1305, 1306, 1307, 1308, 1309, 1310, 1316, 1317, 1318, 1328, 1337, 1341, 1343, 1348,
        1350, 1360, 1361, 1363, 1368, 1369, 1371, 1374, 1376, 1380, 1383, 1386, 1392, 1397, 1401,
        1406, 1407, 1414, 1418, 1419, 1420, 1423, 1431, 1432, 1437, 1439, 1443, 1445, 1446, 1447,
        1453, 1455, 1456, 1457, 1458, 1459, 1461, 1464, 1467, 1469, 1470, 1472, 1473, 1474, 1477,
        1479, 1483, 1485, 1486, 1490, 1495, 1496, 1497, 1502, 1507, 1508, 1509, 1512, 1515, 1516,
        1517, 1518, 1520, 1530, 1533, 1535, 1537, 1539, 1541, 1543, 1545, 1548, 1549, 1550, 1559,
        1563, 1564, 1568, 1569, 1570, 1572, 1574, 1576, 1583, 1587, 1588, 1593, 1600, 1603, 1604,
        1606, 1607, 1609, 1610, 1614, 1616, 1619, 1621, 1626, 1629, 1630, 1632, 1635, 1639, 1645,
        1646, 1650, 1653, 1654, 1657, 1665, 1666, 1671, 1672, 1673, 1678, 1681, 1685, 1686, 1689,
        1691, 1693, 1694, 1699, 1701, 1702, 1705, 1707, 1709, 1712, 1716, 1720, 1722, 1724, 1725,
        1729, 1734, 1738, 1742, 1744, 1745, 1746, 1749, 1750, 1753, 1754, 1755, 1756, 1762, 1765,
        1767, 1771, 1772, 1773, 1774, 1775, 1781, 1782, 1784, 1786, 1787, 1790, 1792, 1796, 1801,
        1802, 1807, 1813, 1814, 1818, 1829, 1830, 1841, 1842, 1845, 1847, 1853, 1855, 1856, 1857,
        1860, 1861, 1863, 1868, 1871, 1878, 1879, 1882, 1883, 1887, 1888, 1889, 1894, 1900, 1902,
        1904, 1906, 1907, 1909, 1910, 1911, 1915, 1917, 1918, 1919, 1920, 1921, 1923, 1924, 1927,
        1928, 1929, 1934, 1936, 1938, 1942, 1945, 1950, 1951, 1952, 1959, 1960, 1967, 1970, 1972,
        1974, 1977, 1980, 1981, 1982, 1983, 1984, 1996, 1997, 1998, 1999,
    ];
    let set = read(&fixtures().join("v110"), false);
    assert_eq!(set.queries.len(), 2000);
    let scores = count(&set);
    let lost: Vec<_> = scores
        .misses
        .iter()
        .filter(|line| !KNOWN_MISSES.contains(line))
        .collect();
    assert!(lost.is_empty(), "v1.1.0 hits lost on lines {lost:?}");
    assert!(scores.first >= 802);
    assert!(
        scores.five >= 1400,
        "only {} in the first five",
        scores.five
    );
    for (kind, target) in KINDS.into_iter().zip([350, 350, 450, 330]) {
        let [_, hits, total] = scores.by_kind[kind];
        assert_eq!(total, 500);
        assert!(hits >= target, "{kind}: only {hits} in the first five");
    }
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
