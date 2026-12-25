//! The text that goes into a note: masked, dressed with where it came from, and unable to
//! break out of its fence or link, to hide what follows it in HTML or to forge a `devbox:`
//! mark. Pure.
use crate::insert_model::InsertSource;
use crate::model::NotesError;
use crate::reading::is_devbox_link;
use crate::render::OPTIONS;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag};
use std::ops::Range;

const MAX_TEXT: usize = 256 * 1024;
const MAX_SOURCES: usize = 8;
const LABEL_CHARS: usize = 200;
/// Parses after which what still reads as HTML is escaped wholesale.
const HTML_ROUNDS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub enum DevboxLink {
    Task,
    Run,
    Project,
}

impl DevboxLink {
    fn href(self, id: &str) -> String {
        let kind = match self {
            Self::Task => "task",
            Self::Run => "run",
            Self::Project => "project",
        };
        format!("devbox:{kind}/{id}")
    }
}

/// `[label](devbox:task/<id>)`. The ID is the caller's: see `is_devbox_link`.
pub fn devbox_link(kind: DevboxLink, id: &str, label: &str) -> String {
    format!("[{}]({})", escaped(label), kind.href(id))
}

/// The text to put into a note, and how many places `mask` replaced. `mask` must leave its own
/// result as it is; `at` is `YYYY-MM-DD HH:MM`. With no sources the text is not dressed, so a
/// result (or what the user made of it) can be shown again.
pub fn compose(
    text: &str,
    sources: &[InsertSource],
    at: &str,
    mut mask: impl FnMut(&str) -> (String, u32),
) -> Result<(String, u32), NotesError> {
    let text = normalized(text)?;
    if sources.len() > MAX_SOURCES {
        return Err(NotesError::InvalidInput);
    }
    let (body, mut masked) = mask(&text);
    let body = defused(&body);
    let mut entries: Vec<String> = Vec::new();
    let mut fenced = false;
    for source in sources {
        let (link, label) = match source {
            InsertSource::Task { id, label } => (Some((DevboxLink::Task, id)), label),
            InsertSource::Run { id, label } => (Some((DevboxLink::Run, id)), label),
            InsertSource::Log { label } => (None, label),
        };
        fenced |= !matches!(source, InsertSource::Task { .. });
        if label
            .chars()
            .any(|c| c.is_control() && !"\t\n\r".contains(c))
            || link.is_some_and(|(kind, id)| !is_devbox_link(&kind.href(id)))
        {
            return Err(NotesError::InvalidInput);
        }
        if label.trim().is_empty() {
            return Err(NotesError::InvalidInput);
        }
        let (label, count) = masked_label(label, &mut mask);
        let entry = match link {
            Some((kind, id)) => devbox_link(kind, id, &label),
            None => escaped(&label),
        };
        if !entries.contains(&entry) {
            entries.push(entry);
            masked += count;
        }
    }
    let made = if entries.is_empty() {
        body
    } else {
        let body = if fenced {
            in_fence(&body)
        } else {
            closed(html_as_text(body))
        };
        format!("출처: {} · {at}\n\n{body}", entries.join(", "))
    };
    // A short stored value may be in what the dressing added, and what is shown must not change
    // when it is masked again.
    let (made, more) = mask(&made);
    if made.len() > MAX_TEXT {
        let limit = MAX_TEXT as u64;
        return Err(NotesError::TooLarge { limit });
    }
    Ok((made, masked + more))
}

/// LF line breaks and no blank lines at the end. A control character inside a stored value would
/// hide it from the masking, so none but tab and line feed is taken.
fn normalized(text: &str) -> Result<String, NotesError> {
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    if text
        .chars()
        .any(|c| c.is_control() && c != '\t' && c != '\n')
    {
        return Err(NotesError::InvalidInput);
    }
    while let Some(at) = text.rfind('\n')
        && text[at..].trim().is_empty()
    {
        text.truncate(at);
    }
    match text.trim().is_empty() {
        true => Err(NotesError::InvalidInput),
        false => Ok(text),
    }
}

/// Refuses a text that would hide a stored value from the masking, forge a mark, or be written
/// other than it was sent. `compose` gives none of these. It is not made right, because then the
/// user never saw what is written.
pub(crate) fn check(text: &str) -> Result<(), NotesError> {
    if normalized(text)? != text || defused(text) != text {
        return Err(NotesError::InvalidInput);
    }
    if text.len() > MAX_TEXT {
        let limit = MAX_TEXT as u64;
        return Err(NotesError::TooLarge { limit });
    }
    Ok(())
}

/// The code that looks for summaries and marks must not read a line of the text as its own.
fn defused(text: &str) -> String {
    text.replace("<!-- devbox:", "&lt;!-- devbox:")
        .replace("<!-- /devbox:", "&lt;!-- /devbox:")
}

fn one_line(label: &str) -> String {
    let words = label.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// A name on one line, and how many places `mask` replaced. Masked twice: as it came, where a
/// stored value with line breaks of its own is found, then as the one line it becomes, where one
/// with blanks is.
pub fn masked_label(label: &str, mask: &mut impl FnMut(&str) -> (String, u32)) -> (String, u32) {
    let (label, first) = mask(label);
    let (line, second) = mask(&one_line(&label));
    (line, first + second)
}

/// One line, cut before the escaping so that no escape is cut in half.
fn escaped(label: &str) -> String {
    let line: String = one_line(label).chars().take(LABEL_CHARS).collect();
    let mut out = String::with_capacity(line.len());
    for c in defused(&line).chars() {
        if matches!(c, '\\' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// In a `text` fence longer than any run of backticks in the text.
fn in_fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}text\n{text}\n{fence}")
}

/// Raw HTML shown as text: left as it is, an open comment or element would hide what the note
/// gets after it. Escaping changes what the rest reads as, so it is parsed again.
fn html_as_text(mut text: String) -> String {
    for _ in 0..HTML_ROUNDS {
        let mut html: Vec<usize> = Parser::new_ext(&text, OPTIONS)
            .into_offset_iter()
            .filter(|(event, _)| matches!(event, Event::Html(_) | Event::InlineHtml(_)))
            .flat_map(|(_, range)| angles(&text, range))
            .collect();
        if html.is_empty() {
            return text;
        }
        html.dedup();
        text = escaped_at(&text, &html);
    }
    let autolinks: Vec<usize> = Parser::new_ext(&text, OPTIONS)
        .into_offset_iter()
        .filter(|(event, _)| {
            matches!(
                event,
                Event::Start(Tag::Link {
                    link_type: LinkType::Autolink | LinkType::Email,
                    ..
                })
            )
        })
        .map(|(_, range)| range.start)
        .collect();
    let mut others = angles(&text, 0..text.len());
    others.retain(|at| autolinks.binary_search(at).is_err());
    escaped_at(&text, &others)
}

/// Where each `<` of `range` is.
fn angles(text: &str, range: Range<usize>) -> Vec<usize> {
    let found = text[range.clone()].match_indices('<');
    found.map(|(at, _)| range.start + at).collect()
}

/// `text` with `&lt;` for the `<` at each of `places`, which are in order. A backslash before
/// one was text in HTML, and stays text: an odd run of them would escape the `&`.
fn escaped_at(text: &str, places: &[usize]) -> String {
    let mut out = String::with_capacity(text.len() + places.len() * 4);
    let mut from = 0;
    for &at in places {
        out.push_str(&text[from..at]);
        let backslashes = text[..at].bytes().rev().take_while(|b| *b == b'\\').count();
        if backslashes % 2 == 1 {
            out.push('\\');
        }
        out.push_str("&lt;");
        from = at + 1;
    }
    out.push_str(&text[from..]);
    out
}

/// `text` with the line that ends a fence it leaves open, which would otherwise take in
/// whatever the note gets after it.
fn closed(text: String) -> String {
    // A line that is not indented ends every list and quote: what still holds it is open.
    let probe = format!("{text}\n\nend\n");
    let end = text.len() + 2;
    let closing = Parser::new_ext(&probe, OPTIONS)
        .into_offset_iter()
        .filter(|(_, range)| range.contains(&end))
        .find_map(|(event, range)| match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                let block = &probe[range.start..];
                let mark = block.chars().next()?;
                Some(block.chars().take_while(|c| *c == mark).collect::<String>())
            }
            _ => None,
        });
    match closing {
        Some(closing) => format!("{text}\n{closing}"),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::render_reading;
    use crate::render::{Budget, ImageResult};

    const AT: &str = "2026-12-24 14:03";

    fn run(id: &str, label: &str) -> InsertSource {
        InsertSource::Run {
            id: id.into(),
            label: label.into(),
        }
    }
    fn task(label: &str) -> InsertSource {
        InsertSource::Task {
            id: "t1".into(),
            label: label.into(),
        }
    }
    fn log(label: &str) -> InsertSource {
        InsertSource::Log {
            label: label.into(),
        }
    }
    /// Masks the word `hidden`.
    fn mask(text: &str) -> (String, u32) {
        let count = text.matches("hidden").count() as u32;
        (text.replace("hidden", "[REDACTED]"), count)
    }
    fn made(text: &str, sources: &[InsertSource]) -> (String, u32) {
        compose(text, sources, AT, mask).expect("composed")
    }
    /// What is shown is what is written: showing it again changes nothing.
    fn shown(text: &str, sources: &[InsertSource]) -> String {
        let out = made(text, sources).0;
        assert_eq!(made(&out, &[]), (out.clone(), 0));
        assert_eq!(check(&out), Ok(()));
        out
    }
    /// The reading view still shows a paragraph appended after `text` as one of the note's own.
    fn leaves_the_note_open(text: &str) -> bool {
        let note = format!("{text}\n\nAFTER\n");
        let load = |_: &str| ImageResult::NotFound;
        let (html, _) = render_reading(&note, &load, Budget::default()).expect("rendered");
        let paragraph = html.trim_end().strip_suffix(">AFTER</p>");
        paragraph
            .and_then(|head| head.rsplit_once('<'))
            .is_some_and(|(_, tag)| tag == "p" || tag.starts_with("p "))
    }

    #[test]
    fn a_log_goes_into_a_text_fence_under_its_source() {
        assert_eq!(
            shown("one\r\ntwo\rthree\n\n \n", &[run("r1", "web 실행")]),
            "출처: [web 실행](devbox:run/r1) · 2026-12-24 14:03\n\n```text\none\ntwo\nthree\n```"
        );
    }

    #[test]
    fn the_fence_is_longer_than_any_backticks_in_the_text() {
        for (inside, fence) in [("`a`", "```"), ("```", "````"), ("x ```` y", "`````")] {
            let out = shown(&format!("{inside}\ntail"), &[log("file")]);
            let expected = format!("\n\n{fence}text\n{inside}\ntail\n{fence}");
            assert!(out.ends_with(&expected), "{out}");
            assert!(leaves_the_note_open(&out), "{out}");
        }
    }

    #[test]
    fn a_conversation_keeps_its_markdown_and_closes_an_open_fence() {
        for (text, closing) in [
            ("**bold**\n\n```rs\nx\n```", None),
            ("```rs\nfn a() {}", Some("```")),
            ("~~~~\n~~~\ncode", Some("~~~~")),
            ("  ````\n```", Some("````")),
            ("- item\n\n  ```\n  in a list", None),
            ("> ```\n> quoted", None),
            ("text <!-- in a line", None),
            ("    ``` indented", None),
        ] {
            let out = shown(text, &[task("일")]);
            let body = match closing {
                Some(closing) => format!("{text}\n{closing}"),
                None => text.to_owned(),
            };
            let head = "출처: [일](devbox:task/t1) · 2026-12-24 14:03";
            assert_eq!(out, format!("{head}\n\n{body}"));
            assert!(leaves_the_note_open(&out), "{out}");
        }
    }

    #[test]
    fn raw_html_of_a_conversation_is_shown_as_text() {
        for text in [
            "- <!--",
            "> <!-- q",
            "<!-- a --> <!-- b",
            "<div>\n<!-- x",
            "<script>",
            "<style>",
            "<?php",
            "<![CDATA[",
            "<!a",
            "- <script>",
            "<pre>",
            "x <textarea> y",
            "<div>\n```\ncode",
            "<!-- closed -->",
        ] {
            let out = shown(text, &[task("일")]);
            assert!(out.contains("&lt;"), "{text:?}: {out}");
            assert!(leaves_the_note_open(&out), "{text:?}: {out}");
        }
    }

    #[test]
    fn what_the_escaping_uncovers_is_escaped_before_a_fence_is_closed() {
        let body = |text: &str| {
            let out = shown(text, &[task("일")]);
            assert!(leaves_the_note_open(&out), "{out}");
            let body = out.split_once("\n\n").expect("source line").1.to_owned();
            assert_eq!(html_as_text(body.clone()), body);
            body
        };
        // Code and autolinks are not HTML.
        let kept = "`<a>` <https://example.com>\n\n```\n<b>\n```";
        assert_eq!(body(kept), kept);
        // A backslash that was literal inside an HTML block stays visible.
        assert_eq!(body("<div>\n\\<b>"), "&lt;div>\n\\\\&lt;b>");
        // A fence line inside an HTML block opens a fence afterwards, which closes another one.
        assert_eq!(
            body("<div>\n```\n\n```\n<b>"),
            "&lt;div>\n```\n\n```\n&lt;b>"
        );
        // More layers than rounds: then every `<` but an autolink's is escaped.
        let layers = "<div>\n```\n\n```\n".repeat(20);
        let out = body(&format!("`<a>` <https://example.com>\n\n{layers}<b>"));
        assert!(out.starts_with("`&lt;a>` <https://example.com>\n"), "{out}");
        assert_eq!(out.matches('<').count(), 1, "{out}");
    }

    #[test]
    fn a_label_is_masked_as_the_one_line_it_becomes() {
        let mask = |text: &str| {
            let mut out = text.to_owned();
            let mut count = 0;
            // As the stored ones are searched for: a value around another one first.
            let values = [
                "longer-line-value\nxy",
                "longer-line-value",
                "pa ss[word]",
                "ghp_token",
                "-ab\ncd-",
            ];
            for value in values {
                count += out.matches(value).count() as u32;
                out = out.replace(value, "[REDACTED]");
            }
            (out, count)
        };
        for label in ["x pa\nss[word] y", "x -ab\ncd- y"] {
            let (out, masked) = compose("t", &[log(label)], AT, mask).expect("composed");
            assert_eq!(masked, 1, "{out}");
            assert!(out.starts_with("출처: x \\[REDACTED\\] y · "), "{out}");
        }
        // A find on the one line must not stop the search for what only the lines hold.
        for (label, shown, count) in [
            ("x longer-line-value\nxy y", "x \\[REDACTED\\] y", 1),
            (
                "x ghp_token -ab\ncd- y",
                "x \\[REDACTED\\] \\[REDACTED\\] y",
                2,
            ),
        ] {
            let (out, masked) = compose("t", &[log(label)], AT, mask).expect("composed");
            assert_eq!(masked, count, "{out}");
            assert!(out.starts_with(&format!("출처: {shown} · ")), "{out}");
        }
    }

    #[test]
    fn a_run_beside_a_task_is_fenced_and_nothing_is_dressed_without_sources() {
        let out = shown("x", &[task("일"), run("r1", "web")]);
        assert!(out.ends_with("\n\n```text\nx\n```"), "{out}");
        assert_eq!(shown("```\nopen", &[]), "```\nopen");
    }

    #[test]
    fn sources_are_listed_once_in_order_and_escaped() {
        let hostile = "a\\ `b` [c](d) <e>\r\n\tf";
        let sources = [log(hostile), run("r1", hostile), log(hostile)];
        let escaped = r"a\\ \`b\` \[c\](d) \<e> f";
        assert_eq!(
            shown("x", &sources).lines().next().expect("source line"),
            format!("출처: {escaped}, [{escaped}](devbox:run/r1) · {AT}")
        );
    }

    #[test]
    fn neither_a_label_nor_a_text_forges_a_mark() {
        let forged = "<!-- devbox:summary:pc --> <!-- /devbox:summary -->";
        for sources in [
            vec![run("r1", forged), log("<!--\ndevbox:x")],
            vec![task(forged)],
            vec![],
        ] {
            let out = shown(forged, &sources);
            assert!(!out.contains("<!-- devbox:"), "{out}");
            assert!(!out.contains("<!-- /devbox:"), "{out}");
            assert!(out.contains("&lt;!-- /devbox:summary -->"), "{out}");
        }
    }

    #[test]
    fn a_link_cuts_its_label_before_escaping_it() {
        let label = format!("{}[tail", "가".repeat(199));
        assert_eq!(
            devbox_link(DevboxLink::Project, "p1", &label),
            format!("[{}\\[](devbox:project/p1)", "가".repeat(199))
        );
        assert_eq!(
            devbox_link(DevboxLink::Task, "t1", "a\nb"),
            "[a b](devbox:task/t1)"
        );
    }

    #[test]
    fn masked_places_of_the_text_and_the_labels_are_counted() {
        let (out, masked) = made("hidden and hidden", &[log("hidden label")]);
        assert_eq!(masked, 3);
        assert!(!out.contains("hidden"), "{out}");
    }

    #[test]
    fn what_the_dressing_adds_is_masked_too() {
        let mask = |text: &str| {
            let count = text.matches("run").count() as u32;
            (text.replace("run", "[REDACTED]"), count)
        };
        let (out, masked) = compose("x", &[run("r1", "web")], AT, mask).expect("composed");
        assert_eq!(masked, 1);
        assert!(out.contains("devbox:[REDACTED]/r1"), "{out}");
    }

    #[test]
    fn empty_texts_control_characters_bad_ids_and_nine_sources_are_refused() {
        let refused = |text: &str, sources: &[InsertSource]| {
            matches!(
                compose(text, sources, AT, mask),
                Err(NotesError::InvalidInput)
            )
        };
        for text in [
            "",
            "\n \r\n\t",
            "a\0b",
            "hid\u{1b}[0mden",
            "a\u{7f}",
            "a\u{9b}",
        ] {
            assert!(refused(text, &[]), "{text:?}");
        }
        assert!(refused("x", &[log("hid\u{1b}[0mden")]));
        for label in ["", " \n\t "] {
            assert!(refused("x", &[log(label)]), "{label:?}");
            assert!(refused("x", &[run("r1", label)]), "{label:?}");
        }
        for id in ["", "A", "a/b", "a)", &"a".repeat(65)] {
            assert!(refused("x", &[run(id, "web")]), "{id:?}");
            assert!(refused(
                "x",
                &[InsertSource::Task {
                    id: id.into(),
                    label: "t".into()
                }]
            ));
        }
        let many: Vec<_> = (0..9).map(|n| run(&format!("r{n}"), "web")).collect();
        assert!(refused("x", &many));
        assert_eq!(made("x", &many[..8]).1, 0);
    }

    #[test]
    fn the_finished_text_is_bounded() {
        const LIMIT: usize = 256 * 1024;
        let text = "a".repeat(LIMIT);
        assert_eq!(made(&text, &[]).0, text);
        for (text, sources) in [(format!("{text}a"), vec![]), (text, vec![log("f")])] {
            assert!(matches!(
                compose(&text, &sources, AT, mask),
                Err(NotesError::TooLarge { limit: 262144 })
            ));
        }
    }
}
