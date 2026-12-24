//! A profile's command read as words, when the shell would not change what they mean, and where
//! words appended to it go.

/// The shell gives these a meaning outside quotes.
const OUTSIDE_QUOTES: &[char] = &[
    ';', '&', '|', '<', '>', '(', ')', '{', '}', '[', ']', '!', '#', '\n',
];
/// And these also inside them.
const ANYWHERE: &[char] = &['$', '`', '\\'];

struct Word {
    text: String,
    /// `name=value` with the name and the `=` outside quotes.
    assignment: bool,
}

/// The words from the program on: past leading assignments and an `env` without options, with
/// the quotes taken off. `None` when the shell would make something else of the command, or no
/// program is named.
pub(crate) fn plain_words(command: &str) -> Option<Vec<String>> {
    let mut words = split(command)?.into_iter().peekable();
    loop {
        while words.next_if(|word| word.assignment).is_some() {}
        if words.next_if(|word| word.text == "env").is_none() {
            break;
        }
        // `env` reads them as assignments however they were quoted.
        while words
            .next_if(|word| word.text.contains('=') && !word.text.starts_with('-'))
            .is_some()
        {}
        // An option of `env` may take the next word, so the program cannot be told.
        if words.peek().is_some_and(|word| word.text.starts_with('-')) {
            return None;
        }
    }
    let words: Vec<String> = words.map(|word| word.text).collect();
    (!words.is_empty()).then_some(words)
}

fn split(command: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote = None;
    // Whether the current word had a quote before this character.
    let mut quoted = false;
    for c in command.chars() {
        if ANYWHERE.contains(&c) {
            return None;
        }
        if quote.is_none() {
            if c == ' ' || c == '\t' {
                words.extend(word.take());
                quoted = false;
                continue;
            }
            if OUTSIDE_QUOTES.contains(&c) {
                return None;
            }
        }
        let current = word.get_or_insert_with(|| Word {
            text: String::new(),
            assignment: false,
        });
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => current.text.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                quoted = true;
            }
            None => {
                if c == '=' && !quoted && is_name(&current.text) {
                    current.assignment = true;
                }
                current.text.push(c);
            }
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// Whether words appended to `command` go to `program`, the file name of a tool. Behind an operator
/// of the shell they do only when what follows it starts that program, and behind a comment never.
/// Also true when that cannot be told.
pub(crate) fn end_reaches(command: &str, program: &str) -> bool {
    let Some(words) = after_operator(command) else {
        return true;
    };
    let before =
        |word: &Word| word.assignment || ["command", "env", "exec"].contains(&word.text.as_str());
    let starts = words.iter().find(|word| !before(word));
    starts.is_some_and(|word| word.text.rsplit('/').next() == Some(program))
}

/// The words after the last operator, as they are written but without quotes: none when a comment
/// ends the command. `None` when there is no operator, or it cannot be told what is one.
fn after_operator(command: &str) -> Option<Vec<Word>> {
    let mut chars = command.chars().peekable();
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut found = false;
    // The character before this one, unless it was quoted.
    let mut last = None;
    while let Some(c) = chars.next() {
        let before = last.replace(c);
        let redirects = match c {
            '&' => matches!(before, Some('<' | '>')) || chars.peek() == Some(&'>'),
            '|' => before == Some('>'),
            _ => false,
        };
        match c {
            ' ' | '\t' => {
                words.extend(word.take());
                continue;
            }
            '\n' | ';' | '&' | '|' if !redirects => {
                (found, word) = (true, None);
                words.clear();
                continue;
            }
            '#' if word.is_none() => {
                found = true;
                words.clear();
                if !chars.any(|c| c == '\n') {
                    return Some(words);
                }
                continue;
            }
            // Other commands inside this one.
            '(' | ')' | '`' => return None,
            '\\' if chars.next_if_eq(&'\n').is_some() => continue,
            _ => {}
        }
        let current = word.get_or_insert_with(|| Word {
            text: String::new(),
            assignment: false,
        });
        let close = match c {
            // `$'…'` ends elsewhere.
            '\'' if before == Some('$') => return None,
            '\'' | '"' => Some(c),
            '{' if before == Some('$') => Some('}'),
            _ => None,
        };
        if let Some(close) = close {
            loop {
                match chars.next()? {
                    end if end == close => break,
                    '`' if close != '\'' => return None,
                    '$' if close != '\'' && chars.peek() == Some(&'(') => return None,
                    '\\' if close != '\'' => current.text.push(chars.next()?),
                    inside => current.text.push(inside),
                }
            }
        } else if c == '\\' {
            current.text.push(chars.next()?);
            last = None;
        } else {
            current.assignment |= c == '=' && is_name(&current.text);
            current.text.push(c);
        }
    }
    words.extend(word);
    found.then_some(words)
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
