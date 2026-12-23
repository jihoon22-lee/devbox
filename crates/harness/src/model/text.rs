//! What is done to a tool's text before it is kept or shown.

use sha2::{Digest, Sha256};
use std::iter::Peekable;
use std::str::Chars;

/// Stands for what [`middle`] took out.
const MARK: &str = "\n…\n";
const MAX_ID: usize = 256;

/// Removes control characters and terminal escape sequences, and what a lone CR overwrote.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => out.push(c),
            '\r' => {
                while chars.next_if_eq(&'\r').is_some() {}
                if chars.peek() != Some(&'\n') {
                    out.truncate(out.rfind('\n').map_or(0, |at| at + 1));
                }
            }
            '\u{1b}' => skip_escape(&mut chars),
            '\u{9b}' => skip_csi(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => skip_string(&mut chars),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The rest of a sequence that began with ESC. One that was cut off goes to the end.
fn skip_escape(chars: &mut Peekable<Chars<'_>>) {
    match chars.peek() {
        Some('[') => {
            chars.next();
            skip_csi(chars);
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            chars.next();
            skip_string(chars);
        }
        _ => {
            while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}
            chars.next_if(|c| ('0'..='~').contains(c));
        }
    }
}

fn skip_csi(chars: &mut Peekable<Chars<'_>>) {
    // Parameters and intermediates, then one final byte. Anything else is not part of it.
    while chars.next_if(|c| (' '..='?').contains(c)).is_some() {}
    chars.next_if(|c| ('@'..='~').contains(c));
}

/// An OSC, DCS or similar string, up to BEL or the string terminator.
fn skip_string(chars: &mut Peekable<Chars<'_>>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{7}' | '\u{9c}' => return,
            '\u{1b}' if chars.next_if_eq(&'\\').is_some() => return,
            _ => {}
        }
    }
}

/// For the text of a request: nothing is removed, and what could not be seen or would reorder
/// the line is written as `\u{…}`.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if unseen(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

fn unseen(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{feff}' => true,
        '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' => true,
        '\u{e0000}'..='\u{e007f}' => true,
        c => c.is_control(),
    }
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
