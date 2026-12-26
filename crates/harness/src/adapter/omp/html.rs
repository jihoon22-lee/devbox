//! The words and the controls of a form of omp. Only the tokenizer of HTML runs: nothing is built,
//! loaded or followed.

mod block;

use block::{BLOCKS, Block, CELLS, DROPPED};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// One block of text.
#[derive(Debug, Default)]
pub(super) struct Chunk {
    pub text: String,
    /// The row of a table it is a cell of.
    pub row: Option<u32>,
    /// It is more than pictures.
    pub words: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Radio,
    Checkbox,
    Select,
    Number,
    Date,
    Password,
    Text,
    Area,
}

/// An `option` of a `select`.
#[derive(Debug, Default)]
pub(super) struct Choice {
    pub value: Option<String>,
    pub text: String,
    pub group: Option<String>,
    pub selected: bool,
    pub disabled: bool,
}

#[derive(Debug)]
pub(super) struct Control {
    pub kind: Kind,
    pub name: String,
    /// The `value`, or the text of a `textarea`.
    pub value: Option<String>,
    pub checked: bool,
    pub disabled: bool,
    pub multiple: bool,
    /// Its own `label`.
    pub label: Option<String>,
    pub placeholder: String,
    pub range: Option<(String, String)>,
    pub options: Vec<Choice>,
}

/// A `card` of a `booldeck`.
#[derive(Debug, Default)]
pub(super) struct Deck {
    pub name: String,
    pub yes: Option<String>,
    pub no: Option<String>,
    pub parts: Vec<Chunk>,
    /// The `alt` of its first picture.
    pub alt: Option<String>,
}

#[derive(Debug)]
pub(super) enum Piece {
    Text(Chunk),
    Control(Box<Control>),
    /// The legend of the field set that starts here.
    Legend(String),
    /// The end of a field set that had a legend.
    SetEnd,
    Card(Box<Deck>),
    /// An element that is left out was never closed, and took the rest of the form with it.
    Unclosed,
}

struct Label {
    target: Option<String>,
    /// The first control in it, by its place among the pieces.
    inner: Option<usize>,
    block: Block,
}

/// A piece, and a label until its control is known.
enum Read {
    Piece(Piece),
    Label {
        text: String,
        target: Option<String>,
        inner: Option<usize>,
        row: Option<u32>,
    },
}

#[derive(Default)]
struct Reader {
    out: Vec<Read>,
    /// The place of the control with an `id`.
    ids: HashMap<String, usize>,
    block: Block,
    label: Option<Label>,
    legend: Option<Block>,
    /// Whether each open field set has a legend.
    sets: Vec<bool>,
    /// The `yes` and `no` of the open deck.
    deck: Option<(Option<String>, Option<String>)>,
    card: Option<Deck>,
    /// The place of the open `select` or `textarea`.
    select: Option<usize>,
    group: Option<String>,
    area: Option<usize>,
    dropped: Option<(String, u32)>,
    pre: u32,
    rows: u32,
    row: Option<u32>,
    form: bool,
    done: bool,
}

fn attr(tag: &Tag, name: &str) -> Option<String> {
    let found = tag.attrs.iter().find(|a| &*a.name.local == name);
    found.map(|a| a.value.to_string())
}

impl Reader {
    fn current(&mut self) -> &mut Block {
        match (&mut self.legend, &mut self.label) {
            (Some(legend), _) => legend,
            (None, Some(label)) => &mut label.block,
            (None, None) => &mut self.block,
        }
    }

    /// Ends the block of text, where one may end: in a label or a legend it is only a space.
    fn split(&mut self) {
        if self.legend.is_some() || self.label.is_some() {
            self.current().space = true;
            return;
        }
        self.flush();
    }

    fn flush(&mut self) {
        let Some((text, words)) = self.block.take() else {
            return;
        };
        let chunk = Chunk {
            text,
            row: self.row,
            words,
        };
        match &mut self.card {
            Some(card) => card.parts.push(chunk),
            None => self.out.push(Read::Piece(Piece::Text(chunk))),
        }
    }

    fn close_label(&mut self) {
        let Some(mut label) = self.label.take() else {
            return;
        };
        let Some((text, _)) = label.block.take() else {
            return;
        };
        self.out.push(Read::Label {
            text,
            target: label.target,
            inner: label.inner,
            row: self.row,
        });
    }

    fn close_legend(&mut self) {
        let Some((text, _)) = self.legend.take().and_then(|mut block| block.take()) else {
            return;
        };
        if let Some(set @ false) = self.sets.last_mut() {
            *set = true;
            self.out.push(Read::Piece(Piece::Legend(text)));
        } else {
            self.block.push(&text);
            self.block.words = true;
            self.flush();
        }
    }

    fn end_set(&mut self) {
        if self.sets.pop() == Some(true) {
            self.out.push(Read::Piece(Piece::SetEnd));
        }
    }

    fn close_card(&mut self) {
        self.flush();
        if let Some(card) = self.card.take() {
            self.out.push(Read::Piece(Piece::Card(Box::new(card))));
        }
    }

    fn close_all(&mut self) {
        self.close_legend();
        self.close_label();
        self.close_card();
        self.flush();
    }

    fn control(&mut self, tag: &Tag, kind: Kind) {
        if self.card.is_some() {
            return;
        }
        let name = attr(tag, "name").unwrap_or_default();
        if name.is_empty() {
            return;
        }
        self.close_legend();
        // As a browser does: a control ends an open `select`.
        self.select = None;
        self.group = None;
        if self.label.is_none() {
            self.flush();
        }
        let at = self.out.len();
        if let Some(id) = attr(tag, "id") {
            self.ids.entry(id).or_insert(at);
        }
        if let Some(label) = &mut self.label {
            label.inner.get_or_insert(at);
            label.block.space = true;
        }
        let range = attr(tag, "min").zip(attr(tag, "max"));
        let control = Control {
            kind,
            name,
            value: attr(tag, "value"),
            checked: attr(tag, "checked").is_some(),
            disabled: attr(tag, "disabled").is_some(),
            multiple: attr(tag, "multiple").is_some(),
            label: None,
            placeholder: attr(tag, "placeholder").unwrap_or_default(),
            range,
            options: Vec::new(),
        };
        self.out
            .push(Read::Piece(Piece::Control(Box::new(control))));
        match kind {
            Kind::Select => self.select = Some(at),
            Kind::Area => self.area = Some(at),
            _ => {}
        }
    }

    fn controlled(&mut self, at: usize) -> Option<&mut Control> {
        match self.out.get_mut(at) {
            Some(Read::Piece(Piece::Control(control))) => Some(control),
            _ => None,
        }
    }

    fn option(&mut self) -> Option<&mut Choice> {
        let at = self.select?;
        self.controlled(at)?.options.last_mut()
    }

    fn image(&mut self, tag: &Tag) {
        let alt = attr(tag, "alt").filter(|alt| !alt.trim().is_empty());
        if let (Some(card), Some(alt)) = (&mut self.card, &alt) {
            card.alt.get_or_insert_with(|| alt.clone());
        }
        let source = attr(tag, "src").unwrap_or_default();
        let shown = alt.or_else(|| {
            let data = source
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("data:");
            (!data && !source.is_empty()).then_some(source)
        });
        let mark = shown.map_or_else(|| "[그림]".to_owned(), |shown| format!("[그림: {shown}]"));
        self.current().push(&mark);
    }

    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name: &str = &tag.name;
        let raw = match name {
            "textarea" | "title" => Some(RawKind::Rcdata),
            "style" | "iframe" | "noscript" => Some(RawKind::Rawtext),
            "script" => Some(RawKind::ScriptData),
            _ => None,
        };
        self.open(tag, name);
        raw.map_or(TokenSinkResult::Continue, TokenSinkResult::RawData)
    }

    fn open(&mut self, tag: &Tag, name: &str) {
        if self.done {
            return;
        }
        if let Some((dropped, depth)) = &mut self.dropped {
            *depth += u32::from(dropped.as_str() == name);
            return;
        }
        if DROPPED.contains(&name) {
            self.dropped = Some((name.to_owned(), 1));
            return;
        }
        if BLOCKS.contains(&name) || CELLS.contains(&name) || name == "pre" {
            self.split();
        }
        match name {
            // Only the first form counts: what was before it is forgotten.
            "form" if !self.form => {
                *self = Reader {
                    form: true,
                    ..Reader::default()
                };
            }
            "br" => {
                let in_label = self.label.is_some() || self.legend.is_some();
                let block = self.current();
                if in_label {
                    block.space = true;
                } else {
                    block.keep("\n");
                }
            }
            "pre" => self.pre += 1,
            "li" => self.current().bullet = true,
            "a" => {
                let to = attr(tag, "href").unwrap_or_default();
                self.current().links.push(to);
            }
            "img" => self.image(tag),
            "tr" => {
                self.rows += 1;
                self.row = Some(self.rows);
            }
            "label" => {
                self.close_label();
                self.flush();
                // Inside a card a label is only text.
                if self.card.is_none() {
                    self.label = Some(Label {
                        target: attr(tag, "for"),
                        inner: None,
                        block: Block::default(),
                    });
                }
            }
            "fieldset" => self.sets.push(false),
            "legend" if !self.sets.is_empty() && self.card.is_none() => {
                self.legend = Some(Block::default());
            }
            "booldeck" => self.deck = Some((attr(tag, "yes"), attr(tag, "no"))),
            "card" => {
                if let Some((yes, no)) = self.deck.clone() {
                    self.close_card();
                    self.close_label();
                    self.flush();
                    self.card = Some(Deck {
                        name: attr(tag, "name").unwrap_or_default(),
                        yes: attr(tag, "yes").or(yes),
                        no: attr(tag, "no").or(no),
                        ..Deck::default()
                    });
                }
            }
            "input" => {
                let kind = attr(tag, "type").unwrap_or_default();
                let kind = match kind.to_ascii_lowercase().as_str() {
                    "radio" => Kind::Radio,
                    "checkbox" => Kind::Checkbox,
                    "number" | "range" => Kind::Number,
                    "date" => Kind::Date,
                    "password" => Kind::Password,
                    "hidden" | "file" | "image" | "reset" | "submit" | "button" => return,
                    _ => Kind::Text,
                };
                self.control(tag, kind);
            }
            "textarea" => self.control(tag, Kind::Area),
            "select" => self.control(tag, Kind::Select),
            "optgroup" => self.group = attr(tag, "label"),
            "option" => {
                let group = self.group.clone();
                let choice = Choice {
                    value: attr(tag, "value"),
                    group,
                    selected: attr(tag, "selected").is_some(),
                    disabled: attr(tag, "disabled").is_some(),
                    ..Choice::default()
                };
                if let Some(at) = self.select
                    && let Some(control) = self.controlled(at)
                {
                    control.options.push(choice);
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        if self.done {
            return;
        }
        if let Some((dropped, depth)) = &mut self.dropped {
            *depth -= u32::from(dropped.as_str() == name);
            if *depth == 0 {
                self.dropped = None;
            }
            return;
        }
        match name {
            "form" if self.form => {
                self.close_all();
                self.done = true;
            }
            "a" => self.current().link_ends(),
            "label" => self.close_label(),
            "legend" => self.close_legend(),
            "textarea" => self.area = None,
            "select" => {
                self.select = None;
                self.group = None;
            }
            "optgroup" => self.group = None,
            "card" => self.close_card(),
            "booldeck" => {
                self.close_card();
                self.deck = None;
            }
            _ => {}
        }
        if BLOCKS.contains(&name) || CELLS.contains(&name) || name == "pre" {
            self.split();
        }
        match name {
            "pre" => self.pre = self.pre.saturating_sub(1),
            "tr" | "table" => self.row = None,
            "fieldset" => self.end_set(),
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        if self.done || self.dropped.is_some() {
            return;
        }
        if let Some(at) = self.area {
            if let Some(control) = self.controlled(at) {
                control.value.get_or_insert_default().push_str(text);
            }
        } else if self.select.is_some() {
            if let Some(choice) = self.option() {
                choice.text += text;
            }
        } else if self.pre > 0 {
            let block = self.current();
            // The line break right after the tag is not part of it.
            let text = match block.text.is_empty() {
                true => text.strip_prefix('\n').unwrap_or(text),
                false => text,
            };
            block.words |= !text.trim().is_empty();
            block.keep(text);
        } else {
            let block = self.current();
            block.words |= !text.trim().is_empty();
            block.push(text);
        }
    }

    /// The pieces, each label given to its control: the one of its `for`, else the first in it.
    fn pieces(mut self) -> Vec<Piece> {
        self.close_all();
        let mut labels = Vec::new();
        let mut pieces: Vec<Option<Read>> = self.out.into_iter().map(Some).collect();
        for (at, read) in pieces.iter().enumerate() {
            if let Some(Read::Label { target, inner, .. }) = read {
                let of = match target {
                    Some(id) => self.ids.get(id).copied(),
                    None => *inner,
                };
                labels.push((at, of));
            }
        }
        for (at, of) in labels {
            let Some(Read::Label { text, row, .. }) = pieces[at].take() else {
                continue;
            };
            match of.and_then(|of| pieces[of].as_mut()) {
                Some(Read::Piece(Piece::Control(control))) if control.label.is_none() => {
                    control.label = Some(text);
                }
                // A label of no control, or a second one, is only text.
                _ => {
                    let words = true;
                    pieces[at] = Some(Read::Piece(Piece::Text(Chunk { text, row, words })));
                }
            }
        }
        pieces
            .into_iter()
            .filter_map(|read| match read? {
                Read::Piece(piece) => Some(piece),
                Read::Label { .. } => None,
            })
            .collect()
    }
}

struct Sink(RefCell<Reader>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut reader = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => match tag.kind {
                TagKind::StartTag => return reader.start(&tag),
                TagKind::EndTag => reader.close(&tag.name),
            },
            Token::CharacterTokens(text) => reader.text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// The parts of the first `<form>` in their order: texts, controls, legends and the ends of field
/// sets. Of the whole text when it has no form.
pub(super) fn pieces(html: &str) -> Vec<Piece> {
    let queue = BufferQueue::default();
    queue.push_back(StrTendril::from(html));
    let tokenizer = Tokenizer::new(Sink(RefCell::default()), TokenizerOpts::default());
    // No script is ever asked for, so the whole text is read.
    let _ = tokenizer.feed(&queue);
    tokenizer.end();
    let mut reader = tokenizer.sink.0.take();
    // The first line break of a `textarea` is not part of it.
    for read in &mut reader.out {
        if let Read::Piece(Piece::Control(control)) = read
            && control.kind == Kind::Area
            && let Some(value) = &mut control.value
            && value.starts_with('\n')
        {
            value.remove(0);
        }
    }
    let unclosed = reader.dropped.is_some();
    let mut pieces = reader.pieces();
    if unclosed {
        pieces.push(Piece::Unclosed);
    }
    pieces
}
