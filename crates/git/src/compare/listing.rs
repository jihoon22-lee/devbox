//! File names, old blob IDs and hunk text all come from the same Git invocation.
use super::{Change, Issue, MAX_FILES, MAX_NAMES, Result, oid, plain};
use crate::ChangeStatus;
use std::collections::BTreeMap;

type Changes = BTreeMap<String, Change>;

fn field<'a>(input: &mut &'a [u8]) -> Result<&'a str> {
    let end = input
        .iter()
        .position(|b| *b == 0)
        .ok_or(Issue::Unavailable)?;
    let name = std::str::from_utf8(&input[..end]).map_err(|_| Issue::Unsupported)?;
    *input = &input[end + 1..];
    Ok(name)
}

fn raw_name<'a>(input: &mut &'a [u8]) -> Result<&'a str> {
    let name = field(input)?;
    if !plain(name) {
        return Err(Issue::Unsupported);
    }
    Ok(name)
}

fn raw(input: &mut &[u8]) -> Result<(String, Change)> {
    let record = field(input)?;
    let mut fields = record
        .strip_prefix(':')
        .ok_or(Issue::Unsupported)?
        .split(' ');
    let (Some(old_mode), Some(new_mode), Some(before), Some(after), Some(status), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(Issue::Unsupported);
    };
    if !oid(before) || !oid(after) {
        return Err(Issue::Unsupported);
    }
    let mut path = raw_name(input)?;
    let mut change = Change::new(match status.as_bytes().first() {
        Some(b'A') => ChangeStatus::Added,
        Some(b'M' | b'T') => ChangeStatus::Modified,
        Some(b'D') => ChangeStatus::Deleted,
        Some(b'R') => ChangeStatus::Renamed,
        Some(b'U') => ChangeStatus::Unmerged,
        _ => return Err(Issue::Unsupported),
    });
    if change.status == ChangeStatus::Renamed {
        change.old_path = Some(path.to_owned());
        path = raw_name(input)?;
    }
    if [old_mode, new_mode]
        .iter()
        .any(|mode| !matches!(*mode, "100644" | "100755" | "000000"))
    {
        change.issue = Some(Issue::Unsupported);
    }
    let object = |id: &str| (!id.bytes().all(|b| b == b'0')).then(|| id.to_owned());
    change.before = object(before);
    change.revision = object(after);
    Ok((path.to_owned(), change))
}

fn apply_patch(change: &mut Change, path: &str, bytes: &[u8]) -> Result<()> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            change.issue = Some(Issue::Unsupported);
            return Ok(());
        }
    };
    let old = change.old_path.as_deref().unwrap_or(path);
    let header = format!("diff --git a/{old} b/{path}\n");
    let Some(body) = text.strip_prefix(&header) else {
        // Quoted paths are not guessed from the display text.
        return Err(Issue::Unsupported);
    };
    if change.issue.is_some() {
        return Ok(());
    }
    if body
        .lines()
        .any(|line| line.starts_with("Binary files ") || line == "GIT binary patch")
    {
        change.issue = Some(Issue::Binary);
    } else if let Some(start) = body.find("\n@@ ") {
        match super::hunks(&body[start + 1..]) {
            Some(edits) => change.edits = edits,
            None => change.issue = Some(Issue::Unsupported),
        }
    } else if body.contains("\n--- ") || body.contains("\n@@") {
        change.issue = Some(Issue::Unsupported);
    }
    Ok(())
}

pub(super) fn parse(mut input: &[u8]) -> Result<Changes> {
    let mut list = Vec::new();
    while input.starts_with(b":") {
        if list.len() >= MAX_FILES {
            return Err(Issue::TooLarge);
        }
        list.push(raw(&mut input)?);
    }
    let text = input.strip_prefix(b"\0").unwrap_or(input);
    let mut at = 0;
    let mut starts = Vec::new();
    for line in text.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b"diff --git ") {
            if starts.len() >= list.len() {
                return Err(Issue::Unsupported);
            }
            starts.push(at);
        }
        at += line.len();
    }
    if starts.len() != list.len() || starts.first().copied().unwrap_or(text.len()) != 0 {
        return Err(Issue::Unavailable);
    }
    starts.push(text.len());
    let mut changes = BTreeMap::new();
    for ((path, mut change), range) in list.into_iter().zip(starts.windows(2)) {
        apply_patch(&mut change, &path, &text[range[0]..range[1]])?;
        if changes.insert(path, change).is_some() {
            return Err(Issue::Unsupported);
        }
    }
    Ok(changes)
}

/// The index may hide modifications from status and diff. A hidden path makes a complete
/// comparison unavailable. Ordinary unmerged stages are retained and checked against status.
pub(super) fn index(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| Issue::Unsupported)?;
    for (number, line) in text.split_terminator('\0').enumerate() {
        if number >= 32 * 1024 {
            return Err(Issue::TooLarge);
        }
        let (fields, path) = line.split_once('\t').ok_or(Issue::Unavailable)?;
        // The restricted view never enters a submodule to ask whether it is dirty.
        // Its gitlink alone cannot establish that the worktree is clean.
        if !(fields.starts_with("H ") || fields.starts_with("M "))
            || fields.split(' ').nth(1) == Some("160000")
            || !plain(path)
        {
            return Err(Issue::Unsupported);
        }
    }
    Ok(())
}

/// An unmerged index entry can have a raw record without a corresponding ordinary patch
/// when its worktree bytes equal the chosen side. Keep it out of the paired patch stream.
/// Only the exact literal exclusions derived from Git's own porcelain are used.
pub(super) fn exclusions(bytes: &[u8]) -> Result<Vec<String>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Issue::Unsupported)?;
    let status = crate::status::parse_status(text).map_err(|_| Issue::Unavailable)?;
    if status.conflicted.len() > MAX_FILES
        || status.conflicted.iter().map(String::len).sum::<usize>() > MAX_NAMES
    {
        return Err(Issue::TooLarge);
    }
    status
        .conflicted
        .into_iter()
        .map(|path| {
            if !plain(&path) {
                return Err(Issue::Unsupported);
            }
            Ok(format!(":(literal,exclude){path}"))
        })
        .collect()
}

/// With --no-renames each changed half has independent X/Y flags. The raw diff above
/// supplies any actual pair and the endpoints at which its flags were observed.
pub(super) fn statuses(changes: &mut Changes, bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| Issue::Unsupported)?;
    let moves: BTreeMap<_, _> = changes
        .iter()
        .filter_map(|(new, c)| c.old_path.clone().map(|old| (old, new.clone())))
        .collect();
    for (at, row) in text.split_terminator('\0').enumerate() {
        if at >= MAX_FILES * 2 {
            return Err(Issue::TooLarge);
        }
        let (xy, path) = if let Some(path) = row.strip_prefix("? ") {
            ("??", path)
        } else {
            let count = if row.starts_with("u ") { 11 } else { 9 };
            let mut parts = row.splitn(count, ' ');
            parts.next();
            let xy = parts.next().ok_or(Issue::Unavailable)?;
            let path = parts.last().ok_or(Issue::Unavailable)?;
            (xy, path)
        };
        if !plain(path) || xy.len() != 2 {
            return Err(Issue::Unsupported);
        }
        let untracked = xy == "??";
        let conflicted = row.starts_with("u ");
        let end = if untracked || conflicted {
            path
        } else {
            moves.get(path).map_or(path, String::as_str)
        };
        let file = changes.entry(end.to_owned()).or_insert_with(|| {
            // A staged change can be undone in the worktree, leaving no net hunk.
            let mut change = Change::new(if untracked {
                ChangeStatus::Added
            } else {
                ChangeStatus::Modified
            });
            if !untracked {
                change.issue = Some(Issue::Unsupported);
            }
            change
        });
        if conflicted {
            file.conflicted = true;
            file.status = ChangeStatus::Unmerged;
            file.issue = Some(Issue::Unsupported);
        } else if untracked {
            file.untracked = true;
            if file.status == ChangeStatus::Deleted {
                // A deleted path recreated outside the index is not a simple deletion.
                file.status = ChangeStatus::Modified;
                file.issue = Some(Issue::Unsupported);
            }
        } else {
            file.staged |= xy.as_bytes()[0] != b'.';
            file.unstaged |= xy.as_bytes()[1] != b'.';
        }
        if file.issue.is_some() {
            file.edits.clear();
        }
    }
    Ok(())
}
