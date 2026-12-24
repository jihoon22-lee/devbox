//! A profile's command read as words, when the shell would not change what they mean.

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

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
