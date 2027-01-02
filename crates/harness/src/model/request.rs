//! What a tool asks the user, and what may be answered.

use super::item::{ChatFile, MAX_NAME, MAX_OUTPUT, bound_files};
use super::text::{cut_end, middle, sha256_hex};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_FIELDS: usize = 50;
const MAX_OPTIONS: usize = 200;
/// How many options of its own an approval shows.
pub(crate) const MAX_OWN: usize = 20;
const MAX_VALUE: usize = 64 * 1024;
/// All the text of a question's fields together. Each limit above holds for one text, and fifty
/// fields of two hundred options would still add up to more than the app's connection carries.
const MAX_ASKED: usize = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatRequest {
    pub id: String,
    /// The key of the item this request is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub about: Option<String>,
    /// The name of the child session at the time it made the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub requester: Option<String>,
    pub ask: ChatAsk,
    pub answers: Vec<ChatChoice>,
    /// Of an approval that is answered in the tool's own words: these stand in for the choices
    /// that allow. `ChatAnswer::Fields` with the one field `option` picks one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<ToolOption>>", optional)]
    pub options: Vec<ToolOption>,
    /// Everything asked is here. If not, an approval or a question can only be refused.
    pub complete: bool,
    pub state: RequestState,
}

/// The name of the answer that picks a [`ToolOption`].
pub const OPTION: &str = "option";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolOption {
    /// What an answer names it by.
    pub value: String,
    pub label: String,
    /// The tool says that it refuses. What it does not say may allow, also for good.
    pub refuses: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatAsk {
    Permission {
        #[serde(default)]
        action: PermissionAction,
        #[serde(default)]
        subject: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        folder: Option<String>,
        #[serde(default)]
        files: Vec<ChatFile>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        reason: Option<String>,
    },
    Question {
        /// Who asks: `None` is the tool itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        asker: Option<String>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        fields: Vec<ChatField>,
    },
}

impl Default for ChatAsk {
    fn default() -> Self {
        Self::Question {
            asker: None,
            text: String::new(),
            fields: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PermissionAction {
    Command,
    Files,
    Access,
    #[default]
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChatChoice {
    AllowOnce,
    AllowChat,
    Refuse,
    RefuseAndStop,
    /// The confirm button of a question without fields.
    Accept,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RequestState {
    Open,
    /// The values of secret fields are left empty, here and in `Answered`.
    Answering {
        answer: ChatAnswer,
    },
    Answered {
        answer: ChatAnswer,
    },
    /// Became void without an answer.
    #[default]
    Gone,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub options: Vec<FieldOption>,
    pub preset: Vec<String>,
    pub required: bool,
    /// A value outside `options` may be typed.
    pub other: bool,
    pub secret: bool,
    /// Of a text that is not secret: it may have several lines.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub multiline: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    One,
    Many,
    #[default]
    Text,
    Number,
    Date,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct FieldOption {
    /// What an answer names the option by. An adapter may map it to a value of the tool's own.
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatAnswer {
    Choice {
        choice: ChatChoice,
    },
    Fields {
        #[serde(default)]
        fields: Vec<FieldAnswer>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct FieldAnswer {
    pub name: String,
    pub values: Vec<String>,
}

impl ChatRequest {
    /// Names what was on screen: an answer to anything else is refused.
    pub fn shown(&self) -> String {
        let asked = (&self.about, &self.ask, &self.answers, self.complete);
        // Strings, booleans and lists of them always serialize.
        let mut shown = serde_json::to_vec(&asked).unwrap_or_default();
        // One without them keeps the name it always had.
        if !self.options.is_empty() {
            shown.extend(serde_json::to_vec(&self.options).unwrap_or_default());
        }
        if let Some(requester) = &self.requester {
            shown.extend(serde_json::to_vec(requester).unwrap_or_default());
        }
        sha256_hex(&shown)
    }

    /// Whether this answer refuses, in our words or in those of the tool.
    pub fn refused_by(&self, answer: &ChatAnswer) -> bool {
        match answer {
            ChatAnswer::Choice { choice } => {
                matches!(choice, ChatChoice::Refuse | ChatChoice::RefuseAndStop)
            }
            ChatAnswer::Fields { fields } => {
                let mut refusing = self.options.iter().filter(|option| option.refuses);
                refusing.any(|option| check_option(std::slice::from_ref(option), fields).is_ok())
            }
        }
    }

    pub(super) fn bound(&mut self) {
        let cut = match &mut self.ask {
            ChatAsk::Permission {
                subject,
                folder,
                files,
                reason,
                ..
            } => {
                let mut cut = bound_asked(subject);
                if let Some(folder) = folder {
                    cut |= cut_end(folder, MAX_NAME);
                }
                if let Some(reason) = reason {
                    cut |= bound_asked(reason);
                }
                let bound = bound_files(files);
                cut | bound.cut | (bound.dropped > 0)
            }
            ChatAsk::Question {
                asker,
                text,
                fields,
            } => {
                let mut cut = bound_asked(text);
                if let Some(asker) = asker {
                    cut |= cut_end(asker, MAX_NAME);
                }
                bound_fields(fields) | cut
            }
        };
        let cut = self
            .requester
            .as_mut()
            .is_some_and(|name| cut_end(name, MAX_NAME))
            | cut;
        let own = self.options.iter_mut();
        let cut = own.fold(cut, |cut, own| cut_end(&mut own.label, MAX_NAME) | cut);
        self.complete &= !cut && self.options.len() <= MAX_OWN;
        if !self.complete {
            self.options.clear();
            self.answers
                .retain(|a| matches!(a, ChatChoice::Refuse | ChatChoice::RefuseAndStop));
        }
    }
}

fn bound_asked(text: &mut String) -> bool {
    let (bounded, lost) = middle(std::mem::take(text), MAX_OUTPUT);
    *text = bounded;
    lost > 0
}

/// What is left of [`MAX_ASKED`] and whether anything was taken away.
struct Room {
    left: usize,
    cut: bool,
}

impl Room {
    /// Brings one text within `limit` and what is left. `false`, with the text emptied, when
    /// there is no room even for the mark.
    fn take(&mut self, text: &mut String, limit: usize) -> bool {
        let room = limit.min(self.left);
        if text.len() > room {
            self.cut = true;
            if room < '…'.len_utf8() {
                self.left = 0;
                text.clear();
                return false;
            }
            cut_end(text, room);
            if room < limit {
                // The total ran out here: nothing further is added.
                self.left = 0;
                return true;
            }
        }
        self.left -= text.len();
        true
    }
}

/// Says whether anything was taken away.
pub(super) fn bound_fields(fields: &mut Vec<ChatField>) -> bool {
    let mut room = Room {
        left: MAX_ASKED,
        cut: fields.len() > MAX_FIELDS,
    };
    fields.truncate(MAX_FIELDS);
    fields.retain_mut(|field| {
        if !room.take(&mut field.name, MAX_NAME) {
            return false;
        }
        room.take(&mut field.label, MAX_NAME);
        room.cut |= field.options.len() > MAX_OPTIONS || field.preset.len() > MAX_OPTIONS;
        field.options.truncate(MAX_OPTIONS);
        field.preset.truncate(MAX_OPTIONS);
        field.options.retain_mut(|option| {
            if !room.take(&mut option.value, MAX_NAME) {
                return false;
            }
            room.take(&mut option.label, MAX_NAME);
            if let Some(description) = &mut option.description {
                room.take(description, MAX_NAME);
            }
            true
        });
        field
            .preset
            .retain_mut(|preset| room.take(preset, MAX_VALUE));
        true
    });
    room.cut
}

/// `Err` names what is wrong: a field, or `choice` or `fields` for the wrong sort of answer.
pub fn check_answer(request: &ChatRequest, answer: &ChatAnswer) -> Result<(), String> {
    let wrong = |name: &str| Err(name.to_owned());
    match answer {
        ChatAnswer::Choice { choice } => {
            let right = match (choice, &request.ask) {
                (ChatChoice::Refuse | ChatChoice::RefuseAndStop, _) => true,
                _ if !request.complete => false,
                (_, ChatAsk::Permission { .. }) => request.answers.contains(choice),
                (_, ChatAsk::Question { fields, .. }) => {
                    fields.is_empty() && *choice == ChatChoice::Accept
                }
            };
            if right { Ok(()) } else { wrong("choice") }
        }
        ChatAnswer::Fields { fields: given } => match &request.ask {
            ChatAsk::Question { fields, .. } if request.complete && !fields.is_empty() => {
                check_fields(fields, given)
            }
            ChatAsk::Permission { .. } if request.complete && !request.options.is_empty() => {
                check_option(&request.options, given)
            }
            _ => wrong("fields"),
        },
    }
}

fn check_option(options: &[ToolOption], given: &[FieldAnswer]) -> Result<(), String> {
    let listed = |value: &String| options.iter().any(|option| option.value == *value);
    match given {
        [answer] if answer.name != OPTION => Err(answer.name.clone()),
        [answer] if matches!(answer.values.as_slice(), [one] if listed(one)) => Ok(()),
        _ => Err(OPTION.to_owned()),
    }
}

fn check_fields(asked: &[ChatField], given: &[FieldAnswer]) -> Result<(), String> {
    for (n, answer) in given.iter().enumerate() {
        let known = asked.iter().any(|field| field.name == answer.name);
        let twice = given[..n].iter().any(|earlier| earlier.name == answer.name);
        if !known || twice {
            return Err(answer.name.clone());
        }
    }
    for field in asked {
        let values = given
            .iter()
            .find(|answer| answer.name == field.name)
            .map_or(&[][..], |answer| &answer.values);
        if !field_fits(field, values) {
            return Err(field.name.clone());
        }
    }
    Ok(())
}

fn field_fits(field: &ChatField, values: &[String]) -> bool {
    let listed = |value: &String| field.options.iter().any(|o| o.value == *value);
    // Nothing typed and nothing picked. An option may itself be the empty string.
    if values
        .iter()
        .all(|value| value.is_empty() && !listed(value))
    {
        return !field.required;
    }
    if field.kind != FieldKind::Many && values.len() != 1 {
        return false;
    }
    values.iter().all(|value| {
        value.len() <= MAX_VALUE
            && match field.kind {
                FieldKind::One | FieldKind::Many => field.other || listed(value),
                FieldKind::Text => true,
                FieldKind::Number => {
                    value.trim() == value
                        && serde_json::from_str::<serde_json::Number>(value).is_ok()
                }
                FieldKind::Date => is_date(value),
            }
    })
}

/// `YYYY-MM-DD` of a day that exists.
pub(crate) fn is_date(value: &str) -> bool {
    let shape = value.len() == 10
        && value.bytes().enumerate().all(|(n, b)| {
            if n == 4 || n == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    if !shape {
        return false;
    }
    let number = |range: std::ops::Range<usize>| value[range].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    (1..=days).contains(&day)
}
