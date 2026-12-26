//! Chosen log lines as one text for a conversation, with the stored secrets masked.
//! Lines, titles and what was masked never reach a log or the text of an error.
use devbox_observe::{LogQuote, LogStream, ObserveError, QuoteLine, QuoteLogs, validate_sources};
use devbox_protocol::Fail;
use devbox_secrets::{
    SecretsError, SecretsService,
    mask::{Known, MASK},
};
use std::{fmt::Write as _, ops::Range};

type R<T> = Result<T, Fail<ObserveError>>;

const MAX_LINES: usize = 200;
const MAX_INPUT: usize = 256 * 1024;
/// In characters, like `MAX_TITLE`. The other limits are bytes.
const MAX_AT: usize = 40;
const MAX_TITLE: usize = 200;
const MAX_LINE: usize = 4 * 1024;
const MAX_QUOTE: usize = 32 * 1024;
const CUT: &str = " …[줄 잘림]";

/// One line of the quote: its place in the request, the title it belongs to and what is shown.
struct Shown {
    at: usize,
    title: usize,
    text: String,
}

pub(super) async fn quote(secrets: &SecretsService, mut p: QuoteLogs) -> R<LogQuote> {
    for title in &mut p.titles {
        crate::logs::whole_run(&mut title.source);
    }
    for line in &mut p.lines {
        crate::logs::whole_run(&mut line.source);
    }
    check(&p)?;
    // Read once and after the lines: a value stored before them is among these.
    let known = secrets.known().await.map_err(failed)?;
    // Long lines take a while to search, which must not hold up the terminals.
    let quote = tokio::task::spawn_blocking(move || masked_quote(&known, &p));
    quote.await.map_err(|_| unmaskable())
}

fn masked_quote(known: &Known, p: &QuoteLogs) -> LogQuote {
    let mut titles = Vec::with_capacity(p.titles.len());
    let mut lines = Vec::with_capacity(p.lines.len());
    for (index, title) in p.titles.iter().enumerate() {
        let own = p.lines.iter().enumerate();
        let own: Vec<_> = own
            .filter(|(_, line)| line.source == title.source)
            .collect();
        for (at, text) in masked(known, &own) {
            let text = shown(&p.lines[at], &text);
            lines.push(Shown {
                at,
                title: index,
                text,
            });
        }
        let title = known.mask(&title.title).text;
        let end = title.char_indices().nth(MAX_TITLE);
        titles.push(head(&title, end.map_or(title.len(), |(end, _)| end)).to_owned());
    }
    lines.sort_unstable_by_key(|line| line.at);
    compose(&titles, &lines, p.skipped)
}

fn check(p: &QuoteLogs) -> R<()> {
    let size: usize = p.lines.iter().map(|line| line.text.len()).sum();
    if p.lines.len() > MAX_LINES || size > MAX_INPUT {
        return Err(ObserveError::LimitExceeded.into());
    }
    let sources: Vec<_> = p.titles.iter().map(|title| title.source.clone()).collect();
    validate_sources(&sources)?;
    // A colour code or a NUL inside a value would hide it from the search.
    let plain = |text: &str| !text.contains(|c: char| c.is_control() && c != '\t');
    let titles = p.titles.iter().all(|title| plain(&title.title));
    let lines = p.lines.iter().all(|line| {
        plain(&line.text)
            && plain(&line.at)
            && line.at.chars().count() <= MAX_AT
            && sources.contains(&line.source)
    });
    if !titles || !lines {
        return Err(ObserveError::InvalidInput.into());
    }
    Ok(())
}

/// The lines of one source, searched as one text: a secret may have several lines, and the screen
/// shows lines of other sources between them.
fn masked(known: &Known, own: &[(usize, &QuoteLine)]) -> Vec<(usize, String)> {
    let mut text = String::new();
    for (_, line) in own {
        text.push_str(&line.text);
        text.push('\n');
    }
    let found = known.find(&text);
    let mut start = 0;
    let mut rest = Vec::with_capacity(own.len());
    for (at, line) in own {
        let place = start..start + line.text.len();
        start = place.end + 1;
        rest.extend(unmasked(&text, place, &found).map(|text| (*at, text)));
    }
    rest
}

/// One line with its masks. A mask over several lines stands in the first of them, and a later
/// line that it covers whole is gone.
fn unmasked(text: &str, line: Range<usize>, found: &[Range<usize>]) -> Option<String> {
    let first = found.partition_point(|place| place.end <= line.start);
    let mut out = String::with_capacity(line.len());
    let mut from = line.start;
    // One that begins at the line break stands in this line too.
    for place in found[first..].iter().take_while(|p| p.start <= line.end) {
        if place.start >= line.start {
            out.push_str(&text[from..place.start]);
            out.push_str(MASK);
        } else if place.end >= line.end {
            return None;
        }
        from = place.end.min(line.end);
    }
    out.push_str(&text[from..line.end]);
    Some(out)
}

fn shown(line: &QuoteLine, text: &str) -> String {
    let stream = match line.stream {
        LogStream::Stdout => "stdout",
        LogStream::Stderr => "stderr",
        LogStream::System => "system",
    };
    let cut = if text.len() > MAX_LINE { CUT } else { "" };
    format!("> {} {stream} {}{cut}", line.at, head(text, MAX_LINE))
}

/// At most `end` bytes of a masked text, without a part of a character or of a mask.
fn head(text: &str, end: usize) -> &str {
    let end = text.floor_char_boundary(end);
    let mut masks = text.match_indices(MASK).map(|(at, _)| at);
    let split = masks.find(|at| *at < end && end < at + MASK.len());
    &text[..split.unwrap_or(end)]
}

/// The last lines that fit, with everything around them.
fn compose(titles: &[String], lines: &[Shown], skipped: u32) -> LogQuote {
    let omitted = |first: usize| {
        let before = lines.get(first).map_or(0, |line| line.at as u32);
        skipped.saturating_add(before)
    };
    let (mut first, mut size) = (lines.len(), 0);
    while first > 0 && size + lines[first - 1].text.len() <= MAX_QUOTE {
        first -= 1;
        size += lines[first].text.len();
    }
    let mut text = render(titles, &lines[first..], omitted(first));
    // The titles and the line about what is left out take room too.
    while text.len() > MAX_QUOTE {
        first += 1;
        text = render(titles, &lines[first..], omitted(first));
    }
    LogQuote {
        lines: (lines.len() - first) as u32,
        omitted: omitted(first),
        masked: text.matches(MASK).count() as u32,
        text,
    }
}

fn render(titles: &[String], lines: &[Shown], omitted: u32) -> String {
    let mut text = String::new();
    if omitted > 0 {
        let _ = writeln!(text, "[앞의 {omitted}줄을 뺐습니다]");
    }
    for (index, block) in lines.chunk_by(|a, b| a.title == b.title).enumerate() {
        let gap = if index > 0 { "\n" } else { "" };
        let _ = writeln!(text, "{gap}출처: {}", titles[block[0].title]);
        for line in block {
            let _ = writeln!(text, "{}", line.text);
        }
    }
    text.pop();
    text
}

fn failed(error: Fail<SecretsError>) -> Fail<ObserveError> {
    match error {
        Fail::Domain(SecretsError::Locked) => ObserveError::SecretsLocked.into(),
        Fail::Domain(SecretsError::KeyMismatch) => ObserveError::SecretKeyMismatch.into(),
        // The others may name a secret, and an internal error is logged.
        _ => unmaskable(),
    }
}

fn unmaskable() -> Fail<ObserveError> {
    Fail::Internal("mask a log quote".into())
}
