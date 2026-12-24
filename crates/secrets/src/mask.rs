//! Finds stored values and known tokens in a text that is about to be shown or kept, and masks them.
//! A value, its name and the places found are never logged and never part of an error.
pub use crate::redact::MASK;
use crate::{R, SecretsService, patterns, redact::Matcher};
use devbox_protocol::Fail;
use std::{fmt::Write as _, ops::Range};
use zeroize::Zeroizing;

/// All stored values together: as much as one run may be given.
const MAX_VALUES: usize = 1024 * 1024;
/// A shorter line of a value is too often an ordinary word.
const MIN_LINE: usize = 8;

// Deliberately no Debug implementation: the text is the user's.
pub struct Masked {
    pub text: String,
    /// The masked places. Places that touch are one.
    pub count: u32,
}

impl SecretsService {
    /// Where stored values and known tokens are, in order and apart from each other. The letters of
    /// a `[REDACTED]` that is there already are not looked at. `Locked` or `KeyMismatch` when there
    /// are stored values that cannot be read: a text never passes as searched when it was not.
    pub async fn find_known(&self, text: &str) -> R<Vec<Range<usize>>> {
        let values = self.stored_values().await?;
        let text = text.to_owned();
        // Many values make a large matcher, which must not hold up the terminals.
        tokio::task::spawn_blocking(move || find(&values, &text))
            .await
            .ok()
            .flatten()
            .ok_or_else(|| Fail::Internal("search a text for stored secrets".into()))
    }

    /// `text` with `MASK` in each place of `find_known`. Masking the result again changes nothing.
    pub async fn mask_known(&self, text: &str) -> R<Masked> {
        let found = self.find_known(text).await?;
        Ok(Masked {
            text: replace(text, &found, |out, _| out.push_str(MASK)),
            count: found.len() as u32,
        })
    }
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
fn matcher(values: &[Zeroizing<Vec<u8>>]) -> Option<Matcher> {
    if values.iter().map(|value| value.len()).sum::<usize>() > MAX_VALUES {
        return None;
    }
    let mut patterns = Vec::new();
    for value in values {
        let text = std::str::from_utf8(value).ok()?;
        patterns.extend(forms(value));
        if text.contains(['\n', '\r']) {
            // The text may hold only some lines of the value, with another indentation.
            let lines = text.split(['\n', '\r']).map(str::trim);
            for line in lines.filter(|line| line.len() >= MIN_LINE) {
                patterns.extend(forms(line.as_bytes()));
            }
        }
    }
    Matcher::compile(&patterns)
}

fn find(values: &[Zeroizing<Vec<u8>>], text: &str) -> Option<Vec<Range<usize>>> {
    let matcher = matcher(values)?;
    let blank = |out: &mut String, len| out.extend(std::iter::repeat_n('\0', len));
    // No value, no token and no edge of a key has a NUL in it: what is blank is never part of a find.
    let mut rest = text.replace(MASK, &"\0".repeat(MASK.len()));
    let mut found = Vec::new();
    let mut new = matcher.find(rest.as_bytes());
    new.extend(patterns::private_keys(&rest));
    new.extend(patterns::tokens(&rest));
    // Beside a masked place a token can have edges it did not have before.
    while !new.is_empty() {
        let places = joined(new);
        rest = replace(&rest, &places, blank);
        found.extend(places);
        new = patterns::tokens(&rest).collect();
    }
    Some(joined(found))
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
