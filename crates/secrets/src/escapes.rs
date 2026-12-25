//! A text as its reader sees it: the escapes of JSON and of URLs decoded, each byte with its place in
//! the text. Everything is one pass; nothing decoded is decoded again.
use std::ops::Range;

/// Which escapes a reading decodes.
#[derive(Clone, Copy)]
struct Kinds {
    json: bool,
    url: bool,
    /// `+` is a space in the query of a URL and itself everywhere else.
    plus: bool,
}
const PLAIN: Kinds = Kinds {
    json: false,
    url: false,
    plus: false,
};
const BOTH: Kinds = Kinds {
    json: true,
    url: true,
    plus: false,
};

pub(crate) struct Reading {
    pub(crate) bytes: Vec<u8>,
    /// Where the letter or the escape of each byte starts in the text; the length of the text last.
    starts: Vec<usize>,
}

/// The text as it is, and as it reads with escapes. A value may hold what looks like an escape of one
/// kind while the text escapes it in the other, so each kind is decoded alone too.
pub(crate) fn readings(text: &str) -> impl Iterator<Item = Reading> {
    let (json, url, plus) = (text.contains('\\'), text.contains('%'), text.contains('+'));
    [
        (true, PLAIN),
        (
            json,
            Kinds {
                json: true,
                ..PLAIN
            },
        ),
        (url, Kinds { url: true, ..PLAIN }),
        (json && url, BOTH),
        (
            plus,
            Kinds {
                json: false,
                plus: true,
                ..BOTH
            },
        ),
        (json && plus, Kinds { plus: true, ..BOTH }),
    ]
    .into_iter()
    .filter(|(differs, _)| *differs)
    .map(|(_, kinds)| Reading::new(text, kinds))
}

impl Reading {
    /// With every escape decoded.
    pub(crate) fn whole(text: &str) -> Self {
        Self::new(text, BOTH)
    }

    fn new(text: &str, kinds: Kinds) -> Self {
        let text = text.as_bytes();
        // No escape is shorter than what it stands for.
        let mut bytes = Vec::with_capacity(text.len());
        let mut starts = Vec::with_capacity(text.len() + 1);
        let mut at = 0;
        while at < text.len() {
            let len = match text[at] {
                b'\\' if kinds.json => json(&text[at..], &mut bytes),
                b'%' if kinds.url => percent(&text[at..], &mut bytes),
                b'+' if kinds.plus => {
                    bytes.push(b' ');
                    Some(1)
                }
                _ => None,
            };
            if len.is_none() {
                bytes.push(text[at]);
            }
            starts.resize(bytes.len(), at);
            at += len.unwrap_or(1);
        }
        starts.push(text.len());
        Self { bytes, starts }
    }

    /// The place in the text of a part of `bytes` that is whole characters.
    pub(crate) fn place(&self, part: Range<usize>) -> Range<usize> {
        self.starts[part.start]..self.starts[part.end]
    }

    /// A place in the text with the whole of the escapes it begins or ends in.
    pub(crate) fn widened(&self, place: Range<usize>) -> Range<usize> {
        let start = self.starts.partition_point(|at| *at <= place.start) - 1;
        let end = self.starts.partition_point(|at| *at < place.end);
        self.place(start..end)
    }
}

/// The bytes of a reading without the escape that a cut left open at their end.
pub(crate) fn closed(bytes: &[u8]) -> &[u8] {
    let open = |at: &usize| match &bytes[*at..] {
        [b'\\'] => true,
        [b'\\', b'u', digits @ ..] => digits.len() < 4 && hex(digits).is_some(),
        [b'%', digits @ ..] => digits.len() < 2 && hex(digits).is_some(),
        _ => false,
    };
    let end = (bytes.len().saturating_sub(5)..bytes.len()).find(open);
    let bytes = &bytes[..end.unwrap_or(bytes.len())];
    // The first half of a pair of surrogates was read as this.
    let half = "\u{fffd}".as_bytes();
    bytes.strip_suffix(half).unwrap_or(bytes)
}

/// Writes what the JSON escape at the start of `text` stands for and answers its length. Half of a
/// pair of surrogates stands for U+FFFD.
fn json(text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix(b"\\u")?;
        hex(digits).map(|unit| unit as u16)
    };
    let letter = match text.get(1)? {
        letter @ (b'"' | b'\\' | b'/') => *letter,
        b'b' => 0x08,
        b'f' => 0x0c,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'u' => {
            let units = [Some(unit(0)?), unit(6)];
            let letter = char::decode_utf16(units.into_iter().flatten()).next()?;
            let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
            out.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
            return Some(6 * letter.len_utf16());
        }
        _ => return None,
    };
    out.push(letter);
    Some(2)
}

fn percent(text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    out.push(hex(text.get(1..3)?)? as u8);
    Some(3)
}

fn hex(digits: &[u8]) -> Option<u32> {
    digits.iter().try_fold(0, |n, digit| {
        Some(n * 16 + char::from(*digit).to_digit(16)?)
    })
}
