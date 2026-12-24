//! The guard against notes that cost the HTML parser inside the sanitizer seconds or
//! hundreds of megabytes. Counted from the Markdown events, before anything is written:
//! - depth, as the parser's time grows with its square: Markdown quotes, lists, links,
//!   images, footnotes and emphasis of every kind, plus raw elements still open
//!   ([`MAX_NESTING`]);
//! - the raw tags once more, blind to comments, quotes and raw text, as a backstop for
//!   whatever the reading above gets differently from the parser ([`BACKSTOP`]);
//! - for every element opened, the formatting elements open or left open, because the
//!   parser opens those again in each new block ([`MAX_REOPENED`]).
use crate::render::MAX_NESTING;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::borrow::Borrow;
use std::collections::HashMap;

const BACKSTOP: usize = 1_000;
const MAX_REOPENED: usize = 200_000;

/// Elements that hold nothing, and the ones a body ignores.
const VOID: &[&str] = &[
    "area", "base", "basefont", "bgsound", "body", "br", "col", "embed", "head", "hr", "html",
    "image", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
];
/// Outside a table these are ignored, and inside one they close each other.
const TABLE_PARTS: &[&str] = &["colgroup", "tbody", "td", "tfoot", "th", "thead", "tr"];
const FORMATTING: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];
/// html5ever's special elements: an implied end does not reach past them.
const SPECIAL: &[&str] = &[
    "address",
    "applet",
    "article",
    "aside",
    "blockquote",
    "button",
    "caption",
    "center",
    "colgroup",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "iframe",
    "li",
    "listing",
    "main",
    "marquee",
    "menu",
    "nav",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "ol",
    "p",
    "plaintext",
    "pre",
    "script",
    "section",
    "select",
    "style",
    "summary",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "ul",
    "xmp",
];
/// Opening one of these ends the paragraph before it.
const ENDS_PARAGRAPH: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "plaintext",
    "pre",
    "search",
    "section",
    "summary",
    "table",
    "ul",
    "xmp",
];
/// What follows one of these is text up to its closing tag.
const RAW_TEXT: &[&str] = &[
    "iframe", "noembed", "noframes", "script", "style", "textarea", "title", "xmp",
];

/// The raw elements still open, each with the Markdown block it was opened in.
#[derive(Default)]
struct Open {
    list: Vec<(String, u32)>,
    names: HashMap<String, usize>,
    formatting: usize,
}
impl Open {
    fn push(&mut self, name: &str, block: u32) {
        *self.names.entry(name.to_owned()).or_default() += 1;
        self.formatting += usize::from(FORMATTING.contains(&name));
        self.list.push((name.to_owned(), block));
    }

    fn retain(&mut self, mut keep: impl FnMut(usize, &str, u32) -> bool) {
        let mut index = 0;
        let (names, formatting) = (&mut self.names, &mut self.formatting);
        self.list.retain(|(name, block)| {
            let kept = keep(index, name, *block);
            index += 1;
            if !kept {
                if let Some(count) = names.get_mut(name) {
                    *count -= 1;
                }
                *formatting -= usize::from(FORMATTING.contains(&name.as_str()));
            }
            kept
        });
    }

    /// A closing tag takes back one element of its own name only.
    fn close(&mut self, name: &str) {
        if self.names.get(name).is_some_and(|count| *count > 0)
            && let Some(last) = self.list.iter().rposition(|(open, _)| open == name)
        {
            self.retain(|index, _, _| index != last);
        }
    }

    /// An implied end of the element at `from`: all that is inside goes, except the
    /// formatting elements, which the parser opens again.
    fn end_from(&mut self, from: usize) {
        self.retain(|index, name, _| index < from || FORMATTING.contains(&name));
    }

    fn end_paragraph(&mut self) {
        let found = self
            .list
            .iter()
            .rposition(|(name, _)| SPECIAL.contains(&name.as_str()));
        if let Some(from) = found.filter(|at| self.list[*at].0 == "p") {
            self.end_from(from);
        }
    }

    fn end_item(&mut self, items: &[&str]) {
        let found = self.list.iter().rposition(|(name, _)| {
            let name = name.as_str();
            items.contains(&name)
                || SPECIAL.contains(&name) && !["address", "div", "p"].contains(&name)
        });
        if let Some(from) = found.filter(|at| items.contains(&self.list[*at].0.as_str())) {
            self.end_from(from);
        }
    }
}

/// What a piece of raw HTML leaves the parser inside, up to a later piece.
enum Until {
    Comment,
    RawText(&'static str),
}

#[derive(Default)]
struct Nesting {
    containers: usize,
    emphasis: usize,
    /// The raw elements as the parser is taken to read them.
    read: Open,
    /// Every tag, wherever it is written.
    blind: Open,
    /// The open Markdown blocks, and whether something in one keeps its end from
    /// dropping what was opened in it.
    blocks: Vec<(u32, bool)>,
    last_block: u32,
    reopened: usize,
    until: Option<Until>,
    /// `<svg>` or `<math>` was opened, where `<style>` and the like hold markup.
    foreign: bool,
}
impl Nesting {
    fn too_much(&self) -> bool {
        self.containers + self.read.list.len() > MAX_NESTING
            || self.blind.list.len() > BACKSTOP
            || self.reopened > MAX_REOPENED
    }

    fn element(&mut self) {
        self.reopened = self
            .reopened
            .saturating_add(self.emphasis + self.read.formatting);
    }

    fn block(&self) -> u32 {
        self.blocks.last().map_or(0, |(id, _)| *id)
    }

    /// The parser drops unknown and ordinary inline elements when a paragraph, item,
    /// heading or cell ends.
    fn end_block(&mut self) {
        if let Some((block, false)) = self.blocks.pop() {
            for open in [&mut self.read, &mut self.blind] {
                open.retain(|_, name, at| at != block || FORMATTING.contains(&name));
            }
        }
    }

    /// An element that is not inline: the end of the block around it may not reach what
    /// comes after it.
    fn hold(&mut self, name: &str) {
        let holds = name == "hr"
            || !VOID.contains(&name)
                && !TABLE_PARTS.contains(&name)
                && (SPECIAL.contains(&name)
                    || ENDS_PARAGRAPH.contains(&name)
                    || ["math", "svg"].contains(&name));
        if let Some(block) = self.blocks.last_mut().filter(|_| holds) {
            block.1 = true;
        }
    }

    fn start(&mut self, name: &str) {
        self.element();
        match name {
            "li" => self.read.end_item(&["li"]),
            "dd" | "dt" => self.read.end_item(&["dd", "dt"]),
            "option"
                if self
                    .read
                    .list
                    .last()
                    .is_some_and(|(top, _)| top == "option") =>
            {
                self.read.close("option");
            }
            "math" | "svg" => self.foreign = true,
            _ => {}
        }
        if ENDS_PARAGRAPH.contains(&name) {
            self.read.end_paragraph();
        }
        if !VOID.contains(&name) && !TABLE_PARTS.contains(&name) {
            self.read.push(name, self.block());
        }
    }

    fn end(&mut self, name: &str) {
        let implied: &[&str] = match name {
            "ruby" => &["rb", "rp", "rt", "rtc"],
            "select" => &["optgroup", "option"],
            _ => &[],
        };
        if !implied.is_empty() && self.read.names.get(name).is_some_and(|count| *count > 0) {
            self.read.retain(|_, open, _| !implied.contains(&open));
        }
        self.read.close(name);
    }

    /// Every `<name` and `</name` of one raw piece.
    fn count_blind(&mut self, html: &str) -> bool {
        for (at, _) in html.match_indices('<') {
            let tag = &html.as_bytes()[at + 1..];
            let closing = tag.first() == Some(&b'/');
            let tag = &tag[usize::from(closing)..];
            if !tag.first().is_some_and(u8::is_ascii_alphabetic) {
                continue;
            }
            // Cut short so that names without an end cost no more than the text.
            let name: Vec<u8> = tag
                .iter()
                .take(32)
                .take_while(|&&b| !b.is_ascii_whitespace() && b != b'/' && b != b'>')
                .map(u8::to_ascii_lowercase)
                .collect();
            let name = String::from_utf8_lossy(&name);
            self.hold(&name);
            if closing {
                self.blind.close(&name);
            } else if !VOID.contains(&&*name) && !TABLE_PARTS.contains(&&*name) {
                self.blind.push(&name, self.block());
                if self.too_much() {
                    return true;
                }
            }
        }
        false
    }

    /// The tags of one raw piece as the tokenizer finds them, past comments, quoted
    /// values and raw text.
    fn count_read(&mut self, html: &str) -> bool {
        let mut rest = match self.until {
            None => Some(html),
            Some(Until::Comment) => after_comment(html),
            Some(Until::RawText(name)) => closing_tag(html, name),
        };
        if rest.is_some() {
            self.until = None;
        }
        while let Some(html) = rest {
            let Some(open) = html.find('<') else {
                break;
            };
            let html = &html[open + 1..];
            if let Some(comment) = html.strip_prefix("!--") {
                rest = comment
                    .strip_prefix('>')
                    .or_else(|| comment.strip_prefix("->"))
                    .or_else(|| after_comment(comment));
                if rest.is_none() {
                    self.until = Some(Until::Comment);
                }
                continue;
            }
            let closing = html.starts_with('/');
            let tag = &html[usize::from(closing)..];
            if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
                // `<!`, `<?` and `</ ` open a comment that the next `>` ends.
                rest = if closing || html.starts_with(['!', '?']) {
                    html.split_once('>').map(|(_, after)| after)
                } else {
                    Some(html)
                };
                continue;
            }
            let length = tag
                .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                .unwrap_or(tag.len());
            let name = tag[..length].to_ascii_lowercase();
            // A tag left unfinished is finished by the `>` of whatever is written next.
            rest = tag_end(&tag[length..]).map(|end| &tag[length + end..]);
            if closing {
                self.end(&name);
                continue;
            }
            self.start(&name);
            if self.too_much() {
                return true;
            }
            if let Some(&raw) = RAW_TEXT.iter().find(|raw| **raw == name)
                && !self.foreign
            {
                rest = rest.and_then(|after| closing_tag(after, raw));
                if rest.is_none() {
                    self.until = Some(Until::RawText(raw));
                }
            }
        }
        self.too_much()
    }

    fn raw(&mut self, html: &str) -> bool {
        self.count_blind(html) || self.count_read(html)
    }

    fn markdown(&mut self, event: &Event, block: &mut String) -> bool {
        match event {
            Event::Start(Tag::HtmlBlock) => {}
            Event::Start(tag) => {
                self.element();
                match tag {
                    Tag::Emphasis | Tag::Strong | Tag::Link { .. } => {
                        self.emphasis += 1;
                        self.containers += 1;
                    }
                    Tag::BlockQuote(_)
                    | Tag::List(_)
                    | Tag::Strikethrough
                    | Tag::Image { .. }
                    | Tag::FootnoteDefinition(_) => self.containers += 1,
                    Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell => {
                        self.last_block += 1;
                        self.blocks.push((self.last_block, false));
                    }
                    _ => {}
                }
            }
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link) => {
                self.emphasis -= 1;
                self.containers -= 1;
            }
            Event::End(
                TagEnd::BlockQuote(_)
                | TagEnd::List(_)
                | TagEnd::Strikethrough
                | TagEnd::Image
                | TagEnd::FootnoteDefinition,
            ) => self.containers -= 1,
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableCell,
            ) => self.end_block(),
            // One block arrives line by line, and a tag or comment may span lines.
            Event::Html(line) => block.push_str(line),
            Event::End(TagEnd::HtmlBlock) => {
                let much = self.raw(block);
                block.clear();
                return much;
            }
            Event::InlineHtml(tag) => return self.raw(tag),
            Event::End(_) | Event::Text(_) => {}
            _ => self.element(),
        }
        self.too_much()
    }
}

/// What follows the end of a comment.
fn after_comment(html: &str) -> Option<&str> {
    html.match_indices('>')
        .find(|(at, _)| html[..*at].ends_with("--") || html[..*at].ends_with("--!"))
        .map(|(at, _)| &html[at + 1..])
}

/// The rest from the closing tag of a raw text element.
fn closing_tag<'a>(html: &'a str, name: &str) -> Option<&'a str> {
    html.match_indices("</")
        .find(|(at, _)| {
            let after = &html.as_bytes()[at + 2..];
            after.len() >= name.len()
                && after[..name.len()].eq_ignore_ascii_case(name.as_bytes())
                && after
                    .get(name.len())
                    .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        })
        .map(|(at, _)| &html[at..])
}

/// The length up to and including the `>` that ends a tag, read as attributes: a quote
/// only quotes where a value starts, and a `=` may start a name.
fn tag_end(attributes: &str) -> Option<usize> {
    #[derive(Clone, Copy)]
    enum At {
        BeforeName,
        Name,
        AfterName,
        BeforeValue,
        Quoted(u8),
        Unquoted,
    }
    let mut state = At::BeforeName;
    for (index, c) in attributes.bytes().enumerate() {
        let space = c.is_ascii_whitespace();
        state = match (state, c) {
            (At::Quoted(quote), _) if c == quote => At::BeforeName,
            (At::Quoted(quote), _) => At::Quoted(quote),
            (_, b'>') => return Some(index + 1),
            (At::BeforeName | At::Name | At::AfterName, b'/') => At::BeforeName,
            (At::Name | At::AfterName, b'=') => At::BeforeValue,
            (At::Name, _) if space => At::AfterName,
            (At::BeforeName | At::AfterName | At::BeforeValue, _) if space => state,
            (At::BeforeValue, b'"' | b'\'') => At::Quoted(c),
            (At::BeforeValue, _) => At::Unquoted,
            (At::Unquoted, _) if space => At::BeforeName,
            (At::Unquoted, _) => At::Unquoted,
            (At::BeforeName | At::Name | At::AfterName, _) => At::Name,
        };
    }
    None
}

/// Whether a note nests or repeats beyond what is rendered.
pub(crate) fn too_deep<'a>(events: impl Iterator<Item = impl Borrow<Event<'a>>>) -> bool {
    let mut nesting = Nesting::default();
    let mut block = String::new();
    events
        .into_iter()
        .any(|event| nesting.markdown(event.borrow(), &mut block))
}
