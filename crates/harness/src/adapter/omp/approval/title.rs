//! What an approval says independently of the start that supplied its arguments.

use super::{elided, of_omp};
use serde_json::{Map, Value};

/// A shortened value must have something left to compare. Check both sides
/// of the gap. A frame cut or another gap has no unambiguous representation.
fn matches_visible(value: &str, shown: &str) -> bool {
    if !elided(shown) {
        return value == shown;
    }
    let Some((prefix, rest)) = shown.split_once("[…") else {
        return false;
    };
    let Some((count, suffix)) = rest.split_once("ch elided…]") else {
        return false;
    };
    !count.is_empty()
        && count.bytes().all(|b| b.is_ascii_digit())
        && !elided(suffix)
        && (!prefix.is_empty() || !suffix.is_empty())
        && value
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
            .is_some_and(|gap| !gap.is_empty())
}

fn task<'a>(
    args: &Map<String, Value>,
    first: &'a str,
    lines: impl Iterator<Item = &'a str>,
) -> bool {
    let mut lines = std::iter::once(first).chain(lines).peekable();
    if lines.peek() == Some(&"Context:") {
        lines.next();
        let Some(context) = args.get("context").and_then(Value::as_str) else {
            return false;
        };
        let shown = lines
            .by_ref()
            .take(context.split('\n').count())
            .collect::<Vec<_>>();
        if !matches_visible(context, &shown.join("\n")) {
            return false;
        }
    }
    let batch = args
        .get("tasks")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty());
    let header = lines.next_if(|l| l.starts_with("Batch agents: "));
    if batch.is_some() != header.is_some() {
        return false;
    }
    let tasks: Vec<_> = match batch {
        Some(parts) => parts.iter().filter_map(Value::as_object).collect(),
        None => vec![args],
    };
    if batch.is_some_and(|b| tasks.len() != b.len()) {
        return false;
    }
    let mut names = Vec::<(&str, usize)>::new();
    for (i, part) in tasks.iter().enumerate() {
        let text = |key: &str| {
            part.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        };
        if let Some(name) = lines.next_if(|l| l.starts_with("Name: "))
            && !text("name").is_some_and(|n| matches_visible(n, &name[6..]))
        {
            return false;
        }
        let agent = lines.next_if(|l| l.starts_with("Agent: ")).map(|s| &s[7..]);
        let expected = text("agent").or_else(|| {
            args.get("agent")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        });
        if expected.is_some() && agent != expected {
            return false;
        }
        if let Some(name) = agent {
            if name.trim().is_empty() || elided(name) {
                return false;
            }
            if let Some((_, count)) = names.iter_mut().find(|(n, _)| *n == name) {
                *count += 1;
            } else {
                names.push((name, 1));
            }
        } else if batch.is_some() {
            return false;
        }
        if !matches!(lines.next(), Some("Task:" | "Assignment:")) {
            return false;
        }
        let assignment = match (text("task"), text("assignment")) {
            (Some(task), None) | (None, Some(task)) => task,
            _ => return false,
        };
        let mut shown = Vec::new();
        while let Some(line) = lines.next_if(|l| {
            i + 1 == tasks.len() || (!l.starts_with("Name: ") && !l.starts_with("Agent: "))
        }) {
            shown.push(line);
        }
        if !matches_visible(assignment, &shown.join("\n")) {
            return false;
        }
    }
    if let Some(header) = header {
        let agents = names
            .into_iter()
            .map(|(name, n)| format!("{name} ×{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        if header != format!("Batch agents: {agents}") {
            return false;
        }
    }
    lines.next().is_none()
}

/// Compare the title with the start before hiding any repeated arguments.
pub(super) fn consistent(tool: &str, args: &Map<String, Value>, title: &str) -> bool {
    let mut lines = title.split('\n').skip(1).skip_while(|line| of_omp(line));
    let Some(first) = lines.next() else {
        return tool != "task";
    };
    let agrees = |key: &str, shown: &str| {
        let Some(value) = args.get(key).and_then(Value::as_str) else {
            return false;
        };
        matches_visible(value, shown)
    };
    match tool {
        "task" => task(args, first, lines),
        "bash" => {
            let Some(start) = first.strip_prefix("Command: ") else {
                return false;
            };
            agrees(
                "command",
                &std::iter::once(start)
                    .chain(lines)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "edit" if first.starts_with("File: ") => {
            let path = first.trim_start_matches("File: ");
            agrees("path", path)
                || args
                    .get("input")
                    .and_then(Value::as_str)
                    .is_some_and(|input| {
                        input
                            .lines()
                            .any(|line| line.strip_prefix("@@:open ") == Some(path))
                    })
        }
        "eval" if first.starts_with("Language: ") => {
            lines.next() == Some("Code:") && agrees("code", &lines.collect::<Vec<_>>().join("\n"))
        }
        "read" if first.starts_with("Path: ") => agrees("path", &first["Path: ".len()..]),
        "write" => {
            let Some(path) = first.strip_prefix("Path: ") else {
                return false;
            };
            agrees("path", path)
                && (lines.next() != Some("Content:")
                    || agrees("content", &lines.collect::<Vec<_>>().join("\n")))
        }
        _ if first == "Arguments:" => {
            let body = lines.collect::<Vec<_>>().join("\n");
            if elided(&body) {
                [
                    serde_json::to_string_pretty(args),
                    serde_json::to_string(args),
                ]
                .into_iter()
                .flatten()
                .any(|whole| matches_visible(&whole, &body))
            } else {
                serde_json::from_str::<Map<String, Value>>(&body).is_ok_and(|shown| shown == *args)
            }
        }
        _ => true,
    }
}
