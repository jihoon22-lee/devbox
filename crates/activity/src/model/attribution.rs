//! Match complete project paths first, then distinct names in the privacy-filtered title.
//! A collision or two unrelated project references leave the session unassigned.
use super::{
    place::{Machine, localize},
    privacy::REDACTED,
};

static NOWHERE: Machine = Machine::unknown();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMatch {
    pub project_id: String,
    basenames: Vec<String>,
    roots: Vec<String>,
}

impl ProjectMatch {
    /// Use only registered paths, never resolve a title against the filesystem.
    pub fn folder(
        project_id: String,
        path: String,
        distro: Option<&str>,
        mut aliases: Vec<String>,
    ) -> Option<Self> {
        if path == "/" {
            // The filesystem root has no folder name and must not claim every absolute path.
            return Some(Self {
                project_id,
                basenames: aliases,
                roots: Vec::new(),
            });
        }
        let name = path.rsplit('/').next()?;
        if !path.starts_with('/') || name.is_empty() {
            return None;
        }
        aliases.insert(0, name.to_owned());
        let mut roots = Vec::new();
        if let Some(suffix) = path.strip_prefix("/mnt/")
            && let Some((drive, rest)) = suffix.split_once('/')
            && drive.len() == 1
            && drive.as_bytes()[0].is_ascii_lowercase()
        {
            roots.push(format!("{drive}:/{rest}"));
        }
        if let Some(distro) = distro.filter(|s| !s.is_empty() && !s.contains(['/', '\\'])) {
            roots.push(format!("//wsl.localhost/{distro}{path}"));
            roots.push(format!("//wsl$/{distro}{path}"));
        }
        roots.push(path);
        Some(Self {
            project_id,
            basenames: aliases,
            roots,
        })
    }

    #[cfg(test)]
    pub(crate) fn named(project_id: &str, names: &[&str]) -> Self {
        Self {
            project_id: project_id.into(),
            basenames: names.iter().map(|name| (*name).to_owned()).collect(),
            roots: Vec::new(),
        }
    }
}

pub(super) fn boundary(ch: char) -> bool {
    // Punctuation internal to file names (., -, _, /) and combining marks are not boundaries.
    ch.is_whitespace() || "()[]{}<>\"'‘’“”|,:;=·•—–「」【】".contains(ch)
}

fn absolute(text: &str) -> bool {
    text.starts_with('/')
        || (text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && text.as_bytes().get(1..3) == Some(b":/"))
}

fn closing_delimiter(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 1;
    for (offset, ch) in text.char_indices() {
        if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(offset);
            }
        } else if ch == open {
            depth += 1;
        }
    }
    None
}

/// Check a quoted path as a single candidate, excluding its contents from the
/// later title-label pass even if no project owns that path.
fn wrapped_paths(title: &str) -> (Vec<&str>, String) {
    let mut paths = Vec::new();
    let mut plain = String::with_capacity(title.len());
    let mut cursor = 0;
    for (start, open) in title.char_indices() {
        if start < cursor {
            continue;
        }
        let close = match open {
            '"' | '\'' => open,
            '‘' => '’',
            '“' => '”',
            '「' => '」',
            '(' => ')',
            '[' => ']',
            '【' => '】',
            '{' => '}',
            '<' => '>',
            _ => continue,
        };
        let from = start + open.len_utf8();
        if !absolute(&title[from..]) {
            continue;
        }
        plain.push_str(&title[cursor..start]);
        plain.push('|');
        let Some(length) = closing_delimiter(&title[from..], open, close) else {
            return (paths, plain);
        };
        let end = from + length;
        paths.push(&title[from..end]);
        cursor = end + close.len_utf8();
    }
    plain.push_str(&title[cursor..]);
    (paths, plain)
}

fn matches_path(title: &str, root: &str, wrapped: bool) -> bool {
    let Some(prefix) = title.get(..root.len()) else {
        return false;
    };
    let drive = root.as_bytes().get(1) == Some(&b':');
    if !(prefix == root || (drive && prefix.eq_ignore_ascii_case(root))) {
        return false;
    }
    let tail = &title[root.len()..];
    if !tail.starts_with('/') {
        // Spaces and opening parentheses can continue a sibling's folder name.
        // Require an actual title separator or the end of a quoted/bracketed path.
        if wrapped {
            return tail.is_empty();
        }
        let unwrapped = tail.trim_start_matches(|c| ")]}>\"'’”」】".contains(c));
        let rest = unwrapped.trim_start();
        if rest.is_empty() || (tail.len() != unwrapped.len() && rest.len() < unwrapped.len()) {
            return true;
        }
        // A separator followed by another part of the same path (e.g. " - Copy/src")
        // does not end the directory. Separate absolute paths are evaluated independently.
        let Some(separator) = rest.chars().next() else {
            return false;
        };
        if !matches!(separator, '|' | '—' | '–' | '·' | '•')
            && !(rest.len() < unwrapped.len() && rest.starts_with("- "))
        {
            return false;
        }
        let label = rest[separator.len_utf8()..]
            .trim_start()
            .split(['|', '—', '–', '·', '•'])
            .next()
            .unwrap_or_default();
        return !label.contains('/') || absolute(label);
    }
    // A title with traversal is not a canonical descendant.
    !tail.split('/').any(|part| {
        part == ".."
            || part
                .strip_prefix("..")
                .and_then(|s| s.chars().next())
                .is_some_and(boundary)
    })
}

pub(crate) struct Matcher<'a> {
    machine: &'a Machine,
    roots: Vec<(&'a str, &'a ProjectMatch)>,
    names: Vec<(String, &'a ProjectMatch)>,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(profiles: &'a [ProjectMatch], machine: &'a Machine) -> Self {
        let mut roots = Vec::new();
        let mut names = Vec::new();
        for p in profiles {
            for root in &p.roots {
                roots.push((root.as_str(), p));
            }
            for name in &p.basenames {
                if !name.trim().is_empty() {
                    names.push((name.to_lowercase(), p));
                }
            }
        }
        // At each path position only its deepest registered directory can own it.
        roots.sort_by_key(|(root, _)| std::cmp::Reverse(root.len()));
        Self {
            machine,
            roots,
            names,
        }
    }

    pub(crate) fn find(&self, title: &str) -> Option<&'a ProjectMatch> {
        let title = title.replace(REDACTED, "\0").replace('\\', "/");
        let mut title = localize(&title, self.machine)?;
        let mut found: Option<&ProjectMatch> = None;
        if title.contains('/') {
            // A query parameter may itself look like an absolute project path.
            let separators = ['|', '—', '–', '·', '•'];
            if title.contains("://") {
                title = title
                    .split(separators)
                    .filter(|part| !part.contains("://"))
                    .collect::<Vec<_>>()
                    .join("|");
            }
            let (wrapped, plain) = wrapped_paths(&title);
            let starts = plain.char_indices().filter_map(|(start, _)| {
                let tail = &plain[start..];
                if !absolute(tail)
                    || plain[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| !boundary(c) || c == ':')
                {
                    return None;
                }
                Some((tail, false))
            });
            for (tail, exact) in wrapped.into_iter().map(|path| (path, true)).chain(starts) {
                let mut longest = None;
                for &(root, project) in &self.roots {
                    if longest.is_some_and(|len| len > root.len()) {
                        break;
                    }
                    if !matches_path(tail, root, exact) {
                        continue;
                    }
                    if found.is_some_and(|other| other.project_id != project.project_id) {
                        return None;
                    }
                    found = Some(project);
                    longest = Some(root.len());
                }
            }
            if found.is_some() {
                return found;
            }
            // Keep separate editor labels, never infer from words inside an unrelated path.
            title = plain
                .replace(" - ", "|")
                .split(separators)
                .filter(|part| !part.contains('/'))
                .collect::<Vec<_>>()
                .join("|");
        }
        let lower = title.to_lowercase();
        for (name, project) in &self.names {
            if lower.match_indices(name).any(|(start, _)| {
                lower[..start].chars().next_back().is_none_or(boundary)
                    && lower[start + name.len()..]
                        .chars()
                        .next()
                        .is_none_or(boundary)
            }) {
                if found.is_some_and(|other| other.project_id != project.project_id) {
                    return None;
                }
                found = Some(*project);
            }
        }
        found
    }
}

/// 귀속 결과 하나.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[derive(ts_rs::TS)]
pub struct Attribution {
    pub project_id: String,
    pub sessions: usize,
    pub duration_ms: i64,
}

/// Return the one project identified by the displayed title.
pub fn attribute_title<'a>(title: &str, profiles: &'a [ProjectMatch]) -> Option<&'a ProjectMatch> {
    Matcher::new(profiles, &NOWHERE).find(title)
}

/// 세션 목록을 프로젝트별로 집계한다. 미귀속은 별도로 반환한다.
pub fn attribute_sessions(
    sessions: &[(String, String, i64)], // (app, title, duration_ms)
    profiles: &[ProjectMatch],
) -> (Vec<Attribution>, Attribution) {
    use std::collections::HashMap;
    let mut map: HashMap<String, (usize, i64)> = HashMap::new();
    let mut unattributed = (0usize, 0i64);
    let matcher = Matcher::new(profiles, &NOWHERE);
    for (_app, title, duration) in sessions {
        match matcher.find(title) {
            Some(profile) => {
                let entry = map.entry(profile.project_id.clone()).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += duration;
            }
            None => {
                unattributed.0 += 1;
                unattributed.1 += duration;
            }
        }
    }
    let mut attributed: Vec<Attribution> = map
        .into_iter()
        .map(|(project_id, (sessions, duration_ms))| Attribution {
            project_id,
            sessions,
            duration_ms,
        })
        .collect();
    attributed.sort_by_key(|a| std::cmp::Reverse(a.duration_ms));
    (
        attributed,
        Attribution {
            project_id: "unattributed".into(),
            sessions: unattributed.0,
            duration_ms: unattributed.1,
        },
    )
}

#[cfg(test)]
mod quality;

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, names: &[&str]) -> ProjectMatch {
        ProjectMatch::named(id, names)
    }

    #[test]
    fn matches_basename_in_title() {
        let profiles = [
            profile("devbox", &["devbox"]),
            profile("familycard", &["familycard"]),
        ];
        assert_eq!(
            attribute_title("devbox — app.tsx — VS Code", &profiles)
                .expect("ported assertion")
                .project_id,
            "devbox"
        );
        assert_eq!(
            attribute_title("FamilyCard - Main.java - IntelliJ", &profiles)
                .expect("ported assertion")
                .project_id,
            "familycard"
        );
    }

    #[test]
    fn longest_basename_wins() {
        let profiles = [
            profile("outer", &["devbox"]),
            profile("inner", &["devbox-api"]),
        ];
        assert_eq!(
            attribute_title("devbox-api — readme", &profiles)
                .expect("ported assertion")
                .project_id,
            "inner"
        );
    }

    #[test]
    fn unmatched_long_alias_does_not_override_a_more_specific_match() {
        let profiles = [
            profile("outer", &["devbox", "unrelated-very-long-project-alias"]),
            profile("inner", &["devbox-api"]),
        ];
        assert_eq!(
            attribute_title("devbox-api — readme", &profiles)
                .expect("ported assertion")
                .project_id,
            "inner"
        );
    }

    #[test]
    fn case_insensitive() {
        let profiles = [profile("devbox", &["DevBox"])];
        assert!(attribute_title("DEVBOX 작업", &profiles).is_some());
    }

    #[test]
    fn no_match_is_unattributed() {
        let profiles = [profile("devbox", &["devbox"])];
        assert!(attribute_title("chrome — GitHub", &profiles).is_none());
    }

    #[test]
    fn aggregates_without_double_count() {
        let profiles = [profile("devbox", &["devbox"])];
        let sessions = vec![
            ("Code".to_string(), "devbox work".to_string(), 100),
            ("Code".to_string(), "devbox more".to_string(), 200),
            ("chrome".to_string(), "GitHub".to_string(), 300),
            ("chrome".to_string(), "devbox docs".to_string(), 50),
        ];
        let (attributed, unattributed) = attribute_sessions(&sessions, &profiles);
        assert_eq!(attributed[0].project_id, "devbox");
        assert_eq!(attributed[0].sessions, 3); // 중복 없이 3개
        assert_eq!(attributed[0].duration_ms, 350);
        assert_eq!(unattributed.sessions, 1);
        assert_eq!(unattributed.duration_ms, 300);
    }
}
