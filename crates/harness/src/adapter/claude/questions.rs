//! `AskUserQuestion` and `ExitPlanMode`: the form of a question, the answer to it, the plan as an
//! item, and the permission that holds after the plan.

use super::{Session, open, wire};
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{clean, visible};
use crate::model::{
    ChatAsk, ChatChoice, ChatField, ChatItemBody, ChatRequest, FieldAnswer, FieldKind, FieldOption,
    SettingKey,
};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Map, Value, json};

/// Of the `questions` as they came; they are kept until the answer.
const MAX_QUESTIONS: usize = 64 * 1024;

#[derive(Deserialize)]
struct Input {
    #[serde(default, deserialize_with = "wire::loose")]
    questions: Option<Box<RawValue>>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Question {
    #[serde(default, deserialize_with = "wire::loose")]
    question: Option<String>,
    #[serde(default, deserialize_with = "wire::loose")]
    multi_select: Option<bool>,
    #[serde(default, deserialize_with = "wire::loose")]
    options: Option<Vec<Pick>>,
}

#[derive(Deserialize)]
struct Pick {
    #[serde(default, deserialize_with = "wire::loose")]
    label: Option<String>,
    /// Read as they are: one that is not text must not be dropped without a sign.
    #[serde(default)]
    description: Option<Value>,
    #[serde(default)]
    preview: Option<Value>,
}

/// An entry that is no question stands as an empty one, which cannot be answered.
fn read(questions: &str) -> Vec<Question> {
    let entries: Vec<Box<RawValue>> = serde_json::from_str(questions).unwrap_or_default();
    let read = |entry: Box<RawValue>| {
        let object = entry.get().starts_with('{');
        let read = object.then(|| serde_json::from_str(entry.get()).ok());
        read.flatten().unwrap_or_default()
    };
    entries.into_iter().map(read).collect()
}

/// Whether each question has its own text, which its answer goes under, and something to pick.
fn answerable(questions: &[Question]) -> bool {
    let distinct = |at: usize, text: &str| {
        let mut earlier = questions[..at].iter();
        !earlier.any(|q| q.question.as_deref() == Some(text))
    };
    !questions.is_empty()
        && questions.iter().enumerate().all(|(at, q)| {
            let asked = q.question.as_deref().unwrap_or_default();
            let options = q.options.as_deref().unwrap_or_default();
            let mut labels = std::collections::HashSet::new();
            !asked.is_empty()
                && distinct(at, asked)
                && !options.is_empty()
                && options.iter().all(|option| {
                    let said = [&option.description, &option.preview];
                    option
                        .label
                        .as_ref()
                        .is_some_and(|label| labels.insert(label))
                        && said.into_iter().flatten().all(Value::is_string)
                })
        })
}

/// The card of a question, without its id, and the `questions` as they came.
pub(super) fn card(input: Option<&RawValue>) -> (ChatRequest, String) {
    let input: Option<Input> = input.and_then(|raw| serde_json::from_str(raw.get()).ok());
    let raw = input.and_then(|input| input.questions);
    let raw = raw.as_deref().map_or("", RawValue::get);
    let questions = read(raw);
    let complete = raw.len() <= MAX_QUESTIONS && answerable(&questions);
    let mut previews = Vec::new();
    let fields = questions.iter().enumerate().map(|(at, q)| {
        let options = q.options.iter().flatten().map(|option| {
            let value = option.label.clone().unwrap_or_default();
            let label = visible(&value);
            if let Some(preview) = option.preview.as_ref().and_then(Value::as_str) {
                previews.push(format!("{label}\n{}", visible(preview)));
            }
            FieldOption {
                label,
                value,
                description: option
                    .description
                    .as_ref()
                    .and_then(Value::as_str)
                    .map(visible),
            }
        });
        ChatField {
            name: format!("q{}", at + 1),
            label: visible(q.question.as_deref().unwrap_or_default()),
            kind: if q.multi_select == Some(true) {
                FieldKind::Many
            } else {
                FieldKind::One
            },
            options: options.collect(),
            required: true,
            other: true,
            ..ChatField::default()
        }
    });
    let fields = fields.collect();
    let card = ChatRequest {
        ask: ChatAsk::Question {
            asker: None,
            text: previews.join("\n\n"),
            fields,
        },
        answers: vec![ChatChoice::Refuse, ChatChoice::RefuseAndStop],
        complete,
        ..ChatRequest::default()
    };
    let kept = if complete { raw } else { "" };
    (card, kept.to_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Allowed<'a> {
    behavior: &'static str,
    updated_input: Updated<'a>,
}

#[derive(Serialize)]
struct Updated<'a> {
    questions: &'a RawValue,
    answers: Map<String, Value>,
}

/// What lets the question run with the user's answers: the questions as they came, and each
/// answer under its question. `None` unless every question has one.
pub(super) fn answered(questions: &str, given: &[FieldAnswer]) -> Option<Box<RawValue>> {
    let mut answers = Map::new();
    let asked = read(questions);
    for (at, question) in asked.iter().enumerate() {
        let name = format!("q{}", at + 1);
        let answer = given.iter().find(|answer| answer.name == name)?;
        if answer.values.is_empty() {
            return None;
        }
        let picked = json!(answer.values.join(", "));
        answers.insert(question.question.clone()?, picked);
    }
    if given.len() != asked.len() {
        return None;
    }
    let questions: &RawValue = serde_json::from_str(questions).ok()?;
    let allowed = Allowed {
        behavior: "allow",
        updated_input: Updated { questions, answers },
    };
    to_raw_value(&allowed).ok()
}

impl Session {
    /// The plan of an `ExitPlanMode` call, as a closed item. Its result says nothing new.
    pub(super) fn plan_item(
        &mut self,
        step: &mut Step,
        turn: Option<String>,
        id: &str,
        key: String,
        input: &Value,
    ) {
        let text = clean(input["plan"].as_str().unwrap_or_default());
        if text.is_empty() {
            return;
        }
        let key = self.new_key(key);
        self.0.plan_item = Some((id.to_owned(), key.clone()));
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn,
            open: false,
            body: ChatItemBody::Plan { text, steps: None },
        }));
    }

    /// The key of the plan item of the call `id`.
    pub(super) fn plan_of(&self, id: &str) -> Option<String> {
        let item = self.0.plan_item.as_ref();
        item.filter(|(of, _)| of == id).map(|(_, key)| key.clone())
    }

    /// Takes note of the mode the tool was just heard to be in. It goes back to the one from
    /// before the plan when the plan is approved.
    pub(super) fn heard_mode(&mut self) {
        if let Some(mode) = self.0.mode.as_ref().filter(|mode| *mode != "plan") {
            self.0.before_plan = Some(mode.clone());
        }
    }

    /// What the card of a plan says comes after it.
    pub(super) fn after_plan(&self) -> String {
        let after = match self.0.before_plan.as_deref() {
            Some(mode) => {
                let name = open::CHOICES.iter().find(|choice| choice.value == mode);
                let name = name.map_or_else(|| visible(mode), |choice| choice.label.to_owned());
                format!("\"{name}\"입니다.")
            }
            // Task 7.5b: the lines that would have told are gone.
            None => "계획 전에 쓰던 것입니다.".to_owned(),
        };
        format!("승인하면 계획 세우기를 끝내고 바로 시작합니다. 그 뒤의 권한은 {after}")
    }

    /// The tool changed its mode after the user approved a plan: that was the user's choice.
    /// An approved plan never leads into a plan; the model can enter one by itself.
    pub(super) fn chose_by_plan(&mut self, step: &mut Step, mode: &str) {
        if mode != "plan" && std::mem::take(&mut self.0.plan_approved) {
            step.events.push(Event::Chose {
                key: SettingKey::Permission,
                value: open::rank(mode).map(|_| mode.to_owned()),
            });
        }
    }
}
