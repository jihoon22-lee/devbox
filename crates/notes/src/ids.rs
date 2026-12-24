//! The names of a database: which characters an ID, a property key and a choice may
//! have, and the one a name suggests. The app proposes by the same rules (`ids.json`).

const MAX_CHARS: usize = 64;
/// Words one of the two YAML readers does not read as text.
const RESERVED: [&str; 9] = ["true", "false", "yes", "no", "on", "off", "null", "y", "n"];
/// Keys that already mean something in a note.
const TAKEN: [&str; 4] = ["title", "tags", "aliases", "cssclasses"];

/// A letter is Unicode Alphabetic and a digit is ASCII, never `is_alphanumeric`.
pub(crate) fn part(c: char) -> bool {
    c.is_alphabetic() || c.is_ascii_digit() || matches!(c, '-' | '_')
}

pub(crate) fn reserved(s: &str) -> bool {
    RESERVED.iter().any(|word| s.eq_ignore_ascii_case(word))
}

fn word(s: &str, start: fn(char) -> bool) -> bool {
    s.starts_with(start) && s.chars().all(part) && s.chars().count() <= MAX_CHARS
}

/// The ID of a database, a row or a view.
pub(crate) fn valid_id(s: &str) -> bool {
    word(s, |c| c.is_alphabetic() || c.is_ascii_digit())
}

/// A property key.
pub(crate) fn valid_key(s: &str) -> bool {
    valid_choice(s) && !TAKEN.contains(&s) && !s.starts_with("devbox-")
}

/// The stored value of a choice.
pub(crate) fn valid_choice(s: &str) -> bool {
    word(s, char::is_alphabetic) && !reserved(s)
}

/// The ID a name suggests. `letter` is for what has to start with a letter (a key or a
/// choice). Empty when there is nothing to suggest.
pub(crate) fn propose(name: &str, letter: bool) -> String {
    let mut kept = String::new();
    for c in name.trim().chars() {
        let c = if c.is_whitespace() { '-' } else { c };
        if part(c) && !(c == '-' && kept.ends_with('-')) {
            kept.push(c);
        }
    }
    let start = if letter {
        kept.trim_start_matches(|c: char| !c.is_alphabetic())
    } else {
        kept.trim_start_matches(['-', '_'])
    };
    let cut: String = start.chars().take(MAX_CHARS).collect();
    let proposed = cut.trim_end_matches(['-', '_']);
    let usable = if letter {
        valid_key(proposed)
    } else {
        valid_id(proposed)
    };
    if usable {
        proposed.to_owned()
    } else {
        String::new()
    }
}

/// `id`, or with the first number from 2 that is not used. Never longer than an ID may be.
pub(crate) fn free(id: &str, used: impl Fn(&str) -> bool) -> String {
    let mut free = id.to_owned();
    let mut number = 1;
    while used(&free) {
        number += 1;
        let end = format!("-{number}");
        free = id.chars().take(MAX_CHARS - end.len()).collect();
        free += &end;
    }
    free
}
