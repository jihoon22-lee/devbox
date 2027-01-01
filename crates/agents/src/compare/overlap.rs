use super::model::*;
use std::collections::BTreeSet;

fn touches(a: &ChangeRange, b: &ChangeRange) -> bool {
    let (x, y) = (a.old_start, b.old_start);
    let (end_x, end_y) = (x.saturating_add(a.old_count), y.saturating_add(b.old_count));
    match (a.old_count, b.old_count) {
        (0, 0) => x == y,
        // A gap on the boundary of an edit is adjacent to it.
        (0, _) => y < x && x < end_y,
        (_, 0) => x < y && y < end_x,
        _ => x < end_y && y < end_x,
    }
}

fn names(file: &ComparedFile) -> impl Iterator<Item = &str> {
    std::iter::once(file.path.as_str()).chain(file.old_path.as_deref())
}

fn same(a: &Option<String>, b: &Option<String>) -> Option<bool> {
    Some(a.as_ref()? == b.as_ref()?)
}

pub(super) fn overlap(a: &TaskComparison, b: &TaskComparison) -> ChangeOverlap {
    let same_repository = same(&a.repository, &b.repository);
    let same_base = match same_repository {
        Some(true) => same(&a.base_oid, &b.base_oid),
        other => other,
    };
    let mut paths = BTreeSet::new();
    let mut overlapping = BTreeSet::new();
    let mut conflicted = BTreeSet::new();
    if same_repository == Some(true) {
        for x in &a.files {
            for y in &b.files {
                for name in names(x).filter(|name| names(y).any(|other| other == *name)) {
                    paths.insert(name.to_owned());
                    if x.conflicted || y.conflicted {
                        conflicted.insert(name.to_owned());
                    }
                    // A renamed file's new name can be someone else's destination, not its source.
                    if same_base == Some(true)
                        && name == x.old_path.as_deref().unwrap_or(&x.path)
                        && name == y.old_path.as_deref().unwrap_or(&y.path)
                        && x.ranges
                            .iter()
                            .any(|r| y.ranges.iter().any(|s| touches(r, s)))
                    {
                        overlapping.insert(name.to_owned());
                    }
                }
            }
        }
    }
    ChangeOverlap {
        left: a.id.clone(),
        right: b.id.clone(),
        same_repository,
        shared_worktree: same(&a.worktree, &b.worktree),
        same_base,
        paths: paths.into_iter().collect(),
        overlapping_paths: overlapping.into_iter().collect(),
        conflicted_paths: conflicted.into_iter().collect(),
    }
}
