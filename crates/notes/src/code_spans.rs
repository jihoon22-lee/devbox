//! Byte ranges of a note that are not prose for links: code blocks (fenced and
//! indented), inline code and HTML comments, as pulldown-cmark reads them (the
//! renderer's options). Wiki links starting inside them are neither indexed
//! (backlinks) nor rewritten by a rename: both use [`crate::links::parse_wikilinks`].
//! Comments are excluded because the rendered note does not show them.
use crate::render::OPTIONS;
use pulldown_cmark::{Event, Parser, Tag};
use std::ops::Range;

#[cfg(test)]
thread_local! { static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub fn excluded(content: &str) -> Vec<Range<usize>> {
    #[cfg(test)]
    PARSES.set(PARSES.get() + 1);
    let body = crate::frontmatter::body(content);
    let base = content.len() - body.len();
    Parser::new_ext(body, OPTIONS)
        .into_offset_iter()
        .filter_map(|(event, range)| hidden(body, base, &event, &range))
        .collect()
}

/// Shared by indexing and the reader, which already has the Markdown events.
pub(crate) fn hidden(
    body: &str,
    base: usize,
    event: &Event<'_>,
    range: &Range<usize>,
) -> Option<Range<usize>> {
    let hide = match event {
        Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => true,
        Event::Start(Tag::HtmlBlock) | Event::Html(_) | Event::InlineHtml(_) => {
            body[range.clone()].trim_start().starts_with("<!--")
        }
        _ => false,
    };
    hide.then_some(base + range.start..base + range.end)
}

#[cfg(test)]
mod tests {
    use crate::links::parse_wikilinks;

    #[test]
    fn reading_never_parses_markdown_again_just_to_exclude_code() {
        let before = super::PARSES.get();
        for note in [
            "단락 \n\n[링크](x.md)\n",
            r"\[[escaped]] and `[[code]]`",
            "[[unfinished\n",
        ] {
            assert!(parse_wikilinks(note).is_empty());
        }
        let text = "    [[ignored]]\n\n[[valid]] and <!-- [[ignored]] -->\n";
        let (html, _) = crate::reading::render_reading(
            text,
            &|_| crate::render::ImageResult::NotFound,
            crate::render::Budget::default(),
        )
        .expect("reading");
        assert_eq!(html.matches("data-wiki=").count(), 1);
        assert_eq!(super::PARSES.get() - before, 0);
    }

    #[test]
    fn indented_code_and_comments_hide_links_but_lazy_continuations_do_not() {
        let text = "[[a]]\n\n    [[b]]\n\n<!-- [[c]] -->\n\nx <!-- [[d]] --> `[[e]]`\n\np\n    [[f]]\n\n<!--\n[[g]]\n-->\n";
        let keys: Vec<String> = parse_wikilinks(text)
            .into_iter()
            .filter_map(|l| l.target_key)
            .collect();
        assert_eq!(keys, ["a", "f"]);
    }
}
