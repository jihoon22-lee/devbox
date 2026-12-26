use super::{Machine, Matcher, ProjectMatch};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

const KINDS: [&str; 22] = [
    "directory-after-space",
    "editor-root",
    "git-branch",
    "more-than-one",
    "other-machine",
    "other-project",
    "project-name",
    "title-alias",
    "token-not-alias",
    "token-not-name",
    "two-roots",
    "unc",
    "unc-classic",
    "unrelated-url",
    "windows-drive",
    "wrong-drive",
    "prompt-here",
    "prompt-elsewhere",
    "editor-remote",
    "prompt-home",
    "machine-mentioned",
    "prompt-with-lead",
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn unseen() -> PathBuf {
    std::env::var_os("DEVBOX_UNSEEN")
        .expect("DEVBOX_UNSEEN")
        .into()
}

struct Row {
    line: usize,
    project: usize,
    kind: String,
    title: String,
    host: String,
    home: String,
    distro: String,
    expected: String,
    ambiguous: bool,
    profiles: Vec<ProjectMatch>,
}

fn fields(line: &str, n: usize) -> Result<[&str; 7], (usize, &'static str)> {
    let mut values = line.split('\t');
    let mut result = [""; 7];
    for (i, key) in [
        "project", "kind", "title", "host", "home", "distro", "expected",
    ]
    .into_iter()
    .enumerate()
    {
        result[i] = values
            .next()
            .filter(|s| !s.trim().is_empty())
            .ok_or((n, key))?;
    }
    if values.next().is_some() {
        return Err((n, "expected"));
    }
    if !matches!(result[0].parse::<usize>(), Ok(1..=20)) {
        return Err((n, "project"));
    }
    if !result[4].starts_with('/') {
        return Err((n, "home"));
    }
    if result[5].contains(['/', '\\']) {
        return Err((n, "distro"));
    }
    Ok(result)
}

fn read(dir: &Path, old: bool) -> Vec<Row> {
    let text = std::fs::read_to_string(dir.join("title-profiles.tsv")).expect("profiles");
    let mut ids = HashSet::new();
    let profiles: Vec<_> = text
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let n = i + 1;
            let mut f = line.split('\t');
            let id = f.next().expect("id");
            assert!(
                !id.trim().is_empty() && id != "-" && ids.insert(id),
                "{n} id"
            );
            let path = f.next().unwrap_or_else(|| panic!("{n} path"));
            assert!(path.starts_with('/') && !path.ends_with('/'), "{n} path");
            let alias = f.next().unwrap_or_else(|| panic!("{n} alias"));
            assert!(f.next().is_none(), "{n} alias");
            (id, path, alias)
        })
        .collect();
    let mut rows = vec![];
    for ambiguous_file in [false, true] {
        if old && ambiguous_file {
            continue;
        }
        let name = if ambiguous_file {
            "titles-ambiguous.tsv"
        } else {
            "titles.tsv"
        };
        for (i, line) in std::fs::read_to_string(dir.join(name))
            .expect("titles")
            .lines()
            .enumerate()
        {
            let n = i + 1;
            let (values, ambiguous) = if old {
                let [project, group, kind, title, expected]: [&str; 5] = line
                    .split('\t')
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap_or_else(|_| panic!("{n} expected"));
                (
                    [
                        project,
                        kind,
                        title,
                        "workbox",
                        "/home/operator",
                        "Ubuntu",
                        expected,
                    ],
                    group == "indistinguishable",
                )
            } else {
                (
                    fields(line, n).unwrap_or_else(|(n, c)| panic!("{n} {c}")),
                    ambiguous_file,
                )
            };
            let [project, kind, title, host, home, distro, expected] = values;
            assert!(ambiguous || KINDS.contains(&kind), "{n} kind");
            assert!(expected == "-" || ids.contains(expected), "{n} expected");
            let project = project
                .parse::<usize>()
                .unwrap_or_else(|_| panic!("{n} project"));
            assert!(
                (if old { project + 1 } else { project }) * 2 <= profiles.len(),
                "{n} project"
            );
            let matches = profiles
                .iter()
                .map(|&(id, path, alias)| {
                    ProjectMatch::folder(
                        id.into(),
                        path.into(),
                        Some(distro),
                        if alias.is_empty() {
                            vec![]
                        } else {
                            vec![alias.into()]
                        },
                    )
                    .unwrap_or_else(|| panic!("{n} path"))
                })
                .collect();
            rows.push(Row {
                line: n,
                project,
                kind: kind.into(),
                title: title.into(),
                host: host.into(),
                home: home.into(),
                distro: distro.into(),
                expected: expected.into(),
                ambiguous,
                profiles: matches,
            });
        }
    }
    rows
}

#[derive(Default)]
struct ResultSet {
    total: [usize; 4],
    misses: Vec<usize>,
}

fn ratio(a: usize, b: usize) -> String {
    if b == 0 {
        "-".into()
    } else {
        format!("{:.5}", a as f64 / b as f64)
    }
}

fn count(rows: &[Row]) -> ResultSet {
    let mut result = ResultSet::default();
    let mut groups = BTreeMap::new();
    let mut ambiguous = 0;
    let mut correct = 0;
    for row in rows {
        let machine = Machine {
            host: Some(row.host.clone()),
            home: Some(row.home.clone()),
            distro: Some(row.distro.clone()),
        };
        let actual = Matcher::new(&row.profiles, &machine)
            .find(&row.title)
            .map_or("-", |p| p.project_id.as_str());
        let hit = actual == row.expected;
        if row.ambiguous {
            ambiguous += 1;
            correct += usize::from(hit);
            continue;
        }
        if !hit {
            result.misses.push(row.line)
        }
        // A wrong project both claims an unrelated title and misses the right project.
        let assigned = actual != "-";
        let expected = row.expected != "-";
        let group = groups.entry(row.kind.as_str()).or_insert([0; 4]);
        for counts in [group, &mut result.total] {
            counts[0] += usize::from(hit && assigned);
            counts[1] += usize::from(!hit && assigned);
            counts[2] += usize::from(!hit && expected);
            counts[3] += usize::from(hit && !assigned);
        }
    }
    groups.insert("total", result.total);
    for (kind, [tp, fp, miss, tn]) in groups {
        eprintln!(
            "{kind} tp={tp} fp={fp} fn={miss} tn={tn} precision={} recall={}",
            ratio(tp, tp + fp),
            ratio(tp, tp + miss)
        );
    }
    eprintln!("ambiguous {correct}/{ambiguous} misses {:?}", result.misses);
    result
}

#[test]
fn regression_titles_are_attributed_as_labelled() {
    const KNOWN_MISSES: &[usize] = &[];
    let rows = read(&fixtures(), true);
    assert_eq!(rows.len(), 360);
    assert_eq!(rows.iter().filter(|r| r.ambiguous).count(), 40);
    assert_eq!(count(&rows).misses, KNOWN_MISSES);
}

#[test]
fn regression_v110_titles_are_attributed_as_labelled() {
    const KNOWN_MISSES: &[usize] = &[];
    let rows = read(&fixtures().join("v110"), false);
    assert_eq!(rows.len(), 480);
    assert_eq!(rows.iter().filter(|r| r.ambiguous).count(), 40);
    assert_eq!(count(&rows).misses, KNOWN_MISSES);
}

#[test]
#[ignore]
fn count_unseen_titles() {
    count(&read(&unseen(), false));
}

#[test]
#[ignore]
fn unseen_titles_have_the_agreed_form() {
    let rows = read(&unseen(), false);
    assert!(rows.first().is_some_and(|r| r.profiles.len() == 40), "1 id");
    let mut seen = HashSet::new();
    let mut split = BTreeMap::new();
    let mut pairs = BTreeMap::<_, Vec<_>>::new();
    for r in &rows {
        if r.ambiguous {
            pairs.entry(r.project).or_default().push(r);
            continue;
        }
        assert!(seen.insert((r.project, &r.kind)), "{} kind", r.line);
        let group = match r.kind.as_str() {
            "prompt-here" => r.title.contains(": "),
            "editor-remote" => {
                let wsl = r.title.contains("[WSL: ");
                assert!(wsl != r.title.contains("[SSH: "), "{} title", r.line);
                wsl
            }
            _ => continue,
        };
        let total = split.entry((&r.kind, group)).or_insert(0);
        *total += 1;
        assert!(*total <= 10, "{} title", r.line);
    }
    assert!(seen.len() == 440, "{} kind", seen.len() + 1);
    assert!(pairs.len() == 20, "41 project");
    for pair in pairs.values() {
        let a = pair[0];
        assert!(pair.len() == 2, "{} project", a.line);
        let b = pair[1];
        assert!(a.title == b.title, "{} title", b.line);
        assert!(a.host == b.host, "{} host", b.line);
        assert!(a.home == b.home, "{} home", b.line);
        assert!(a.distro == b.distro, "{} distro", b.line);
        assert!(
            (a.expected == "-") != (b.expected == "-"),
            "{} expected",
            b.line
        );
    }
}

#[test]
fn the_count_reads_the_agreed_form() {
    let mut rows = read(&fixtures().join("form"), false);
    assert_eq!(rows.iter().filter(|r| r.ambiguous).count(), 2);
    assert_eq!(
        fields("21\tproject-name\tt\th\t/home\tu\t-", 4).err(),
        Some((4, "project"))
    );
    let result = count(&rows);
    assert_eq!(result.total, [3, 0, 0, 2]);
    assert!(result.misses.is_empty());
    rows[2].expected = "-".into();
    assert_eq!(count(&rows).misses, [3]);
    assert_eq!(fields("1\tproject-name", 3).err(), Some((3, "title")));
}
