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
    pub envs: Vec<(String, Option<String>)>,
}

pub(crate) fn plain_launch(command: &str, home: Option<&std::path::Path>) -> Option<PlainLaunch> {
    let mut words = split(command, home)?.into_iter().peekable();
    let mut envs = Vec::new();
    let mut path = None;
    loop {
        // The shell needs an unquoted assignment. env takes any word with an equals sign.
        while let Some(word) = words.next_if(|word| {
            word.assignment
                || (!envs.is_empty() && word.text.contains('=') && !word.text.starts_with('-'))
        }) {
            if let Some(value) = word.text.strip_prefix("PATH=") {
                path = Some(value.to_owned());
            }
        }
        if !envs.is_empty() && words.peek().is_some_and(|word| word.text.starts_with('-')) {
            return None;
        }
        let Some(env) = words.next_if(|word| word.text.rsplit('/').next() == Some("env")) else {
            break;
        };
        envs.push((env.text, path.clone()));
    }
    let words: Vec<String> = words.map(|word| word.text).collect();
    (!words.is_empty()).then_some(PlainLaunch { words, path, envs })
}

fn split(command: &str, home: Option<&std::path::Path>) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote = None;
    // Whether the current word had a quote before this character.
    let mut quoted = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        // Only a literal, unquoted home prefix at the start of a word expands here.
        if word.is_none()
            && let Some(home) = home
        {
            let rest = chars.as_str();
            let below = match c {
                '~' => Some(rest),
                '$' => rest
                    .strip_prefix("HOME")
                    .or_else(|| rest.strip_prefix("{HOME}")),
                _ => None,
            };
            if let Some(below) = below.filter(|text| text.starts_with('/')) {
                let home = home.to_str()?;
                if c == '$' && home.contains([' ', '\t', '\n', '*', '?', '[']) {
                    return None;
                }
                word = Some(Word {
                    text: home.to_owned(),
                    assignment: false,
                });
                chars = below.chars();
                continue;
            }
        }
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
