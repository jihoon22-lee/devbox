//! The reading view of a note: the preview's renderer plus what the app needs to act on
//! it. Each depth-0 block says where it starts (`data-at`), a check box where its `[`
//! is (`data-task`), a wiki link which note it names (`data-wiki`), and a table cell
//! its side (`align`). Every position is a UTF-16 offset into the whole note text,
//! front matter included, with CRLF counted as one, which is the editor's position.
use crate::links::{ParsedWikilink, wikilinks_excluding};
use crate::pace::Until;
use crate::render::{
    Budget, ImageResult, OPTIONS, OverBudget, Pictures, drawn, html_escape, rewrite_events,
    sanitizer, within_budget,
};
use pulldown_cmark::{Alignment, BrokenLink, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

type Spanned<'a> = Vec<(Event<'a>, Range<usize>)>;
/// Wiki links that may become links, by the byte of the body where their inner `[` is.
type Wiki<'a> = HashMap<usize, &'a ParsedWikilink>;

/// Distinct image sources one response may load, in document order.
pub(crate) const MAX_IMAGES: usize = 256;
type Rendered = (String, Vec<String>);

pub(crate) enum Reading {
    Ready(Rendered),
    Load(Vec<String>, Pending),
}

struct Marked<'a> {
    base: usize,
    nonce: String,
    events: Vec<Event<'a>>,
}

/// A rendering waiting for image I/O. Retain the original for the unmarked fallback.
pub(crate) struct Pending {
    text: String,
    marked: Marked<'static>,
    budget: Budget,
}

impl Pending {
    /// The optional fingerprint runs on the finishing worker and consumes
    /// part of the same CPU allowance as parsing and sanitization.
    pub(crate) fn fingerprint(
        &mut self,
        inputs: &crate::image_checks::Inputs,
        images: &HashMap<String, ImageResult>,
    ) -> Result<Option<[u8; 32]>, OverBudget> {
        let until = Until::within(self.budget.time);
        let digest = inputs.fingerprint(images);
        self.budget.time = until.remaining()?;
        Ok(digest)
    }

    pub(crate) fn finish(
        self,
        images: &HashMap<String, ImageResult>,
    ) -> Result<Rendered, OverBudget> {
        let missing = if images.len() == MAX_IMAGES {
            ImageResult::Budget
        } else {
            ImageResult::NotFound
        };
        self.finish_with(&|src| Cow::Borrowed(images.get(src).unwrap_or(&missing)))
    }

    fn finish_with<'a>(
        self,
        load: &dyn Fn(&str) -> Cow<'a, ImageResult>,
    ) -> Result<Rendered, OverBudget> {
        finish(
            &self.text,
            self.marked,
            load,
            self.budget,
            Until::within(self.budget.time),
        )
    }
}

/// Do not start a second Markdown parser for the images. Reference images
/// and escaping are decided by the same parser that produced the ranges.
fn image_sources(body: &str, events: &Spanned<'_>) -> Vec<String> {
    if !body.contains("![") {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    events
        .iter()
        .filter_map(|(event, _)| {
            let Event::Start(Tag::Image { dest_url, .. }) = event else {
                return None;
            };
            let src: &str = dest_url;
            seen.insert(src).then(|| src.to_owned())
        })
        .take(MAX_IMAGES)
        .collect()
}

/// Finish on the first worker unless there is a Markdown image to load.
pub(crate) fn begin(text: String, budget: Budget) -> Result<Reading, OverBudget> {
    let until = Until::within(budget.time);
    let body = crate::frontmatter::body(&text);
    let base = text.len() - body.len();
    let events = until
        .paced(Parser::new_ext(body, OPTIONS).into_offset_iter())
        .collect();
    until.check()?;
    let sources = image_sources(body, &events);
    let marked = marked(&text, base, events, until)?;
    if sources.is_empty() {
        return finish(
            &text,
            marked,
            &|_| Cow::Owned(ImageResult::NotFound),
            budget,
            until,
        )
        .map(Reading::Ready);
    }
    // Only a note with pictures needs to detach the events from their input.
    let marked = Marked {
        base,
        nonce: marked.nonce,
        events: marked.events.into_iter().map(Event::into_static).collect(),
    };
    let budget = Budget {
        time: until.remaining()?,
        ..budget
    };
    Ok(Reading::Load(
        sources,
        Pending {
            text,
            marked,
            budget,
        },
    ))
}

#[cfg(test)]
pub(crate) fn render_reading(
    text: &str,
    load_image: &dyn Fn(&str) -> ImageResult,
    budget: Budget,
) -> Result<Rendered, OverBudget> {
    match begin(text.to_owned(), budget)? {
        Reading::Ready(done) => Ok(done),
        Reading::Load(_, pending) => pending.finish_with(&|src| Cow::Owned(load_image(src))),
    }
}

fn marked<'a>(
    text: &'a str,
    base: usize,
    events: Spanned<'a>,
    until: Until,
) -> Result<Marked<'a>, OverBudget> {
    let body = &text[base..];
    let links = wikilinks_excluding(text, || {
        events
            .iter()
            .filter_map(|(event, range)| crate::code_spans::hidden(body, base, event, range))
            .collect()
    });
    let wiki = if links.is_empty() {
        Wiki::new()
    } else {
        allowed_links(text, base, &events, &links)
    };
    until.check()?;
    let events = if wiki.is_empty() {
        events
    } else {
        // Only the broken-reference pass needs the accepted wiki targets.
        drop(events);
        parse(body, base, &wiki, until)
    };
    let mut nonce = uuid::Uuid::new_v4().simple().to_string();
    while text.contains(&nonce) {
        nonce = uuid::Uuid::new_v4().simple().to_string();
    }
    let events = mark(text, base, events, &wiki, Some(&nonce), until);
    until.check()?;
    Ok(Marked {
        base,
        nonce,
        events,
    })
}

fn allowed_links<'a>(
    text: &str,
    base: usize,
    events: &Spanned<'_>,
    links: &'a [ParsedWikilink],
) -> Wiki<'a> {
    // A link the Markdown parser reads wins over a wiki link inside or around it.
    let mut written: Vec<Range<usize>> = Vec::new();
    for (event, range) in events {
        let inside = |outer: &Range<usize>| range.start + base < outer.end;
        // A link inside another one, as `<…>` in a label, is covered by the outer range.
        if matches!(event, Event::Start(Tag::Link { .. })) && !written.last().is_some_and(inside) {
            written.push(range.start + base..range.end + base);
        }
    }
    links
        .iter()
        .filter(|link| may_link(text, link))
        .filter(|link| {
            let next = written.partition_point(|other| other.end <= link.from_byte);
            written
                .get(next)
                .is_none_or(|other| other.start >= link.to_byte)
        })
        .filter_map(|link| Some(((link.from_byte + 1).checked_sub(base)?, link)))
        .collect()
}

fn finish<'a>(
    text: &str,
    marked: Marked<'_>,
    load_image: &dyn Fn(&str) -> Cow<'a, ImageResult>,
    budget: Budget,
    until: Until,
) -> Result<Rendered, OverBudget> {
    let Marked {
        base,
        nonce,
        events,
    } = marked;
    let marked = within_budget(load_image, budget, until, |load, pictures| {
        draw(events, load, pictures, Some(&nonce), budget.total, until)
    })?;
    if !marked.0.contains(&nonce) {
        return Ok(marked);
    }
    // An unclosed `<title>` and the like turned the marks into text: draw without them.
    within_budget(load_image, budget, until, |load, pictures| {
        let events = parse(&text[base..], base, &Wiki::new(), until);
        let events = mark(text, base, events, &Wiki::new(), None, until);
        draw(events, load, pictures, None, budget.total, until)
    })
}

/// `devbox:task/<id>`, `devbox:run/<id>` and `devbox:project/<id>`, nothing else.
pub(crate) fn is_devbox_link(href: &str) -> bool {
    href.strip_prefix("devbox:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(kind, id)| {
            matches!(kind, "task" | "run" | "project")
                && (1..=64).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// An embed and a name the index cannot read stay text, as does `[[name\|alias]]`,
/// which only a table writes and whose `\` is not part of the name.
fn may_link(text: &str, link: &ParsedWikilink) -> bool {
    let heading = link.heading.as_deref();
    (link.target_key.is_some() || link.target.is_empty() && heading.is_some())
        && ![Some(link.target.as_str()), heading]
            .iter()
            .any(|part| part.is_some_and(|part| part.ends_with('\\')))
        && !text[..link.from_byte].ends_with('!')
}

/// `[[x]]` reads as the text `[`, an undefined reference `[x]` and the text `]`; answering
/// for that reference makes it a link. A defined reference never asks.
fn parse<'a>(body: &'a str, base: usize, wiki: &Wiki, until: Until) -> Spanned<'a> {
    let mut answer = |broken: BrokenLink<'a>| {
        wiki.get(&broken.span.start)
            .filter(|link| broken.span.end + base + 1 == link.to_byte)
            .map(|_| ("".into(), "".into()))
    };
    let parser = Parser::new_with_broken_link_callback(body, OPTIONS, Some(&mut answer));
    until.paced(parser.into_offset_iter()).collect()
}

/// Counts UTF-16 units forward, so the whole text is read once.
struct Cursor<'a> {
    text: &'a str,
    byte: usize,
    utf16: usize,
}
impl Cursor<'_> {
    fn at(&mut self, byte: usize) -> usize {
        if byte < self.byte {
            (self.byte, self.utf16) = (0, 0);
        }
        for (index, c) in self.text[self.byte..byte].char_indices() {
            let crlf = c == '\r' && self.text.as_bytes().get(self.byte + index + 1) == Some(&b'\n');
            if !crlf {
                self.utf16 += c.len_utf16();
            }
        }
        self.byte = byte;
        self.utf16
    }
}

/// How a wiki link the parser accepted is shown.
struct Shown<'a> {
    /// The text before `|`: what `data-wiki` carries.
    target: &'a str,
    /// Byte ranges of the body that are not part of the shown name.
    hidden: [Range<usize>; 3],
}

fn shown(body: &str, from: usize, to: usize) -> Shown<'_> {
    let inner = &body[from + 2..to - 2];
    let (target, alias) = match inner.split_once('|') {
        // `[[note|name]]` shows the name; `[[note|]]` shows the note.
        Some((target, name)) if name.trim().is_empty() => (target, from + 2 + target.len()..to - 2),
        Some((target, _)) => (target, from + 2..from + 3 + target.len()),
        None => (inner, from + 2..from + 2),
    };
    Shown {
        target: target.trim(),
        hidden: [from..from + 1, alias, to - 1..to],
    }
}

/// The text of an event without the hidden bytes, or `None` when nothing is left.
fn visible<'a>(
    body: &str,
    event: Event<'a>,
    range: &Range<usize>,
    hidden: &[Range<usize>],
) -> Option<Event<'a>> {
    let first = hidden.partition_point(|cut| cut.end <= range.start);
    let cuts = hidden[first..]
        .iter()
        .take_while(|cut| cut.start < range.end);
    match event {
        Event::Text(text) if body[range.clone()] == *text => {
            let mut kept = String::new();
            let mut from = range.start;
            for cut in cuts {
                kept.push_str(&body[from..cut.start.max(from)]);
                from = cut.end.min(range.end);
            }
            if from == range.start {
                return Some(Event::Text(text));
            }
            kept.push_str(&body[from..range.end]);
            (!kept.is_empty()).then(|| Event::Text(kept.into()))
        }
        event @ (Event::Text(_) | Event::Code(_) | Event::InlineHtml(_)) => {
            let gone = { cuts }.any(|cut| cut.start <= range.start && range.end <= cut.end);
            (!gone).then_some(event)
        }
        event => Some(event),
    }
}

/// Rewrites the events of the body for reading. Without a `nonce` no mark is written.
fn mark<'a>(
    text: &str,
    base: usize,
    events: Spanned<'a>,
    wiki: &Wiki,
    nonce: Option<&str>,
    until: Until,
) -> Vec<Event<'a>> {
    let body = &text[base..];
    // The links the parser made of the answered references.
    let links: HashMap<usize, Shown> = if wiki.is_empty() {
        HashMap::new()
    } else {
        events
            .iter()
            .filter_map(|(event, range)| match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::ShortcutUnknown,
                    ..
                }) => {
                    let link = wiki.get(&range.start)?;
                    let (from, to) = (link.from_byte - base, link.to_byte - base);
                    Some((range.start, shown(body, from, to)))
                }
                _ => None,
            })
            .collect()
    };
    let mut hidden: Vec<Range<usize>> = links.values().flat_map(|l| l.hidden.clone()).collect();
    hidden.retain(|cut| !cut.is_empty());
    hidden.sort_by_key(|cut| cut.start);

    let mut out = Vec::with_capacity(events.len());
    let mut cursor = Cursor {
        text,
        byte: 0,
        utf16: 0,
    };
    let (mut depth, mut images) = (0_usize, 0_usize);
    let (mut aligns, mut column, mut head) = (Vec::new(), 0, false);
    // The last block ended without a newline; a mermaid block is one that does.
    let (mut open_line, mut mermaid) = (false, false);
    let mut wiki_link: Option<Range<usize>> = None;
    for (event, range) in until.paced(events.into_iter()) {
        let block = depth == 0 && matches!(event, Event::Start(_) | Event::Rule);
        if let (true, Some(nonce)) = (block, nonce) {
            let start = base + range.start;
            let blank = text[start..].len() - text[start..].trim_start_matches([' ', '\t']).len();
            let at = cursor.at(start + blank);
            // Where the writer would have started a new line itself, start it for it.
            let breaks = open_line
                && !matches!(event, Event::Start(Tag::Table(_) | Tag::HtmlBlock))
                && !is_mermaid(&event);
            let lead = if breaks { "\n" } else { "" };
            out.push(Event::Html(
                format!("{lead}<span data-at=\"{nonce}:{at}\"></span>\n").into(),
            ));
        }
        match &event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        mermaid |= is_mermaid(&event);
        open_line = match &event {
            Event::Html(line) => !line.ends_with('\n'),
            Event::End(TagEnd::HtmlBlock) => open_line,
            Event::End(TagEnd::CodeBlock) => std::mem::take(&mut mermaid),
            _ => false,
        };
        let event = match event {
            Event::Start(Tag::Table(ref sides)) => {
                aligns.clone_from(sides);
                event
            }
            Event::Start(Tag::TableHead) => {
                (head, column) = (true, 0);
                event
            }
            Event::End(TagEnd::TableHead) => {
                head = false;
                event
            }
            Event::Start(Tag::TableRow) => {
                column = 0;
                event
            }
            Event::End(TagEnd::TableCell) => {
                column += 1;
                event
            }
            // pulldown writes the side as a `style`, which the sanitizer drops.
            Event::Start(Tag::TableCell) => {
                let side = match aligns.get(column) {
                    Some(Alignment::Left) => Some("left"),
                    Some(Alignment::Center) => Some("center"),
                    Some(Alignment::Right) => Some("right"),
                    _ => None,
                };
                let cell = if head { "th" } else { "td" };
                match side {
                    Some(side) => Event::InlineHtml(format!("<{cell} align=\"{side}\">").into()),
                    None => event,
                }
            }
            Event::Start(Tag::Image { .. }) => {
                images += 1;
                event
            }
            Event::End(TagEnd::Image) => {
                images -= 1;
                event
            }
            Event::Start(Tag::Link { .. }) if links.contains_key(&range.start) => {
                wiki_link = Some(range.clone());
                // Inside an image the writer turns tags into `alt` text: keep the name only.
                match nonce.filter(|_| images == 0) {
                    Some(nonce) => {
                        let target = html_escape(links[&range.start].target);
                        // `</>` is nothing by itself and its `>` ends a tag left unfinished
                        // right before, whose `href` this link would otherwise get. A comment
                        // left open stays open.
                        Event::InlineHtml(format!("</><a data-wiki=\"{nonce}:{target}\">").into())
                    }
                    None => continue,
                }
            }
            Event::End(TagEnd::Link) if wiki_link.as_ref() == Some(&range) => {
                wiki_link = None;
                if nonce.is_none() || images > 0 {
                    continue;
                }
                Event::InlineHtml("</a>".into())
            }
            Event::TaskListMarker(done) => match nonce {
                Some(nonce) => {
                    // The range starts before the space after the list marker.
                    let bracket = body[range.clone()].find('[').unwrap_or(0);
                    let at = cursor.at(base + range.start + bracket);
                    let done = u8::from(done);
                    Event::InlineHtml(
                        format!("<span data-task=\"{nonce}:{at}:{done}\"></span>\n").into(),
                    )
                }
                None => event,
            },
            // One line break in a note shows as one, as it does while editing.
            Event::SoftBreak => Event::HardBreak,
            event => event,
        };
        if hidden.is_empty() {
            out.push(event);
        } else {
            out.extend(visible(body, event, &range, &hidden));
        }
    }
    out
}

fn is_mermaid(event: &Event) -> bool {
    matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) if lang.as_ref() == "mermaid")
}

/// Writes and sanitizes the events. Marks survive only with this call's `nonce`, which a
/// note cannot know, so raw HTML cannot write one.
fn draw(
    events: Vec<Event>,
    load_image: &dyn Fn(&str) -> ImageResult,
    pictures: Arc<Pictures>,
    nonce: Option<&str>,
    max: usize,
    until: Until,
) -> Result<(String, Vec<String>), OverBudget> {
    let mut mermaid = Vec::new();
    let events = rewrite_events(until.paced(events.into_iter()), &mut mermaid, load_image);
    let prefix = nonce.map(|nonce| format!("{nonce}:"));
    let mut builder = sanitizer();
    builder
        .add_url_schemes(["devbox"])
        .add_tag_attributes("span", ["data-at", "data-task"])
        .add_tag_attributes("a", ["data-wiki"])
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                (_, "data-at" | "data-task" | "data-wiki") => prefix
                    .as_deref()
                    .and_then(|prefix| value.strip_prefix(prefix))
                    .map(Cow::Borrowed),
                ("a", "href") if is_devbox_link(value) => Some(Cow::Borrowed(value)),
                // Allowing the scheme would also let it through `cite`.
                (_, "cite")
                    if ammonia::Url::parse(value).is_ok_and(|url| url.scheme() == "devbox") =>
                {
                    None
                }
                _ => pictures.filter(element, attribute, value),
            },
        );
    Ok((drawn(events, &builder, max, until)?, mermaid))
}
