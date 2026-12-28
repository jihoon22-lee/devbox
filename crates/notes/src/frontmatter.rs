//! Minimal frontmatter reader (`title`, `tags`) without a YAML library.
//! Ported from v0.9.0 `knowledge-vault-engine/core/frontmatter.rs`.

/// Metadata read from a note's frontmatter.
#[derive(Debug, Clone, Default)]
pub struct DocMeta {
    pub title: Option<String>,
    pub tags: Vec<String>,
}

fn parse_scalar(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.starts_with('"')
        && trimmed.ends_with('"')
        && let Ok(decoded) = serde_json::from_str::<String>(trimmed)
    {
        return decoded;
    }
    trimmed.trim_matches('"').to_string()
}

/// Splits frontmatter from the body; the body keeps its original bytes.
/// ```text
/// ---
/// title: Tauri study
/// tags: [rust, tauri]
/// ---
/// body...
/// ```
pub fn parse(content: &str) -> (DocMeta, &str) {
    let Some((front, body)) = split(content) else {
        return (DocMeta::default(), content);
    };
    let mut meta = DocMeta::default();

    for line in front.lines() {
        if let Some(v) = line.strip_prefix("title:") {
            meta.title = Some(parse_scalar(v));
        } else if let Some(v) = line.strip_prefix("tags:") {
            let v = v.trim();
            // `[a, b]`, a single value, or `- a` items on the following lines.
            if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                meta.tags = inner
                    .split(',')
                    .map(parse_scalar)
                    .filter(|t| !t.is_empty())
                    .collect();
            } else if !v.is_empty() && !v.starts_with('-') {
                meta.tags.push(parse_scalar(v));
            } else if v.is_empty() {
                let items: Vec<String> = front
                    .lines()
                    .skip_while(|l| !l.trim_start().starts_with("tags:"))
                    .skip(1)
                    .take_while(|l| l.trim_start().starts_with('-'))
                    .map(|l| parse_scalar(l.trim().trim_start_matches('-')))
                    .filter(|t| !t.is_empty())
                    .collect();
                meta.tags = items;
            }
        }
    }
    (meta, body)
}

/// The reader needs the boundary, but not a decoded title or tag list.
pub(crate) fn body(content: &str) -> &str {
    split(content).map_or(content, |(_, body)| body)
}

fn split(content: &str) -> Option<(&str, &str)> {
    let rest = content
        .strip_prefix("---\r\n")
        .or_else(|| content.strip_prefix("---\n"))?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let fence = line.strip_suffix('\n').unwrap_or(line);
        let fence = fence.strip_suffix('\r').unwrap_or(fence);
        if fence == "---" {
            // A source mark counts the original line ending after the fence.
            return Some((&rest[..offset], &rest[offset + 3..]));
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_title_and_tags() {
        let content = "---\ntitle: Hello\n---\n\n# Body\n";
        let (meta, body) = parse(content);
        assert_eq!(meta.title.as_deref(), Some("Hello"));
        assert!(body.contains("# Body"));
    }

    #[test]
    fn parses_inline_tag_list() {
        let content = "---\ntags: [rust, tauri]\n---\nbody";
        let (meta, _) = parse(content);
        assert_eq!(meta.tags, vec!["rust", "tauri"]);
    }

    #[test]
    fn parses_json_quoted_capture_scalars() {
        let content = r##"---
title: "Release: \"stable\""
tags: ["C:\\tools", "#rust"]
---
body"##;
        let (meta, _) = parse(content);
        assert_eq!(meta.title.as_deref(), Some(r#"Release: "stable""#));
        assert_eq!(meta.tags, vec![r"C:\tools", "#rust"]);
    }

    #[test]
    fn parses_dash_tags() {
        let content = "---\ntags:\n  - rust\n  - wsl\n---\nbody";
        let (meta, _) = parse(content);
        assert_eq!(meta.tags, vec!["rust", "wsl"]);
    }

    #[test]
    fn parses_crlf_frontmatter_without_rewriting_the_body() {
        let content = "---\r\ntitle: Windows\r\ntags: [rust, windows]\r\n---\r\n\r\n# Body\r\n";
        let (meta, body) = parse(content);
        assert_eq!(meta.title.as_deref(), Some("Windows"));
        assert_eq!(meta.tags, ["rust", "windows"]);
        assert_eq!(body, "\r\n\r\n# Body\r\n");
    }

    #[test]
    fn closing_frontmatter_fence_must_be_an_entire_line() {
        let content = "---\ntitle: preserved\n---not-a-fence\nbody";
        let (meta, body) = parse(content);
        assert!(meta.title.is_none());
        assert_eq!(body, content);
        let (meta, body) = parse("---\ntitle: Valid\n---");
        assert_eq!(meta.title.as_deref(), Some("Valid"));
        assert_eq!(body, "");
    }

    #[test]
    fn no_frontmatter_returns_default() {
        let (meta, body) = parse("# just body");
        assert!(meta.title.is_none());
        assert!(meta.tags.is_empty());
        assert_eq!(body, "# just body");
    }

    /// Where the body starts, in UTF-16 units of the file. The app's tests use the same numbers.
    #[test]
    fn awkward_front_matter_ends_where_listed() {
        const FRONT: usize = 34;
        const FRONT_OPEN: usize = 0;
        for (content, expected) in [
            (include_str!("../tests/fixtures/awkward/front.md"), FRONT),
            (
                include_str!("../tests/fixtures/awkward/front-open.md"),
                FRONT_OPEN,
            ),
        ] {
            let (_, body) = parse(content);
            let front = &content[..content.len() - body.len()];
            assert_eq!(front.encode_utf16().count(), expected);
        }
    }
}
