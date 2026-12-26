//! The literal words of a conversation profile. Admission, the probe and the folder question
//! must agree on which program is run and which words it receives.

use std::iter::Peekable;
use std::path::Path;
use std::str::CharIndices;

#[derive(Default)]
struct Word {
    text: String,
    assignment: bool,
    end: usize,
    variable: bool,
    /// Offsets of real shell expansions. Quoted or escaped lookalikes do not count.
    homes: Vec<usize>,
    paths: Vec<usize>,
}

fn name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Word {
    fn path_start(&self) -> bool {
        match self.text.strip_prefix("PATH=") {
            Some(path) => path.is_empty() || path.ends_with(':'),
            None => self.text.is_empty() || self.text.ends_with('='),
        }
    }

    fn home(&mut self) {
        self.homes.push(self.text.len());
        self.text.push('~');
    }

    fn expansion(&mut self, chars: &mut Peekable<CharIndices<'_>>, quoted: bool) -> Option<()> {
        let braced = chars.next_if(|(_, c)| *c == '{').is_some();
        let mut var = String::new();
        while let Some((_, c)) = chars.next_if(|(_, c)| c.is_ascii_alphanumeric() || *c == '_') {
            var.push(c);
        }
        if !name(&var) || braced && chars.next()?.1 != '}' {
            return None;
        }
        match var.as_str() {
            "HOME" if self.path_start() => self.home(),
            "PATH" if self.text.starts_with("PATH=") && self.path_start() => {
                self.paths.push(self.text.len());
                self.text.push_str("$PATH");
            }
            // This cannot introduce a new option. Its path still needs one-time consent.
            _ if quoted
                && (self.text.contains('/') && !self.text.starts_with('-')
                    || self.text.starts_with("--add-dir=")
                    || self.text.starts_with("--settings=")) =>
            {
                self.variable = true;
                self.text.push('$');
                self.text.push_str(&var);
            }
            _ => return None,
        }
        Some(())
    }

    fn check_assignment(&self) -> Option<()> {
        if self.variable || self.text.starts_with("PATH+=") {
            return None;
        }
        // Bash expands later assignments using an earlier HOME. A relative or multi-entry
        // value would turn an apparently absolute PATH into a folder-dependent lookup.
        if let Some(home) = self.text.strip_prefix("HOME=") {
            let under_home =
                self.homes.contains(&"HOME=".len()) && (home == "~" || home.starts_with("~/"));
            if home.contains(':') || !(home.starts_with('/') || under_home) {
                return None;
            }
        }
        if let Some(path) = self.text.strip_prefix("PATH=") {
            let mut at = "PATH=".len();
            for entry in path.split(':') {
                let absolute = entry.starts_with('/')
                    || self.homes.contains(&at) && (entry == "~" || entry.starts_with("~/"))
                    || self.paths.contains(&at) && entry == "$PATH";
                if !absolute {
                    return None;
                }
                at += entry.len() + 1;
            }
        }
        Some(())
    }

    fn program(&self) -> Option<&str> {
        let text = self.text.as_str();
        let under_home = self.homes.contains(&0) && text.starts_with("~/");
        let relative = text.contains('/') && !text.starts_with('/') && !under_home;
        if self.variable
            || relative
            || text.starts_with('-')
            || text.is_empty()
            || text.contains('=')
        {
            return None;
        }
        text.rsplit('/').next().filter(|name| !name.is_empty())
    }

    fn expanded(mut self, home: Option<&Path>) -> Option<String> {
        if let Some(home) = home {
            for at in self.homes.into_iter().rev() {
                self.text.replace_range(at..at + 1, home.to_str()?);
            }
        }
        Some(self.text)
    }
}

/// Only one simple command. No operators, substitutions, globs or splitting.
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
            '$' => word.expansion(&mut chars, quote == Some('"'))?,
            '`' => return None,
            _ if quote.is_some() => word.text.push(c),
            '\'' | '"' => {
                quote = Some(c);
                quoted = true;
            }
            '#' if first => return None,
            '~' if first || word.assignment && word.path_start() => {
                if chars.peek().is_some_and(|(_, c)| !"/: \t".contains(*c)) {
                    return None;
                }
                word.home();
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

/// A registered command is an argv, so do not consume prefixes or expand arguments.
pub fn registered_words(command: &str) -> Option<Vec<String>> {
    if command.contains(['\r', '\n']) {
        return None;
    }
    let words = split(command)?;
    if words.first()?.assignment {
        return None;
    }
    words
        .into_iter()
        .enumerate()
        .map(|(at, word)| {
            if word.variable
                || !word.paths.is_empty()
                || !word.homes.is_empty() && (at != 0 || !word.text.starts_with("~/"))
            {
                return None;
            }
            Some(word.text)
        })
        .collect()
}

pub struct Invocation<'a> {
    /// The original command through its program, with quoting and assignments intact.
    pub prefix: &'a str,
    /// Literal assignments in order, including assignments passed to env.
    pub assignments: Vec<(String, String)>,
    /// The prefix contains more than assignments (possibly passed through env).
    pub wrapped: bool,
    pub words: Vec<String>,
    pub unresolved: bool,
}

impl Invocation<'_> {
    /// Drop selected assignments without changing quoting, wrappers or expansions.
    pub fn probe_prefix(&self, names: &[&str], private_home: bool) -> Option<String> {
        let mut line = String::new();
        let mut start = 0;
        for word in split(self.prefix)? {
            let raw = &self.prefix[start..word.end];
            start = word.end;
            if word.end != self.prefix.len()
                && word
                    .text
                    .split_once('=')
                    .is_some_and(|(key, _)| names.contains(&key))
            {
                continue;
            }
            // Set HOME only for the program. The shell must still expand
            // e.g. ~/bin/omp and PATH against the original home.
            if private_home && word.end == self.prefix.len() {
                line.push_str(" /usr/bin/env HOME=\"$PWD\" ");
            }
            line.push_str(raw);
        }
        Some(line)
    }
}

/// Read past shell assignments, optionless env, exec, and nice with an optional adjustment.
pub fn invocation<'a>(command: &'a str, home: Option<&Path>) -> Option<Invocation<'a>> {
    let mut words = split(command)?.into_iter().peekable();
    let mut assignments = Vec::new();
    let mut assigned_home = home.map(Path::to_owned);
    let mut wrapped = false;
    while let Some(word) = words.next_if(|word| word.assignment) {
        word.check_assignment()?;
        let expanded = word.expanded(assigned_home.as_deref())?;
        let (key, value) = expanded.split_once('=')?;
        if key == "HOME" && home.is_some() {
            assigned_home = Some(value.into());
        }
        assignments.push((key.to_owned(), value.to_owned()));
    }
    loop {
        match words.peek()?.program()? {
            "env" => {
                words.next();
                let before = assignments.len();
                while let Some(word) =
                    words.next_if(|word| !word.text.starts_with('-') && word.text.contains('='))
                {
                    word.check_assignment()?;
                    // Arguments to env are expanded before any assignments take effect.
                    let expanded = word.expanded(home)?;
                    let (key, value) = expanded.split_once('=')?;
                    assignments.push((key.to_owned(), value.to_owned()));
                }
                wrapped |= assignments.len() == before;
            }
            "exec" | "command" => {
                wrapped = true;
                words.next();
            }
            "nice" => {
                wrapped = true;
                words.next();
                if words.next_if(|word| word.text == "-n").is_some() {
                    words.next()?.text.parse::<i32>().ok()?;
                }
            }
            _ => break,
        }
    }
    let end = words.peek()?.end;
    let mut unresolved = false;
    let mut result = Vec::new();
    for word in words {
        unresolved |= word.variable;
        result.push(word.expanded(home)?);
    }
    Some(Invocation {
        prefix: &command[..end],
        assignments,
        wrapped,
        words: result,
        unresolved,
    })
}
