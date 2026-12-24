//! What is done to a tool's text before it is kept or shown.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

/// Stands for what [`middle`] took out.
pub(super) const MARK: &str = "\n…\n";
const MAX_ID: usize = 256;
/// A string sequence still open after this many characters is taken to have no end.
const MAX_SEQUENCE: u32 = 4096;

/// Removes control characters and terminal escape sequences, and what was written over after a
/// lone CR.
pub fn clean(text: &str) -> String {
    Cleaner::default().push(text)
}

/// [`clean`] for a text that arrives in pieces. What it returns can only be appended, so a line
/// an earlier piece gave out is not taken back: writing over it starts a new line instead.
///
/// It keeps where it is in a sequence and no bytes of it. Nothing is owed at the end.
///
/// CAN and SUB end any sequence. An OSC, DCS or similar string is also over after
/// [`MAX_SEQUENCE`] characters, so that a stray start cannot hide the rest of a stream.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Cleaner {
    #[serde(skip_serializing_if = "is_default")]
    state: State,
    /// A CR was seen and nothing has been written after it.
    #[serde(skip_serializing_if = "is_default")]
    returned: bool,
    /// An earlier piece gave out text of the current line.
    #[serde(skip_serializing_if = "is_default")]
    given: bool,
    /// Characters taken by the open string sequence.
    #[serde(skip_serializing_if = "is_default")]
    taken: u32,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    #[default]
    Text,
    Escape,
    /// ESC and intermediate bytes, waiting for the final one.
    Intermediate,
    Csi,
    /// An OSC, DCS or similar string, up to BEL or the string terminator.
    Str,
    StrEscape,
}

impl Cleaner {
    pub fn push(&mut self, piece: &str) -> String {
        let mut out = String::with_capacity(piece.len());
        for c in piece.chars() {
            self.take(c, &mut out);
        }
        match out.rfind('\n') {
            Some(at) => self.given = at + 1 < out.len(),
            None => self.given |= !out.is_empty(),
        }
        out
    }

    fn take(&mut self, c: char, out: &mut String) {
        use State::{Csi, Escape, Intermediate, Str, StrEscape, Text};
        let in_string = matches!(self.state, Str | StrEscape);
        let next = match (self.state, c) {
            (Escape | Intermediate | Csi | Str | StrEscape, '\u{18}' | '\u{1a}') => Text,
            (Escape, '[') => Csi,
            (Escape, ']' | 'P' | 'X' | '^' | '_') => Str,
            (Escape | Intermediate, ' '..='/') => Intermediate,
            (Escape | Intermediate, '0'..='~') => Text,
            // Parameters and intermediates, then one final byte.
            (Csi, ' '..='?') => Csi,
            (Csi, '@'..='~') => Text,
            (Str | StrEscape, '\u{7}' | '\u{9c}') | (StrEscape, '\\') => Text,
            (Str | StrEscape, '\u{1b}') => StrEscape,
            (Str | StrEscape, _) => Str,
            // Anything else is not part of a sequence.
            (Text | Escape | Intermediate | Csi, c) => self.text(c, out),
        };
        self.taken = match next {
            Str | StrEscape if in_string => self.taken + 1,
            _ => 0,
        };
        self.state = if self.taken < MAX_SEQUENCE {
            next
        } else {
            self.taken = 0;
            // An ESC at the very limit still starts a sequence of its own.
            if matches!(next, StrEscape) {
                Escape
            } else {
                Text
            }
        };
    }

    fn text(&mut self, c: char, out: &mut String) -> State {
        match c {
            '\n' => {
                self.returned = false;
                out.push(c);
            }
            '\r' => self.returned = true,
            '\u{1b}' => return State::Escape,
            '\u{9b}' => return State::Csi,
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => return State::Str,
            c if c.is_control() && c != '\t' => {}
            c => {
                if std::mem::take(&mut self.returned) {
                    self.write_over(out);
                }
                out.push(c);
            }
        }
        State::Text
    }

    fn write_over(&mut self, out: &mut String) {
        match out.rfind('\n') {
            Some(at) => out.truncate(at + 1),
            None => {
                out.clear();
                if std::mem::take(&mut self.given) {
                    out.push('\n');
                }
            }
        }
    }
}

/// For the text of a request: nothing is removed, and what could not be seen or would reorder
/// the line is written as `\u{…}`.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    for c in text.chars() {
        let picks_emoji = c == '\u{fe0f}' && before.is_some_and(has_emoji_form);
        if unseen(c) && !picks_emoji {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
        before = Some(c);
    }
    out
}

/// For the diff of a file: like [`visible`], except that a carriage return at the end of a line
/// is only its line ending. Where lines end both ways, every one is written out, so that a change
/// of nothing but the ending does not look like none.
pub fn patch(text: &str) -> String {
    // The diff's own lines end in a plain LF whatever the file's lines do.
    let own = ["@@", "--- ", "+++ ", "\\ No newline"];
    let mut lines = text
        .split_inclusive('\n')
        .filter(|line| !own.iter().any(|start| line.starts_with(start)));
    let bare = lines.any(ends_bare);
    endings(text, bare)
}

/// The texts before and after a change, as they are drawn. The CR of a CR LF is left out only
/// when the old text has such line ends and neither text has a bare LF: one that is brought into a
/// file is not hidden.
pub fn patches(old: &str, new: &str) -> [String; 2] {
    let bare = |text: &str| text.split_inclusive('\n').any(ends_bare);
    let shown = !old.contains("\r\n") || bare(old) || bare(new);
    [old, new].map(|text| endings(text, shown))
}

fn ends_bare(line: &str) -> bool {
    line.ends_with('\n') && !line.ends_with("\r\n")
}

fn endings(text: &str, bare: bool) -> String {
    if bare {
        visible(text)
    } else {
        visible(&text.replace("\r\n", "\n"))
    }
}

/// A line of a tool with `\ufffd` for every surrogate escape that lacks its other half. One
/// such escape makes `serde_json` refuse the whole string, so a command would read as empty.
/// Any other line is returned as it is.
pub fn mend_surrogates(line: &[u8]) -> Cow<'_, [u8]> {
    let mut line = Cow::Borrowed(line);
    let unit = |line: &[u8], at: usize| {
        let hex = line.get(at..at + 6)?.strip_prefix(b"\\u")?;
        u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()
    };
    let mut at = 0;
    while let Some(next) = line[at..].iter().position(|byte| *byte == b'\\') {
        at += next;
        // Both characters of `\\` are passed over, so what follows it is no escape.
        at += match unit(&line, at) {
            Some(0xd800..=0xdbff) if matches!(unit(&line, at + 6), Some(0xdc00..=0xdfff)) => 12,
            Some(0xd800..=0xdfff) => {
                line.to_mut()[at..at + 6].copy_from_slice(b"\\ufffd");
                6
            }
            _ => 2,
        };
        at = at.min(line.len());
    }
    line
}

/// Control and direction characters, and those drawn as nothing or as a blank.
fn unseen(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{feff}' => true,
        '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{2800}' | '\u{3164}'
        | '\u{ffa0}' => true,
        '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' => true,
        '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{fff0}'..='\u{fffb}' => true,
        '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}' => true,
        c => c.is_control(),
    }
}

/// Whether U+FE0F after it picks an emoji drawing: the blocks that hold the emoji (copyright,
/// punctuation and letter-like signs, arrows, technical and dingbat symbols, CJK marks, and the
/// pictographs from U+1F000).
fn has_emoji_form(c: char) -> bool {
    matches!(
        c,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21aa}'
            | '\u{2300}'..='\u{23ff}' | '\u{24c2}' | '\u{25aa}'..='\u{27bf}' | '\u{2934}' | '\u{2935}'
            | '\u{2b05}'..='\u{2b55}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
            | '\u{1f000}'..='\u{1faff}'
    )
}

/// Keeps the start and the end of a text over `limit` bytes. Also answers how many bytes of
/// `text` are no longer in it.
///
/// A text that was cut before and has grown since keeps the same start and the same one mark.
pub fn middle(text: String, limit: usize) -> (String, u64) {
    if text.len() <= limit {
        return (text, 0);
    }
    let keep = limit.saturating_sub(MARK.len());
    let half = keep / 2;
    // An earlier cut ends the start up to three bytes short of the half, at a character boundary.
    let head = (half.saturating_sub(3)..=half)
        .find(|&at| text.as_bytes()[at..].starts_with(MARK.as_bytes()))
        .unwrap_or_else(|| text.floor_char_boundary(half));
    let tail = text.ceil_char_boundary(text.len() - (keep - half));
    let out = [&text[..head], MARK, &text[tail..]].concat();
    (out, (tail - head) as u64)
}

/// [`middle`] for a text that carries the count of what it has lost so far.
pub(crate) fn middle_counted(text: &mut String, left_out: &mut u64, limit: usize) {
    let (cut, lost) = middle(std::mem::take(text), limit);
    *text = cut;
    if lost > 0 {
        // The mark of the earlier cut was not part of the tool's text.
        let mark = if *left_out > 0 { MARK.len() as u64 } else { 0 };
        *left_out += lost.saturating_sub(mark);
    }
}

/// Cuts the end of a text over `limit` bytes and puts "…" there. Says whether it did.
pub(crate) fn cut_end(text: &mut String, limit: usize) -> bool {
    if text.len() <= limit {
        return false;
    }
    text.truncate(text.floor_char_boundary(limit - '…'.len_utf8()));
    text.push('…');
    true
}

/// A tool's id as it is, or its SHA-256 when it is too long to keep.
pub fn short_id(id: &str) -> String {
    if id.len() <= MAX_ID {
        id.to_owned()
    } else {
        sha256_hex(id.as_bytes())
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
