//! The literal words of a conversation profile. Admission, the probe and the folder question
//! must agree on which program is run and which words it receives.

#[derive(Default)]
struct Word {
    text: String,
    assignment: bool,
    end: usize,
    home: bool,
    variable: bool,
}

fn name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Only one simple command. No operators, substitutions, globs or splitting. A quoted variable
/// after a fixed path prefix can change the path, but cannot introduce another option.
fn split(command: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut chars = command.char_indices().peekable();
    let mut current: Option<Word> = None;
    let mut quote = None;
    let mut quoted = false;
    while let Some((at, c)) = chars.next() {
        if quote.is_none() && matches!(c, ' ' | '\t') {
            if let Some(mut word) = current.take() {
                word.end = at;
                words.push(word);
            }
            quoted = false;
            continue;
        }
        if quote != Some('\'') && c == '\\' && chars.next_if(|(_, c)| *c == '\n').is_some() {
            continue;
        }
        let first = current.is_none();
        let word = current.get_or_insert_with(Word::default);
        match c {
            _ if quote == Some(c) => quote = None,
            _ if quote == Some('\'') => word.text.push(c),
            '\\' => {
                let (_, next) = chars.next()?;
                if quote == Some('"') && !"\"$`\\\n".contains(next) {
                    word.text.push('\\');
                }
                quoted = true;
                word.text.push(next);
            }
            '$' if quote == Some('"')
                && (word.text.contains('/') && !word.text.starts_with('-')
                    || word.text.starts_with("--add-dir=")
                    || word.text.starts_with("--settings=")) =>
            {
                let mut var = String::new();
                while let Some((_, c)) =
                    chars.next_if(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
                {
                    var.push(c);
                }
                if !name(&var) {
                    return None;
                }
                word.variable = true;
                word.text.push('$');
                word.text.push_str(&var);
            }
            '$' | '`' => return None,
            _ if quote.is_some() => word.text.push(c),
            '\'' | '"' => {
                quote = Some(c);
                quoted = true;
            }
            '#' if first => return None,
            '~' if first => {
                if chars.peek()?.1 != '/' {
                    return None;
                }
                word.home = true;
                word.text.push(c);
            }
            _ if ";&|<>(){}[]!*?\n".contains(c) => return None,
            _ => {
                if c == '=' && !quoted && name(&word.text) {
                    word.assignment = true;
                }
                word.text.push(c);
            }
        }
    }
    if let Some(mut word) = current {
        word.end = command.len();
        words.push(word);
    }
    quote.is_none().then_some(words)
}

pub struct Invocation<'a> {
    /// The original command through its program, with quoting and assignments intact.
    pub prefix: &'a str,
    pub words: Vec<String>,
    pub unresolved: bool,
}

/// Read past leading assignments and optionless env. A wrapper with options may choose another
/// folder or even a different program.
pub fn invocation<'a>(command: &'a str, home: Option<&std::path::Path>) -> Option<Invocation<'a>> {
    let mut words = split(command)?.into_iter().peekable();
    while words
        .next_if(|word| word.assignment && !word.variable)
        .is_some()
    {}
    while words
        .next_if(|word| matches!(word.text.as_str(), "env" | "/usr/bin/env" | "/bin/env"))
        .is_some()
    {
        while words
            .next_if(|word| {
                !word.variable && !word.text.starts_with('-') && word.text.contains('=')
            })
            .is_some()
        {}
        if words.peek()?.text.starts_with('-') {
            return None;
        }
    }
    let program = words.peek()?;
    if program.variable || program.text.is_empty() {
        return None;
    }
    let prefix = &command[..program.end];
    let mut unresolved = false;
    let mut result = Vec::new();
    for word in words {
        unresolved |= word.variable;
        result.push(match (home, word.home) {
            (Some(home), true) => home
                .join(word.text[2..].trim_start_matches('/'))
                .to_str()?
                .to_owned(),
            _ => word.text,
        });
    }
    Some(Invocation {
        prefix,
        words: result,
        unresolved,
    })
}
