//! A form of the tool `ask` or of an extension, read into the fields of a question. The HTML is
//! never shown: only its words, its names, its values and its shapes are taken.

mod asks;

use super::html::{Choice, Chunk, Control, Deck, Kind, Piece, pieces};
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::{Card, Given, Reply, UNREAD};
use crate::adapter::rpc::items::ELIDED;
use crate::model::text::visible;
use crate::model::{ChatAsk, ChatChoice, ChatField, FieldKind, FieldOption, is_date};
use std::collections::{HashMap, HashSet};

/// A text that is longer is not the name of a field.
const MAX_LABEL: usize = 1024;
const YES: &str = "예";
const NO: &str = "아니요";

pub(super) use asks::asks;

/// A text as the name of a field: one line, and not too long.
fn labels(text: &str) -> bool {
    !text.contains('\n') && text.len() <= MAX_LABEL
}

fn choice(value: &str, label: &str) -> FieldOption {
    FieldOption {
        value: value.into(),
        label: visible(label),
        description: None,
    }
}

/// Whether omp takes a value of the user's own for a group with these labels.
fn takes_other<'a>(mut labels: impl Iterator<Item = &'a str>) -> bool {
    let is_other = |label: &str| {
        let label = label.trim();
        let Some(start) = label.get(..5) else {
            return false;
        };
        let goes_on = |c: char| c.is_ascii_alphanumeric() || c == '_';
        start.eq_ignore_ascii_case("other") && !label[5..].starts_with(goes_on)
    };
    !labels.any(is_other)
}

/// The text of the card as it is put together: the texts in their order.
#[derive(Default)]
struct Text {
    /// By the place of the piece.
    lines: Vec<(usize, Option<u32>, String)>,
}

impl Text {
    fn add(&mut self, at: usize, row: Option<u32>, text: &str) {
        self.lines.push((at, row, text.to_owned()));
    }

    fn joined(mut self) -> String {
        self.lines.sort_by_key(|(at, ..)| *at);
        let mut out = String::new();
        let mut before = None;
        for (_, row, text) in self.lines {
            if !out.is_empty() {
                let cells = row.is_some() && row == before;
                out += if cells { " | " } else { "\n" };
            }
            out += &text;
            before = row;
        }
        out
    }
}

/// The controls of one name that make one field, by their places.
struct Group {
    at: usize,
    others: Vec<usize>,
}

struct Form {
    pieces: Vec<Piece>,
    /// The places of the texts that are part of a field.
    used: HashSet<usize>,
    /// The innermost legend around each piece, by its place.
    legends: Vec<Option<usize>>,
    /// The legend around a legend.
    outer: HashMap<usize, usize>,
    text: Text,
    fields: Vec<(ChatField, Given)>,
    /// Something would go back, or be left out, that the user cannot see.
    hidden: bool,
}

impl Form {
    fn new(pieces: Vec<Piece>) -> Self {
        let mut open = Vec::new();
        let mut outer = HashMap::new();
        let legends = pieces
            .iter()
            .enumerate()
            .map(|(at, piece)| {
                match piece {
                    Piece::Legend(_) => {
                        if let Some(&around) = open.last() {
                            outer.insert(at, around);
                        }
                        open.push(at);
                    }
                    Piece::SetEnd => {
                        open.pop();
                    }
                    _ => {}
                }
                open.last().copied()
            })
            .collect();
        Self {
            pieces,
            used: HashSet::new(),
            legends,
            outer,
            text: Text::default(),
            fields: Vec::new(),
            hidden: false,
        }
    }

    fn control(&self, at: usize) -> Option<&Control> {
        match &self.pieces[at] {
            Piece::Control(control) => Some(control),
            _ => None,
        }
    }

    /// The text right before a piece, when it is free and can name a field.
    fn before(&self, at: usize) -> Option<(usize, String)> {
        let at = at.checked_sub(1)?;
        match &self.pieces[at] {
            Piece::Text(chunk) if !self.used.contains(&at) && labels(&chunk.text) => {
                Some((at, chunk.text.clone()))
            }
            _ => None,
        }
    }

    /// The legends around a piece, which are then part of its field: the inner ones, as far as
    /// a name of a field can be long.
    fn around(&mut self, at: usize) -> Option<String> {
        let mut said = Vec::new();
        let mut length = 0;
        let mut next = self.legends[at];
        while let Some(legend) = next
            && let Piece::Legend(text) = &self.pieces[legend]
        {
            length += text.len();
            if length > MAX_LABEL {
                break;
            }
            if labels(text) {
                self.used.insert(legend);
                said.push(text.as_str());
            }
            next = self.outer.get(&legend).copied();
        }
        said.reverse();
        (!said.is_empty()).then(|| said.join(" · "))
    }

    /// The groups of the controls by name: the radios or the checkboxes of one name are one
    /// field. A later control of a name that is taken is left out, and its label stays text.
    fn groups(&mut self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        let mut names: HashMap<String, Option<(Kind, usize)>> = HashMap::new();
        for (at, piece) in self.pieces.iter().enumerate() {
            let (name, kind) = match piece {
                Piece::Control(control) => (&control.name, Some(control.kind)),
                Piece::Card(card) if !card.name.is_empty() => (&card.name, None),
                _ => continue,
            };
            let grouped = matches!(kind, Some(Kind::Radio | Kind::Checkbox));
            match names.get(name) {
                None => {
                    let of = kind.filter(|_| grouped).map(|kind| (kind, groups.len()));
                    names.insert(name.clone(), of);
                    groups.push(Group {
                        at,
                        others: Vec::new(),
                    });
                }
                Some(&Some((first, group))) if kind == Some(first) => {
                    groups[group].others.push(at);
                }
                Some(_) => match piece {
                    Piece::Control(control) => {
                        if let Some(label) = &control.label {
                            self.text.add(at, None, label);
                        }
                    }
                    Piece::Card(card) => {
                        for part in &card.parts {
                            self.text.add(at, None, &part.text);
                        }
                    }
                    _ => {}
                },
            }
        }
        groups
    }

    /// The name of the option of a control, and the text after it that names it when the
    /// control has no name of its own.
    fn option_label(&self, at: usize) -> Option<(String, Option<usize>)> {
        let control = self.control(at)?;
        if let Some(own) = &control.label {
            return Some((own.clone(), None));
        }
        let next = at + 1;
        Some(match self.pieces.get(next) {
            Some(Piece::Text(chunk)) if labels(&chunk.text) => (chunk.text.clone(), Some(next)),
            _ => (control.value.clone().unwrap_or_else(|| "on".into()), None),
        })
    }

    /// The names of the options of the controls that are shown.
    fn option_labels(&mut self, members: &[usize]) -> Vec<String> {
        let mut said = Vec::new();
        for &at in members {
            if let Some((label, text)) = self.option_label(at) {
                self.used.extend(text);
                said.push(label);
            }
        }
        said
    }

    /// A group of radios or checkboxes.
    fn group(&mut self, group: &Group) {
        let all: Vec<usize> = std::iter::once(group.at)
            .chain(group.others.iter().copied())
            .collect();
        let members: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&at| self.control(at).is_some_and(|c| !c.disabled))
            .collect();
        let Some(control) = members.first().and_then(|&at| self.control(at)) else {
            return;
        };
        let (kind, name) = (control.kind, control.name.clone());
        // Before the option labels, which never take the text before the first control.
        let before = self.before(group.at);
        let said = self.option_labels(&members);
        let mut options: Vec<FieldOption> = Vec::new();
        let mut seen = HashSet::new();
        let mut preset = Vec::new();
        for (&at, label) in members.iter().zip(&said) {
            let Some(control) = self.control(at) else {
                continue;
            };
            let value = control.value.clone().unwrap_or_else(|| "on".into());
            let checked = control.checked;
            if seen.insert(value.clone()) {
                options.push(choice(&value, label));
                if checked {
                    preset.push(value);
                }
            } else {
                self.text.add(at, None, label);
                if checked && !preset.contains(&value) {
                    preset.push(value);
                }
            }
        }
        let legends = self.around(group.at);
        let label = match (before, legends) {
            (Some((at, text)), legends) => {
                self.used.insert(at);
                legends.map_or(text.clone(), |legends| format!("{legends} · {text}"))
            }
            (None, Some(legends)) => legends,
            (None, None) => match &mut options[..] {
                [only] if labels(&said[0]) => {
                    only.label = YES.into();
                    said[0].clone()
                }
                _ => name.clone(),
            },
        };
        let many = kind == Kind::Checkbox;
        if !many && preset.len() > 1 {
            // As a browser keeps the last of the radios that are checked.
            preset.drain(..preset.len() - 1);
        }
        // omp counts and reads every control of the name, a disabled one too.
        let every: Vec<String> = all
            .iter()
            .filter_map(|&at| self.option_label(at))
            .map(|(label, _)| label)
            .collect();
        let other = all.len() > 1 && takes_other(every.iter().map(String::as_str));
        let field = ChatField {
            name,
            label: visible(&label),
            kind: if many {
                FieldKind::Many
            } else {
                FieldKind::One
            },
            options,
            preset,
            other,
            ..ChatField::default()
        };
        let given = if many && all.len() > 1 {
            Given::List
        } else {
            Given::One
        };
        self.fields.push((field, given));
    }

    /// Any other control.
    fn single(&mut self, at: usize) {
        let Some(control) = self.control(at) else {
            return;
        };
        let name = control.name.clone();
        let (kind, multiple) = (control.kind, control.multiple);
        let range = control.range.clone();
        let placeholder = control.placeholder.clone();
        let value = control.value.clone().filter(|value| !value.is_empty());
        let (options, preset) = listed(&control.options);
        // omp counts every option, the dropped ones too.
        let several = control.options.len() > 1;
        let own = control.label.clone();
        // Its own label that cannot name it stays in the text.
        let own = own.filter(|own| {
            let names = labels(own);
            if !names {
                self.text.add(at, None, own);
            }
            names
        });
        let base = own.or_else(|| {
            let (before, text) = self.before(at)?;
            self.used.insert(before);
            Some(text)
        });
        let base = base.unwrap_or_else(|| name.clone());
        let label = match self.around(at) {
            Some(legends) => format!("{legends} · {base}"),
            None => base,
        };
        let hint = match range {
            Some((min, max)) => format!(" ({min}~{max})"),
            None if !placeholder.is_empty() => format!(" ({placeholder})"),
            None => String::new(),
        };
        let number = |value: &String| {
            value.trim() == value && serde_json::from_str::<serde_json::Number>(value).is_ok()
        };
        let mut field = ChatField {
            name,
            label: visible(&format!("{label}{hint}")),
            ..ChatField::default()
        };
        let given = match kind {
            Kind::Select => {
                field.kind = if multiple {
                    FieldKind::Many
                } else {
                    FieldKind::One
                };
                let list = multiple && several;
                field.preset = preset;
                if !multiple && field.preset.len() > 1 {
                    field.preset.drain(..field.preset.len() - 1);
                }
                field.options = options;
                if list { Given::List } else { Given::One }
            }
            Kind::Number => {
                field.kind = FieldKind::Number;
                field.preset = value.into_iter().filter(number).collect();
                Given::Number
            }
            Kind::Date => {
                field.kind = FieldKind::Date;
                field.preset = value.into_iter().filter(|value| is_date(value)).collect();
                Given::One
            }
            _ => {
                field.kind = FieldKind::Text;
                field.secret = kind == Kind::Password;
                field.multiline = kind == Kind::Area;
                // It goes back as it is, so it has to be all visible.
                self.hidden |= value.as_ref().is_some_and(|v| visible(v) != *v);
                field.preset = value.into_iter().collect();
                Given::One
            }
        };
        self.fields.push((field, given));
    }

    /// A card of a deck: yes or no.
    fn deck(&mut self, at: usize) {
        let Piece::Card(card) = &self.pieces[at] else {
            return;
        };
        let (field, rest) = asked_by(card);
        if !rest.is_empty() {
            self.text.add(at, None, &rest);
        }
        self.fields.push((field, Given::Flag));
    }

    fn read(mut self) -> (String, Vec<(ChatField, Given)>, bool) {
        for group in self.groups() {
            match &self.pieces[group.at] {
                Piece::Card(_) => self.deck(group.at),
                Piece::Control(control) if matches!(control.kind, Kind::Radio | Kind::Checkbox) => {
                    self.group(&group);
                }
                _ => self.single(group.at),
            }
        }
        for (at, piece) in self.pieces.iter().enumerate() {
            if self.used.contains(&at) {
                continue;
            }
            match piece {
                Piece::Text(Chunk { text, row, .. }) => self.text.add(at, *row, text),
                Piece::Unclosed => self.hidden = true,
                Piece::Legend(text) => self.text.add(at, None, text),
                // A card without a name is no field, and its words stay.
                Piece::Card(card) if card.name.is_empty() => {
                    for part in &card.parts {
                        self.text.add(at, None, &part.text);
                    }
                }
                _ => {}
            }
        }
        (visible(&self.text.joined()), self.fields, self.hidden)
    }
}

/// The options of a `select` that omp takes, and those that are picked.
fn listed(choices: &[Choice]) -> (Vec<FieldOption>, Vec<String>) {
    let words = |text: &str| text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let mut options = Vec::new();
    let mut seen = HashSet::new();
    let mut preset = Vec::new();
    let mut picked = HashSet::new();
    for choice_of in choices.iter().filter(|choice| !choice.disabled) {
        let text = words(&choice_of.text);
        let value = choice_of.value.clone().unwrap_or_else(|| text.clone());
        let label = match &choice_of.group {
            Some(group) => format!("{group} · {text}"),
            None => text,
        };
        let label = if label.is_empty() { &value } else { &label };
        if choice_of.selected && picked.insert(value.clone()) {
            preset.push(value.clone());
        }
        if seen.insert(value.clone()) {
            options.push(choice(&value, label));
        }
    }
    (options, preset)
}

/// The field of a card and what else it says.
fn asked_by(card: &Deck) -> (ChatField, String) {
    let question = card
        .parts
        .iter()
        .position(|part| part.words && labels(&part.text));
    let alt = card.alt.as_deref().filter(|alt| labels(alt));
    let label = match question {
        Some(at) => card.parts[at].text.clone(),
        None => alt.unwrap_or(&card.name).to_owned(),
    };
    // The picture whose description is the question says nothing more.
    let picture = question.is_none().then_some(alt).flatten();
    let picture = picture.map(|alt| format!("[그림: {alt}]"));
    let rest: Vec<&str> = card
        .parts
        .iter()
        .enumerate()
        .filter(|(at, part)| Some(*at) != question && Some(&part.text) != picture.as_ref())
        .map(|(_, part)| part.text.as_str())
        .collect();
    let rest = if rest.is_empty() {
        String::new()
    } else if question.is_some() {
        format!("{label}\n{}", rest.join("\n"))
    } else {
        rest.join("\n")
    };
    let word = |said: &Option<String>, or: &str| said.as_deref().unwrap_or(or).to_owned();
    let field = ChatField {
        name: card.name.clone(),
        label: visible(&label),
        kind: FieldKind::One,
        options: vec![
            choice("true", &word(&card.yes, YES)),
            choice("false", &word(&card.no, NO)),
        ],
        ..ChatField::default()
    };
    (field, rest)
}

/// The card of a form. `of_ask`: it is the tool `ask` that asks, whose form omp stops the whole
/// answer for when it is cancelled.
pub(super) fn card(asked: &Asked, of_ask: bool) -> Card {
    let (mut text, mut fields, hidden) = Form::new(pieces(&asked.html)).read();
    let mut sensitive = false;
    let mut unsupported = false;
    for (field, _) in &mut fields {
        if field.secret || asked.secret {
            // A fixed list of choices has no masked input for its value.
            unsupported |= !field.other && matches!(field.kind, FieldKind::One | FieldKind::Many);
            sensitive = true;
            field.secret = true;
            field.multiline = false;
            field.preset.clear();
        }
    }
    if sensitive {
        warn(&mut text);
    }
    let cut = asked.html.ends_with(ELIDED);
    if unsupported {
        fields.clear();
    }
    let complete = !(asked.unread || cut || hidden || fields.is_empty());
    if !complete {
        text = [text.as_str(), UNREAD].join("\n").trim_start().to_owned();
    }
    let (fields, shapes) = fields
        .into_iter()
        .map(|(field, given)| {
            let shape = (field.name.clone(), given);
            (field, shape)
        })
        .unzip();
    let refuse = if of_ask {
        ChatChoice::RefuseAndStop
    } else {
        ChatChoice::Refuse
    };
    Card {
        ask: ChatAsk::Question {
            asker: None,
            text,
            fields,
        },
        answers: vec![refuse],
        complete,
        reply: Reply::Form { fields: shapes },
        about: None,
        loose: false,
    }
}

pub(super) fn warn(text: &mut String) {
    *text = format!("omp가 비밀번호 칸에 적은 답을 모델에 보냅니다.\n{text}")
        .trim_end()
        .to_owned();
}
