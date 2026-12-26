//! The text of one block of a form, put together as a browser shows it, and what ends a block.

/// What is left out with all that is in it.
pub(super) const DROPPED: [&str; 9] = [
    "script", "style", "button", "datalist", "template", "title", "noscript", "iframe", "object",
];
/// Elements that end a block of text where they start and where they end.
pub(super) const BLOCKS: [&str; 34] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "booldeck",
    "caption",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "legend",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "section",
    "summary",
    "table",
    "ul",
];
pub(super) const CELLS: [&str; 6] = ["tbody", "thead", "tfoot", "tr", "td", "th"];

/// The text of one block as it is put together.
#[derive(Default)]
pub(super) struct Block {
    pub(super) text: String,
    pub(super) space: bool,
    pub(super) words: bool,
    pub(super) bullet: bool,
    /// Where the links that are open go.
    pub(super) links: Vec<String>,
}

impl Block {
    /// Runs of white space are one space.
    pub(super) fn push(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                self.space = true;
                continue;
            }
            if std::mem::take(&mut self.bullet) {
                self.text += "- ";
                self.space = false;
            }
            if std::mem::take(&mut self.space)
                && !self.text.is_empty()
                && !self.text.ends_with(['\n', ' '])
            {
                self.text.push(' ');
            }
            self.text.push(c);
        }
    }

    pub(super) fn keep(&mut self, text: &str) {
        self.text += text;
        self.space = false;
    }

    pub(super) fn link_ends(&mut self) {
        if let Some(to) = self.links.pop().filter(|to| !to.is_empty()) {
            self.space = true;
            self.push("(");
            self.keep(&to);
            self.keep(")");
        }
    }

    pub(super) fn take(&mut self) -> Option<(String, bool)> {
        while !self.links.is_empty() {
            self.link_ends();
        }
        let block = std::mem::take(self);
        // Not the spaces at the start: they are the indentation of a `pre`.
        let text = block
            .text
            .trim_start_matches('\n')
            .trim_end_matches([' ', '\n']);
        (!text.is_empty()).then(|| (text.to_owned(), block.words))
    }
}
