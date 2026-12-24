//! How deep a note body nests: quotes, lists and raw HTML tags. Counted before the
//! sanitizer runs, so that a note that would stall it is refused at once.
use crate::render::MAX_NESTING;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::borrow::Borrow;
use std::collections::HashMap;

/// Elements that are empty or whose closing tag may be left out: they do not add up.
const UNNESTED: [&str; 31] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track", "wbr", "p", "li", "dt", "dd", "td", "th", "tr", "thead", "tbody", "tfoot",
    "colgroup", "option", "optgroup", "rp", "rt", "body",
];

#[derive(Default)]
struct Nesting {
    containers: usize,
    /// Open raw elements by name, so that a stray closing tag takes no level back.
    open: HashMap<String, usize>,
    raw: usize,
}
impl Nesting {
    fn too_deep(&self) -> bool {
        self.containers + self.raw > MAX_NESTING
    }

    /// Counts the tags of one raw HTML piece, skipping comments and quoted values.
    fn tags(&mut self, html: &str) -> bool {
        let mut rest = html;
        while let Some(found) = rest.find('<') {
            rest = &rest[found + 1..];
            if let Some(comment) = rest.strip_prefix("!--") {
                if let Some(after) = comment.strip_prefix('>') {
                    rest = after;
                    continue;
                }
                let Some(end) = comment.find("-->") else {
                    break;
                };
                rest = &comment[end + 3..];
                continue;
            }
            let closing = rest.starts_with('/');
            let tag = &rest[usize::from(closing)..];
            if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let length = tag
                .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                .unwrap_or(tag.len());
            let Some(end) = tag_end(&tag[length..]) else {
                break;
            };
            let name = tag[..length].to_ascii_lowercase();
            rest = &tag[length + end..];
            if UNNESTED.contains(&name.as_str()) {
                continue;
            }
            if !closing {
                *self.open.entry(name).or_default() += 1;
                self.raw += 1;
                if self.too_deep() {
                    return true;
                }
            } else if let Some(count) = self.open.get_mut(&name).filter(|count| **count > 0) {
                *count -= 1;
                self.raw -= 1;
            }
        }
        false
    }
}

/// The length up to and including the `>` that ends a tag.
fn tag_end(attributes: &str) -> Option<usize> {
    let mut quote = None;
    let mut after_equals = false;
    for (index, c) in attributes.bytes().enumerate() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == b'>' => return Some(index + 1),
            None if after_equals && matches!(c, b'"' | b'\'') => {
                quote = Some(c);
                after_equals = false;
            }
            None if c == b'=' => after_equals = true,
            None if !c.is_ascii_whitespace() => after_equals = false,
            None => {}
        }
    }
    None
}

/// Whether quotes, lists and raw tags nest beyond [`MAX_NESTING`].
pub(crate) fn too_deep<'a>(events: impl Iterator<Item = impl Borrow<Event<'a>>>) -> bool {
    let mut nesting = Nesting::default();
    let mut block = String::new();
    for event in events {
        let deep = match event.borrow() {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) => {
                nesting.containers += 1;
                nesting.too_deep()
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) => {
                nesting.containers -= 1;
                false
            }
            // One block arrives line by line, and a tag or comment may span lines.
            Event::Html(line) => {
                block.push_str(line);
                false
            }
            Event::End(TagEnd::HtmlBlock) => {
                let deep = nesting.tags(&block);
                block.clear();
                deep
            }
            Event::InlineHtml(tag) => nesting.tags(tag),
            _ => false,
        };
        if deep {
            return true;
        }
    }
    false
}
