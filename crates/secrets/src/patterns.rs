//! The token shapes devbox recognises in free text. Only these known shapes are found: a value such
//! as `password=…` looks like any other word and stays.
use crate::redact::MASK;
use regex::Regex;
use std::{borrow::Cow, ops::Range, sync::LazyLock};

// Prefixed tokens match anywhere. A `{{secret:name}}` reference is consumed first, so that a
// token-shaped name is not one.
static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<reference>\{\{secret:[A-Za-z_][A-Za-z0-9_]{0,127}\}\})|(?P<secret>(?:(?-u:\b)sk[_-]|ghp_|github_pat_|glpat-|xox[baprs]-)[A-Za-z0-9_.-]{12,}|AKIA[A-Z0-9]{16})")
        .expect("constant token pattern")
});
// Apart from the others: the dashes of a header also fit a token in front of it, which would
// otherwise swallow them.
static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----").expect("constant key pattern")
});
static PRIVATE_KEY_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----END [A-Z ]*PRIVATE KEY-----").expect("constant key pattern")
});
// A JWT is a whole run of the token alphabet, not a part of a longer one; the dots that may end
// a sentence behind it are not part of it. The app uses the same
// grammar without an unanchored backtracking JWT regex.
static JWT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_.-])([A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})\.*(?:$|[^A-Za-z0-9_.-])")
        .expect("constant JWT pattern")
});

/// Where the tokens are, except private keys.
pub(crate) fn tokens(text: &str) -> impl Iterator<Item = Range<usize>> {
    let prefixed = PREFIX
        .captures_iter(text)
        .filter_map(|found| Some(found.name("secret")?.range()));
    // Searched again from the end of the token, not of the match: the character behind a JWT may
    // be the one in front of the next.
    let mut from = 0;
    let jwts = std::iter::from_fn(move || {
        let token = JWT.captures_at(text, from)?.get(1)?;
        from = token.end();
        Some(token.range())
    });
    prefixed.chain(jwts)
}

/// Each private key from its first line to its last. Of a text that is a part of a log either may be
/// missing: a key without an end goes on to the end of the text, and an end without a beginning
/// hides everything since the key before it.
pub(crate) fn private_keys(text: &str) -> Vec<Range<usize>> {
    let begins = PRIVATE_KEY.find_iter(text).map(|at| (at.range(), true));
    let ends = PRIVATE_KEY_END
        .find_iter(text)
        .map(|at| (at.range(), false));
    let mut edges: Vec<_> = begins.chain(ends).collect();
    edges.sort_by_key(|(at, _)| at.start);
    let mut keys = Vec::new();
    let (mut open, mut done) = (None, 0);
    for (at, begins) in edges {
        if begins {
            open.get_or_insert(at.start);
        } else {
            keys.push(open.take().unwrap_or(done)..at.end);
            done = at.end;
        }
    }
    keys.extend(open.map(|start| start..text.len()));
    keys
}

pub fn contains_known_token(text: &str) -> bool {
    PRIVATE_KEY.is_match(text) || tokens(text).next().is_some()
}

/// `text` with each token replaced by `MASK`. A private key header hides all of it, since the key
/// follows on lines that have no shape of their own.
pub fn mask_known_tokens(text: &str) -> Cow<'_, str> {
    if PRIVATE_KEY.is_match(text) {
        return Cow::Borrowed(MASK);
    }
    let mut found: Vec<_> = tokens(text).collect();
    if found.is_empty() {
        return Cow::Borrowed(text);
    }
    found.sort_by_key(|range| range.start);
    let mut masked = String::with_capacity(text.len());
    let mut done = 0;
    for range in found {
        // Overlapping finds are one mask.
        if range.start >= done {
            masked.push_str(&text[done..range.start]);
            masked.push_str(MASK);
        }
        done = done.max(range.end);
    }
    masked.push_str(&text[done..]);
    Cow::Owned(masked)
}

#[cfg(test)]
#[path = "patterns_tests.rs"]
mod tests;
