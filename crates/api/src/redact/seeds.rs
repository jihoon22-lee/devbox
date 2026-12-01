//! Operation-owned raw values and bounded byte variants. Seeds and pattern buffers are
//! allocated at their final size and zeroized on drop; matcher-internal copies are not.
use crate::ApiError;
use zeroize::{Zeroize, Zeroizing};
pub(crate) const MAX_SEEDS: usize = 1024;
pub(crate) const MAX_SEED_BYTES: usize = 256 * 1024;
/// Prior-turn cookie seeds retained across turns in long-lived sessions (MCP/SSE);
/// bounded so rotating `Set-Cookie` headers never exhaust `MAX_SEEDS` or rebuild huge automata.
const MAX_RETAINED_COOKIES: usize = 64;
pub(crate) const MAX_PATTERNS: usize = 4096;
pub(crate) const MAX_PATTERN_BYTES: usize = 1024 * 1024;
const HEX: &[u8; 16] = b"0123456789ABCDEF";
#[derive(Default)]
pub(super) struct Seeds {
    values: Zeroizing<Vec<Vec<u8>>>,
    /// Parallel to `values`: whether the value also guards cross-origin redirects/headers.
    /// Cookie-derived values only redact display/history (S6-6b B4).
    guard: Vec<bool>,
    /// Parallel to `values`: `Some(turn)` for cookie-only seeds so long-lived sessions
    /// evict the oldest-turn prior cookies (LRU across turns, FIFO within a turn) without
    /// failing closed or evicting credentials.
    cookie_turn: Vec<Option<u64>>,
    turn: u64,
    bytes: usize,
}
pub(super) fn failed(reason: &str) -> ApiError {
    ApiError::RedactionFailed {
        reason: reason.into(),
    }
}
impl Seeds {
    pub fn begin_turn(&mut self) {
        self.turn = self.turn.saturating_add(1);
    }
    /// A credential or secret value: redacts output and guards cross-origin hops.
    pub fn add(&mut self, value: &[u8]) -> Result<bool, ApiError> {
        self.insert(value, true)
    }
    /// A cookie-derived value: redacts output only.
    pub fn add_cookie(&mut self, value: &[u8]) -> Result<bool, ApiError> {
        self.insert(value, false)
    }
    pub fn evict_one_stale_cookie(&mut self) -> bool {
        if let Some((idx, _)) = self
            .guard
            .iter()
            .zip(&self.cookie_turn)
            .enumerate()
            .filter_map(|(idx, (guard, turn))| {
                (!*guard)
                    .then_some(*turn)
                    .flatten()
                    .filter(|&t| t < self.turn)
                    .map(|t| (idx, t))
            })
            .min_by_key(|&(_, turn)| turn)
        {
            let mut removed = self.values.remove(idx);
            self.bytes = self.bytes.saturating_sub(removed.len());
            removed.zeroize();
            self.guard.remove(idx);
            self.cookie_turn.remove(idx);
            true
        } else {
            false
        }
    }
    fn cookie_count(&self) -> usize {
        self.guard.iter().filter(|guard| !**guard).count()
    }
    fn evict_stale_cookies(&mut self, needed_bytes: usize, enforce_cookie_cap: bool) {
        while self.values.len() >= MAX_SEEDS
            || (enforce_cookie_cap && self.cookie_count() >= MAX_RETAINED_COOKIES)
            || needed_bytes > MAX_SEED_BYTES.saturating_sub(self.bytes)
        {
            if !self.evict_one_stale_cookie() {
                break;
            }
        }
    }
    fn insert(&mut self, value: &[u8], guard: bool) -> Result<bool, ApiError> {
        if value.is_empty() {
            return Ok(false);
        }
        if let Some(at) = self.values.iter().position(|v| v.as_slice() == value) {
            // The same bytes seen as a credential later must start guarding.
            let upgrade = guard && !self.guard[at];
            self.guard[at] |= guard;
            if self.guard[at] {
                self.cookie_turn[at] = None;
            } else {
                self.cookie_turn[at] = Some(self.turn);
            }
            return Ok(upgrade);
        }
        if value.len() <= MAX_SEED_BYTES {
            self.evict_stale_cookies(value.len(), !guard);
        }
        if self.values.len() >= MAX_SEEDS || value.len() > MAX_SEED_BYTES.saturating_sub(self.bytes)
        {
            return Err(failed("capacity"));
        }
        self.bytes += value.len();
        self.values.push(value.to_vec());
        self.guard.push(guard);
        self.cookie_turn.push((!guard).then_some(self.turn));
        Ok(true)
    }
    /// All variants, or only those of guarding (non-cookie) values.
    pub fn patterns(&self, guard_only: bool) -> Result<Zeroizing<Vec<Vec<u8>>>, ApiError> {
        let mut patterns = Zeroizing::new(Vec::new());
        let mut bytes = 0;
        for (value, _) in self
            .values
            .iter()
            .zip(&self.guard)
            .filter(|(_, guard)| **guard || !guard_only)
        {
            pattern(&mut patterns, &mut bytes, value.iter().copied())?;
            pattern(&mut patterns, &mut bytes, encoded(value, true))?;
            pattern(&mut patterns, &mut bytes, encoded(value, false))?;
            if std::str::from_utf8(value).is_ok() {
                pattern(&mut patterns, &mut bytes, json(value))?;
            }
        }
        Ok(patterns)
    }
}
fn pattern<I: Iterator<Item = u8> + Clone>(
    patterns: &mut Vec<Vec<u8>>,
    bytes: &mut usize,
    value: I,
) -> Result<(), ApiError> {
    let length = value.clone().count();
    if length == 0
        || patterns
            .iter()
            .any(|p| p.len() == length && value.clone().eq(p.iter().copied()))
    {
        return Ok(());
    }
    if patterns.len() >= MAX_PATTERNS || length > MAX_PATTERN_BYTES.saturating_sub(*bytes) {
        return Err(failed("capacity"));
    }
    // All retained allocation sizes are admitted before collecting the bytes. Exact capacity
    // means no growth reallocation leaves a partial unzeroized copy behind.
    *bytes += length;
    let mut pattern = Vec::with_capacity(length);
    pattern.extend(value);
    patterns.push(pattern);
    Ok(())
}
fn encoded(value: &[u8], form: bool) -> impl Iterator<Item = u8> + Clone + '_ {
    value.iter().flat_map(move |b| {
        let mut out = [0; 3];
        let n = if b.is_ascii_alphanumeric() || b"*-._".contains(b) {
            out[0] = *b;
            1
        } else if *b == b' ' && form {
            out[0] = b'+';
            1
        } else {
            out = [b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]];
            3
        };
        out.into_iter().take(n)
    })
}
fn json(value: &[u8]) -> impl Iterator<Item = u8> + Clone + '_ {
    value.iter().flat_map(|b| {
        let mut out = [0; 6];
        let escaped = match *b {
            b'"' => Some(b'"'),
            b'\\' => Some(b'\\'),
            b'\n' => Some(b'n'),
            b'\r' => Some(b'r'),
            b'\t' => Some(b't'),
            8 => Some(b'b'),
            12 => Some(b'f'),
            _ => None,
        };
        let n = if let Some(escaped) = escaped {
            out[0] = b'\\';
            out[1] = escaped;
            2
        } else if *b < 0x20 {
            out = [
                b'\\',
                b'u',
                b'0',
                b'0',
                b"0123456789abcdef"[(b >> 4) as usize],
                b"0123456789abcdef"[(b & 15) as usize],
            ];
            6
        } else {
            out[0] = *b;
            1
        };
        out.into_iter().take(n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_encoders_match_existing_library_forms() {
        let ascii: String = (0u8..=127).map(char::from).collect();
        for value in [
            ascii.as_str(),
            "",
            "a b+c/%~",
            "quotes\"back\\slash",
            "한글 😀 é",
        ] {
            let form: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
            assert_eq!(
                encoded(value.as_bytes(), true).collect::<Vec<_>>(),
                form.as_bytes()
            );
            assert_eq!(
                encoded(value.as_bytes(), false).collect::<Vec<_>>(),
                form.replace('+', "%20").as_bytes()
            );
            let expected = serde_json::to_string(value).expect("json string");
            assert_eq!(
                json(value.as_bytes()).collect::<Vec<_>>(),
                expected.as_bytes()[1..expected.len() - 1]
            );
        }
    }

    #[test]
    fn seed_count_bytes_and_duplicates_are_bounded_before_retaining() {
        let mut count = Seeds::default();
        assert!(!count.add(b"").expect("empty"));
        for n in 0..MAX_SEEDS {
            assert!(
                count
                    .add(format!("fixture-{n}").as_bytes())
                    .expect("in budget")
            );
        }
        assert!(!count.add(b"fixture-0").expect("duplicate"));
        assert!(count.add(b"outside-count").is_err());
        assert_eq!(count.values.len(), MAX_SEEDS);
        let mut bytes = Seeds::default();
        assert!(bytes.add(&vec![b'a'; MAX_SEED_BYTES]).expect("at limit"));
        assert!(bytes.add(b"b").is_err());
        assert_eq!(bytes.bytes, MAX_SEED_BYTES);
    }

    #[test]
    fn expanded_patterns_fail_closed_at_byte_and_count_limits() {
        let mut seeds = Seeds::default();
        seeds.add(&vec![0; MAX_SEED_BYTES]).expect("raw budget");
        assert!(
            seeds.patterns(false).is_err(),
            "escaped variants exceed aggregate budget"
        );
        let mut patterns = Vec::new();
        let mut bytes = 0;
        for n in 0..MAX_PATTERNS {
            pattern(&mut patterns, &mut bytes, n.to_be_bytes().into_iter()).expect("at count");
        }
        assert!(
            pattern(
                &mut patterns,
                &mut bytes,
                MAX_PATTERNS.to_be_bytes().into_iter()
            )
            .is_err()
        );
        assert_eq!(patterns.len(), MAX_PATTERNS);
        let length = patterns.len();
        assert!(
            pattern(
                &mut patterns,
                &mut bytes,
                std::iter::repeat_n(b'x', MAX_PATTERN_BYTES)
            )
            .is_err()
        );
        assert_eq!(patterns.len(), length, "rejected pattern is not retained");
    }
}
