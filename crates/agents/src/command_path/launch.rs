//! Resolve the exact executable and PATH of a delegated profile.

/// The shell gives these a meaning outside quotes.
const OUTSIDE_QUOTES: &[char] = &[
    ';', '&', '|', '<', '>', '(', ')', '{', '}', '[', ']', '!', '#', '\n',
];
/// And these also inside them.
const ANYWHERE: &[char] = &['$', '`', '\\'];

#[derive(Default)]
struct Word {
    text: String,
    /// `name=value` with the name and the `=` outside quotes.
    assignment: bool,
}

/// Keep a PATH override when resolving a command behind leading assignments.
pub(crate) struct PlainLaunch {
    pub words: Vec<String>,
    pub path: Option<String>,
    pub prefixed: bool,
}

pub(crate) fn plain_launch(command: &str) -> Option<PlainLaunch> {
    let mut words = split(command)?.into_iter().peekable();
    let prefixed = words
        .peek()
        .is_some_and(|word| word.assignment || word.text == "env");
    let mut path = None;
    let mut remember = |word: Word| {
        if let Some(value) = word.text.strip_prefix("PATH=") {
            path = Some(value.to_owned());
        }
    };
    loop {
        while let Some(word) = words.next_if(|word| word.assignment) {
            remember(word);
        }
        if words.next_if(|word| word.text == "env").is_none() {
            break;
        }
        // `env` reads them as assignments however they were quoted.
        while let Some(word) =
            words.next_if(|word| word.text.contains('=') && !word.text.starts_with('-'))
        {
            remember(word);
        }
        // An option of `env` may take the next word, so the program cannot be told.
        if words.peek().is_some_and(|word| word.text.starts_with('-')) {
            return None;
        }
    }
    let words: Vec<String> = words.map(|word| word.text).collect();
    (!words.is_empty()).then_some(PlainLaunch {
        words,
        path,
        prefixed,
    })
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
        let current = word.get_or_insert_with(Word::default);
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
