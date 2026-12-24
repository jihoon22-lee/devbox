//! What the profile's command takes from the opened folder. `--setting-sources user` does not
//! leave that out. The daemon hands the command to `bash -c` in that folder, so a word the shell
//! would change cannot be known from here, and then the user is asked.

use crate::adapter::Place;
use crate::adapter::checkout::{Seen, seen};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;

pub(super) struct Named {
    pub(super) any: bool,
    /// Those of them to show the user.
    pub(super) there: Vec<PathBuf>,
}

pub(super) fn named(place: &Place<'_>) -> io::Result<Named> {
    let folder = fs::canonicalize(place.folder)?;
    let mut named = Named {
        any: false,
        there: Vec::new(),
    };
    // A quoted word may be a command of its own, as after `sh -c`.
    let mut unread = vec![shell_words(place.command)];
    let mut found = BTreeSet::new();
    let mut moved = false;
    while let Some(words) = unread.pop() {
        // The words after these run somewhere else.
        moved |= words.iter().any(|word| {
            matches!(word.as_str(), "cd" | "pushd" | "-C") || word.starts_with("--chdir")
        });
        found.extend(values(&words));
        for word in &words {
            let attached = word.split_once('=').map_or("", |(_, value)| value);
            if is_object(word) || is_object(attached) {
                continue;
            }
            // Every split takes characters away or gives the word back, so this ends.
            if word.contains(char::is_whitespace) {
                let inner = shell_words(word);
                if inner != [word.as_str()] {
                    unread.push(inner);
                    continue;
                }
            }
            // `$(…)` and `<(…)` are kept whole above; what runs inside them is read too.
            if let Some((_, inside)) = word.split_once('(') {
                unread.push(shell_words(inside));
            }
        }
    }
    for value in found {
        // JSON written out names no file.
        if value.is_empty() || is_object(&value) {
            continue;
        }
        let below = |starts: [&str; 2]| {
            starts
                .into_iter()
                .find_map(|start| value.strip_prefix(start))
                .map(|below| below.trim_start_matches('/'))
        };
        let (start, rest) = if let Some(rest) = below(["$PWD/", "${PWD}/"]) {
            (place.folder, rest)
        } else if let Some(rest) = below(["$HOME/", "${HOME}/"]) {
            (place.home, rest)
        } else if let Some(rest) = value.strip_prefix("~/") {
            (place.home, rest.trim_start_matches('/'))
        } else if value == "~" {
            (place.home, "")
        } else {
            (place.folder, value.as_str())
        };
        // Quoted, the shell leaves `~` and `$` as they are: then it is a name in the folder.
        let literal = place.folder.join(&value);
        if rest != value && Path::new(&value).is_relative() && seen(&literal)? != Seen::Absent {
            named.any = true;
            named.there.push(literal);
        }
        let elsewhere = moved && start == place.folder && Path::new(rest).is_relative();
        if elsewhere || changed_by_the_shell(rest) {
            named.any = true;
            let written = value.trim_start_matches('/');
            named.there.push(place.folder.join(written));
            continue;
        }
        // A value that is absolute by itself replaces `start`.
        let path = start.join(rest);
        // A way with any step inside the folder is one the folder can steer. A relative value
        // always has one.
        let inside = path.ancestors().any(|step| {
            fs::canonicalize(step)
                .unwrap_or_else(|_| step.to_owned())
                .starts_with(&folder)
        });
        if !inside {
            continue;
        }
        named.any = true;
        if seen(&path)? != Seen::Absent {
            named.there.push(path);
        }
    }
    Ok(named)
}

fn is_object(value: &str) -> bool {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(value).is_ok()
}

/// Whether bash may give the tool something else than `value`: a variable, a command, a pattern,
/// a brace list, another tilde or a process substitution.
fn changed_by_the_shell(value: &str) -> bool {
    let braces = value.split_once('{').is_some_and(|(_, inside)| {
        inside.contains('}') && (inside.contains(',') || inside.contains(".."))
    });
    value.contains(['$', '`', '*', '?', '['])
        || braces
        || value.starts_with('~')
        || value.starts_with("<(")
        || value.starts_with(">(")
}

/// The words as bash reads quotes, backslashes, comments and operators. Redirections are left
/// out, as the program does not get them.
fn shell_words(command: &str) -> Vec<String> {
    let mut words = Words::default();
    let mut open = None;
    // Inside `$'…'` a backslash keeps a quote from ending it.
    let mut escapes = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (open, c) {
            (Some(quote), _) if c == quote => open = None,
            (Some('\''), '\\') if escapes => words.push(chars.next()),
            (Some('"'), '\\') => match chars.next() {
                Some('\n') => {}
                Some(next @ ('$' | '`' | '"' | '\\')) => words.push(Some(next)),
                next => {
                    words.push(Some('\\'));
                    words.push(next);
                }
            },
            (Some(_), _) => words.push(Some(c)),
            (None, '\'' | '"') => {
                escapes = c == '\'' && words.ends_with('$');
                open = Some(c);
                words.push(None);
            }
            (None, '\\') => match chars.next() {
                Some('\n') => {}
                next => words.push(next),
            },
            (None, '#') if words.word.is_none() => while chars.next_if(|&c| c != '\n').is_some() {},
            (None, '(') if words.ends_with('$') => words.parentheses(&mut chars),
            (None, '<' | '>') if chars.peek() == Some(&'(') => {
                words.end();
                words.push(Some(c));
                chars.next();
                words.parentheses(&mut chars);
            }
            (None, '<' | '>') => {
                // A number right before it says which stream, and is no word.
                let number = |word: &String| word.bytes().all(|byte| byte.is_ascii_digit());
                if words.word.as_ref().is_some_and(number) {
                    words.word = None;
                }
                words.end();
                while chars.next_if(|&c| "<>&|-".contains(c)).is_some() {}
                words.target = true;
            }
            (None, ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')') => words.end(),
            _ => words.push(Some(c)),
        }
    }
    words.end();
    words.all
}

#[derive(Default)]
struct Words {
    all: Vec<String>,
    word: Option<String>,
    /// The next word is where a redirection goes.
    target: bool,
}

impl Words {
    /// `None` starts a word that may stay empty.
    fn push(&mut self, c: Option<char>) {
        self.word.get_or_insert_default().extend(c);
    }

    fn end(&mut self) {
        if let Some(word) = self.word.take()
            && !std::mem::take(&mut self.target)
        {
            self.all.push(word);
        }
    }

    fn ends_with(&self, c: char) -> bool {
        self.word.as_ref().is_some_and(|word| word.ends_with(c))
    }

    /// Takes `(…)` whole into the word. A quoted or escaped parenthesis does not count: one
    /// taken for the end would put every quote after it out of step.
    fn parentheses(&mut self, chars: &mut Peekable<Chars<'_>>) {
        self.push(Some('('));
        let (mut depth, mut open) = (1, None);
        while depth > 0
            && let Some(c) = chars.next()
        {
            self.push(Some(c));
            match (open, c) {
                (Some(quote), _) if c == quote => open = None,
                (None | Some('"'), '\\') => self.push(chars.next()),
                (Some(_), _) => {}
                (None, '\'' | '"') => open = Some(c),
                (None, '(') => depth += 1,
                (None, ')') => depth -= 1,
                _ => {}
            }
        }
    }
}

/// The values of the options that name files the tool reads with any `--setting-sources`.
fn values(words: &[String]) -> Vec<String> {
    let mut values = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value.to_owned())),
            None => (word.as_str(), None),
        };
        let many = match option {
            "--mcp-config" => true,
            "--settings" | "--plugin-dir" => false,
            _ => continue,
        };
        let following = words[at + 1..]
            .iter()
            .take_while(|next| !many || !next.starts_with('-'))
            .take(match (many, &attached) {
                (true, _) => usize::MAX,
                (false, None) => 1,
                (false, Some(_)) => 0,
            });
        values.extend(following.cloned());
        values.extend(attached);
    }
    values
}
