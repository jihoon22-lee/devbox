//! Follows a quote or a bracket over lines. It does not read YAML: it only says
//! where one surely ends.

/// What is still open at the end of a line.
pub(super) struct Open {
    quote: Option<char>,
    depth: usize,
    /// Where YAML may start a node: only there a quote opens.
    node_start: bool,
    /// The last token was a closing quote or bracket.
    closed: bool,
    /// Something this cannot follow: it never says closed again.
    lost: bool,
}

impl Open {
    pub(super) fn new() -> Self {
        Open {
            quote: None,
            depth: 0,
            node_start: true,
            closed: false,
            lost: false,
        }
    }

    pub(super) fn in_quote(&self) -> bool {
        self.quote.is_some()
    }

    /// Reads on through one line. `Some` is how far it took to close everything.
    pub(super) fn feed(&mut self, line: &str) -> Option<usize> {
        if self.lost {
            return None;
        }
        let mut previous = ' ';
        let mut chars = line.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let next = chars.peek().map(|&(_, next)| next);
            if let Some(quote) = self.quote {
                // `\x` in double quotes and `''` in single ones close nothing.
                if (c == '\\' && quote == '"') || (c == '\'' && quote == c && next == Some(c)) {
                    chars.next();
                } else if c == quote {
                    self.quote = None;
                    self.node_start = false;
                    self.closed = true;
                    if self.depth == 0 {
                        return Some(at + 1);
                    }
                }
                previous = c;
                continue;
            }
            let spaced = matches!(next, None | Some(' ' | '\t'));
            match c {
                // PyYAML starts a comment wherever a token may start.
                '#' if self.node_start || self.closed || matches!(previous, ' ' | '\t') => {
                    // The comment ended any plain text: a `:` below marks a value.
                    self.closed = true;
                    break;
                }
                ' ' | '\t' => {}
                '"' | '\'' if self.node_start => self.quote = Some(c),
                '[' | '{' => {
                    self.depth += 1;
                    self.node_start = true;
                    self.closed = false;
                }
                ']' | '}' => {
                    self.depth = self.depth.saturating_sub(1);
                    self.node_start = false;
                    self.closed = true;
                    if self.depth == 0 {
                        return Some(at + 1);
                    }
                }
                ',' => {
                    self.node_start = true;
                    self.closed = false;
                }
                ':' if self.node_start
                    || self.closed
                    || spaced
                    || matches!(next, Some(',' | '[' | ']' | '{' | '}')) =>
                {
                    self.node_start = true;
                    self.closed = false;
                }
                '?' if self.node_start && spaced => {}
                // Elsewhere PyYAML refuses a `?`, so it can hide nothing.
                '?' if self.node_start => {
                    self.lost = true;
                    return None;
                }
                // An anchor, an alias or a tag: the node follows it.
                '&' | '*' | '!' if self.node_start => {
                    if next == Some('<') {
                        self.lost = true;
                        return None;
                    }
                    // A `:` ends an anchor or an alias name; a tag may hold one.
                    let ends = if c == '!' { " \t,[]{}" } else { " \t,[]{}:" };
                    while chars.next_if(|&(_, c)| !ends.contains(c)).is_some() {}
                }
                _ => {
                    self.node_start = false;
                    self.closed = false;
                }
            }
            previous = c;
        }
        None
    }
}

/// The quote or bracket that a line opens and does not close. It follows the
/// places where YAML starts a node: after indent, `- `, `? `, an anchor, a tag,
/// an alias and a colon.
pub(super) fn leaves_open(line: &str) -> Option<Open> {
    unfinished(line, false)
}

/// Nested values must end on this line. In particular a closed flow key
/// followed by a colon can introduce another, still open, node.
pub(super) fn complete_item(line: &str) -> bool {
    unfinished(line, true).is_none()
}

fn unfinished(line: &str, nested: bool) -> Option<Open> {
    let mut rest = line;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        match rest.chars().next()? {
            '#' => return None,
            first @ ('"' | '\'' | '[' | '{') => {
                let mut open = Open::new();
                let Some(length) = open.feed(rest) else {
                    return Some(open);
                };
                let suffix = &rest[length..];
                let after = suffix.trim_start_matches([' ', '\t']);
                if nested {
                    let comment = after.len() < suffix.len() && after.starts_with('#');
                    return (!after.is_empty() && !comment).then_some(open);
                }
                if matches!(first, '[' | '{') {
                    return None;
                }
                // A quoted name: its value comes after the colon.
                rest = after.strip_prefix(':')?;
            }
            '&' | '!' | '*' => rest = &rest[rest.find([' ', '\t'])?..],
            '-' | '?' | ':' if rest[1..].starts_with([' ', '\t']) => rest = &rest[1..],
            _ => rest = &rest[value_colon(rest)? + 1..],
        }
    }
}

/// The first colon before a comment that a space or a tab follows.
fn value_colon(plain: &str) -> Option<usize> {
    let mut previous = ' ';
    let mut chars = plain.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '#' && matches!(previous, ' ' | '\t') {
            return None;
        }
        if c == ':' && matches!(chars.peek(), Some((_, ' ' | '\t'))) {
            return Some(at);
        }
        previous = c;
    }
    None
}
