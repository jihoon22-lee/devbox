//! Finds stored values and known tokens in a text that is about to be shown or kept, and masks them.
//! A value, its name and the places found are never logged and never part of an error.
pub use crate::redact::MASK;
use crate::{
    R, SecretsService,
    escapes::{Reading, closed, readings},
    patterns,
    redact::Matcher,
};
use devbox_protocol::Fail;
use std::{fmt::Write as _, ops::Range};
use zeroize::Zeroizing;

/// All stored values together: as much as one run may be given.
const MAX_VALUES: usize = 1024 * 1024;
/// A shorter line or beginning of a value is too often an ordinary word.
const MIN_PART: usize = 8;
/// Most names hold the one to three letters that are left of some values.
const MIN_WORD: usize = 4;
/// What stands for the rest at the end of a text that was cut, as the title of a task is.
pub const CUT: char = '…';
const LINE_BREAKS: [char; 2] = ['\n', '\r'];

// Deliberately no Debug implementation: the text is the user's.
pub struct Masked {
    pub text: String,
    /// The masked places. Places that touch are one.
    pub count: u32,
}

/// The stored values of one moment, ready to be searched for in many texts. Holds them in the clear,
/// so it lives no longer than the request it is for.
pub struct Known {
    values: Matcher,
    cut_titles: bool,
    /// The values as a name made from a text has them: see `dashed`.
    names: Matcher,
    /// Those shorter than `MIN_PART`, with a dash on both sides: only a whole part of a name counts.
    words: Matcher,
}

/// A caller with several readings can keep token boundaries tied to the displayed text.
pub enum Search {
    Stored,
    Tokens,
    Both,
}

impl SecretsService {
    /// `Locked` or `KeyMismatch` when there are stored values that cannot be read: a text never
    /// passes as searched when it was not.
    pub async fn known(&self) -> R<Known> {
        let values = self.stored_values().await?;
        blocking(move || matchers(&values)).await
    }

    /// `Known::find` in the values stored now.
    pub async fn find_known(&self, text: &str) -> R<Vec<Range<usize>>> {
        let (known, text) = (self.known().await?, text.to_owned());
        blocking(move || Some(known.find(&text))).await
    }

    /// `Known::mask` with the values stored now. A NUL, a colour code or another control character
    /// inside a value hides it: the caller removes or refuses them first.
    pub async fn mask_known(&self, text: &str) -> R<Masked> {
        let (known, text) = (self.known().await?, text.to_owned());
        blocking(move || Some(known.mask(&text))).await
    }
}

/// Many values and long texts take a while, which must not hold up the terminals.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Option<T> + Send + 'static) -> R<T> {
    let done = tokio::task::spawn_blocking(work).await.ok().flatten();
    done.ok_or_else(|| Fail::Internal("search a text for stored secrets".into()))
}

impl Known {
    /// Note sources can include task titles deliberately shortened with an ellipsis.
    /// An ellipsis in an ordinary log does not have that meaning.
    #[must_use]
    pub fn with_cut_titles(mut self) -> Self {
        self.cut_titles = true;
        self
    }

    /// Where stored values and known tokens are, in order, apart from each other and around whole
    /// escapes. A value is found as it is, in its `forms`, and with any of its letters written as
    /// JSON or a URL escapes them. A NUL, a colour code or another control character inside a value
    /// hides it: the caller removes or refuses them first. Only matches wholly inside an existing marker are ignored.
    /// With `with_cut_titles`, a long enough prefix before a final `CUT` also counts.
    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        self.find_in(text, Search::Both)
    }

    /// Like `find`, restricted to the requested kinds of matches.
    pub fn find_in(&self, text: &str, search: Search) -> Vec<Range<usize>> {
        let blank = |out: &mut String, len| out.extend(std::iter::repeat_n('\0', len));
        // No value, no token and no edge of a key has a NUL in it: what is blank is never part of a
        // find.
        let mut rest = text.replace(MASK, &"\0".repeat(MASK.len()));
        // Without a cut escape the rest reads as before, so no value appears in it by the masking.
        let escapes = Reading::whole(text);
        let whole = |places: Vec<Range<usize>>| {
            joined(places.into_iter().map(|at| escapes.widened(at)).collect())
        };
        let mut new = Vec::new();
        if !matches!(search, Search::Tokens) {
            // A stored value can itself contain or straddle a literal marker. Check
            // each original span before merging touching matches.
            let markers: Vec<_> = text.match_indices(MASK).map(|(at, _)| at).collect();
            for reading in readings(text) {
                let found = self.values.find(&reading.bytes).into_iter();
                for at in found.chain(self.cut_value(&reading.bytes)) {
                    let mut place = reading.place(at);
                    let before = markers.partition_point(|start| *start <= place.start);
                    if before > 0 && place.start < markers[before - 1] + MASK.len() {
                        if place.end <= markers[before - 1] + MASK.len() {
                            continue;
                        }
                        place.start = markers[before - 1];
                    }
                    // Do not leave a fragment of a marker to be matched again.
                    let end = markers.partition_point(|start| *start < place.end);
                    if end > 0 {
                        place.end = place.end.max(markers[end - 1] + MASK.len());
                    }
                    new.push(place);
                }
            }
        }
        if matches!(search, Search::Stored) {
            return whole(joined(new));
        }
        new.extend(patterns::private_keys(&rest));
        new.extend(patterns::tokens(&rest));
        let mut found = Vec::new();
        // Beside a masked place a token can have edges it did not have before.
        while !new.is_empty() {
            let places = whole(joined(new));
            rest = replace(&rest, &places, blank);
            found.extend(places);
            new = patterns::tokens(&rest).collect();
        }
        joined(found)
    }

    fn cut_value(&self, text: &[u8]) -> Option<Range<usize>> {
        if !self.cut_titles {
            return None;
        }
        let kept = text.strip_suffix(CUT.encode_utf8(&mut [0; 4]).as_bytes())?;
        // The cut may have left an escape open, or the value itself has what looks like one there.
        let begun = [kept, closed(kept)].map(|text| self.values.begun(text));
        let long = begun.into_iter().filter(|part| part.len() >= MIN_PART);
        Some(long.map(|part| part.start).min()?..kept.len())
    }

    /// Whether `name` holds a stored value or a known token, or a value the way a branch that is
    /// made from a title has it.
    pub fn in_name(&self, name: &str) -> bool {
        // A long name was cut, and a name that was taken got a number.
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let base = base.strip_suffix('-').unwrap_or(name);
        let cut = |end: &str| self.names.begun(end.as_bytes()).len() >= MIN_PART;
        // Two dashes, so that no value goes on behind a `/`.
        let words = format!("-{}-", name.replace('/', "--"));
        self.names.contains(name.as_bytes())
            || self.words.contains(words.as_bytes())
            || cut(name)
            || cut(base)
            || !self.find(name).is_empty()
    }

    /// `text` with `MASK` in each place of `find`. Masking the result again changes nothing.
    pub fn mask(&self, text: &str) -> Masked {
        let found = self.find(text);
        Masked {
            text: replace(text, &found, |out, _| out.push_str(MASK)),
            count: found.len() as u32,
        }
    }
}

/// JSON and URL escapes read together, with the original byte range of each character.
/// An invalid URL byte interrupts the reading without hiding valid text on either side.
pub fn decoded_chars(text: &str) -> Vec<(char, Range<usize>)> {
    let reading = Reading::whole(text);
    let mut chars = Vec::new();
    let mut at = 0;
    for chunk in reading.bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            let end = at + c.len_utf8();
            chars.push((c, reading.place(at..end)));
            at = end;
        }
        if !chunk.invalid().is_empty() {
            let end = at + chunk.invalid().len();
            chars.push((char::REPLACEMENT_CHARACTER, reading.place(at..end)));
            at = end;
        }
    }
    chars
}

/// How a value may be written in a log: as it is, inside JSON and inside Rust's `Debug`, without
/// the quotes around it. An empty value has no form.
pub fn forms(value: &[u8]) -> Vec<Zeroizing<Vec<u8>>> {
    if value.is_empty() {
        return Vec::new();
    }
    let mut forms = vec![Zeroizing::new(value.to_vec())];
    let Ok(text) = std::str::from_utf8(value) else {
        return forms;
    };
    // Pre-size to the worst case (6 bytes per input byte plus quotes) so the
    // buffers never regrow and no freed chunk keeps a copy of the secret.
    let capacity = text.len().saturating_mul(6).saturating_add(2);
    let mut json = Zeroizing::new(Vec::with_capacity(capacity));
    serde_json::to_writer(&mut *json, text).expect("a string is always JSON");
    let mut debug = Zeroizing::new(String::with_capacity(capacity));
    write!(&mut *debug, "{text:?}").expect("a string takes every write");
    for escaped in [json.as_slice(), debug.as_bytes()] {
        let inner = &escaped[1..escaped.len() - 1];
        if inner != value {
            forms.push(Zeroizing::new(inner.to_vec()));
        }
    }
    forms
}

/// `None` when the values cannot be searched for. Every pattern is whole UTF-8, so a find never
/// begins or ends inside a character.
fn matchers(values: &[Zeroizing<Vec<u8>>]) -> Option<Known> {
    if values.iter().map(|value| value.len()).sum::<usize>() > MAX_VALUES {
        return None;
    }
    let mut patterns = Vec::new();
    let mut names = Vec::new();
    for value in values {
        let text = std::str::from_utf8(value).ok()?;
        patterns.extend(forms(value));
        names.push(dashed(text));
        if !text.contains(LINE_BREAKS) {
            continue;
        }
        // The text may end its lines in the other way, and a break around the value is often only
        // how it was stored.
        for text in [with_breaks(text, "\n"), with_breaks(text, "\r\n")] {
            patterns.extend(forms(text.as_bytes()));
            patterns.extend(forms(text.trim_matches(LINE_BREAKS).as_bytes()));
        }
        // It may also hold only some lines of the value, with another indentation.
        let lines = text.split(LINE_BREAKS).map(str::trim);
        for line in lines.filter(|line| line.len() >= MIN_PART) {
            patterns.extend(forms(line.as_bytes()));
            names.push(dashed(line));
        }
    }
    names.retain(|name| name.len() >= MIN_WORD);
    let (names, words): (Vec<_>, Vec<_>) =
        names.into_iter().partition(|name| name.len() >= MIN_PART);
    let words = words
        .iter()
        .map(|word| Zeroizing::new(["-", word.as_str(), "-"].concat()));
    patterns.sort_unstable_by(|a, b| a.as_slice().cmp(b.as_slice()));
    patterns.dedup();
    Some(Known {
        values: Matcher::compile(&patterns)?,
        cut_titles: false,
        names: Matcher::compile(&names)?,
        words: Matcher::compile(&words.collect::<Vec<_>>())?,
    })
}

/// `text` as devbox makes a branch name of a title: its ASCII letters and digits in lower case, and
/// one dash for what is between them. In a buffer that never regrows.
fn dashed(text: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len()));
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(byte.to_ascii_lowercase().into());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let end = out.trim_end_matches('-').len();
    out.truncate(end);
    out
}

/// `text` with `to` for each line break, in a buffer that never regrows.
fn with_breaks(text: &str, to: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len() * 2));
    for line in text.split_inclusive('\n') {
        match line.strip_suffix('\n') {
            Some(line) => {
                out.push_str(line.strip_suffix('\r').unwrap_or(line));
                out.push_str(to);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// In order, and as one where they overlap or touch.
fn joined(mut found: Vec<Range<usize>>) -> Vec<Range<usize>> {
    found.sort_unstable_by_key(|range| range.start);
    found.dedup_by(|next, last| {
        let one = next.start <= last.end;
        if one {
            last.end = last.end.max(next.end);
        }
        one
    });
    found
}

/// `text` with what `fill` writes for the length of each place. The places come from `joined`.
fn replace(text: &str, places: &[Range<usize>], fill: impl Fn(&mut String, usize)) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for place in places {
        out.push_str(&text[from..place.start]);
        fill(&mut out, place.len());
        from = place.end;
    }
    out.push_str(&text[from..]);
    out
}
