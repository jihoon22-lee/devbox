//! Model and reasoning. Both tools answer success to a level they do not know and then turn
//! reasoning off or leave it without a value, so only what `get_state` says is believed.

use super::message;
use super::pipe::{After, Pipe, Why};
use super::wire::odd;
use crate::adapter::{Event, Open, Step};
use crate::model::{ReportedSettings, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const BAD_MODEL: &str = "모델은 \"제공자/모델\"로 적으세요.";
const UNKNOWN: &str = "지금 값을 알 수 없습니다.";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Named {
    #[serde(deserialize_with = "odd")]
    provider: String,
    #[serde(deserialize_with = "odd")]
    id: String,
}

/// What `get_state` says, as far as it is read.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolState {
    #[serde(deserialize_with = "odd")]
    pub session_id: String,
    #[serde(deserialize_with = "odd")]
    pub session_file: Option<String>,
    #[serde(deserialize_with = "odd")]
    pub message_count: u64,
    #[serde(deserialize_with = "odd")]
    pub is_streaming: bool,
    #[serde(deserialize_with = "odd")]
    pub is_compacting: bool,
    /// Nothing is left to run and no background work waits. Only Oh My Pi says it.
    #[serde(deserialize_with = "odd")]
    pub is_settled: bool,
    /// Only Oh My Pi says it.
    #[serde(deserialize_with = "odd")]
    pub has_pending_async_work: bool,
    #[serde(deserialize_with = "odd")]
    model: Option<Named>,
    /// What was set, such as `auto`; only Oh My Pi says it.
    #[serde(deserialize_with = "odd")]
    configured_thinking_level: Option<String>,
    #[serde(deserialize_with = "odd")]
    thinking_level: Option<String>,
}

impl ToolState {
    /// "provider/model". `None` without one, also for the tools' `unknown/unknown`.
    pub fn model(&self) -> Option<String> {
        let Named { provider, id } = self.model.as_ref()?;
        let none =
            provider.is_empty() || id.is_empty() || (provider == "unknown" && id == "unknown");
        (!none).then(|| format!("{provider}/{id}"))
    }

    pub fn effort(&self) -> Option<String> {
        let effort = &self.configured_thinking_level;
        effort.as_ref().or(self.thinking_level.as_ref()).cloned()
    }

    fn reported(&self) -> ReportedSettings {
        ReportedSettings {
            model: self.model(),
            effort: self.effort(),
            permission: None,
        }
    }
}

/// The model and the reasoning to open with: what was chosen, else what the tool last said. A
/// value that starts with "-" is left out.
pub fn wanted(open: &Open) -> (Option<&str>, Option<&str>) {
    fn pick<'a>(chosen: &'a Option<String>, told: &'a Option<String>) -> Option<&'a str> {
        let value = chosen.as_deref().or(told.as_deref());
        value.filter(|value| !value.starts_with('-'))
    }
    (
        pick(&open.settings.model, &open.reported.model),
        pick(&open.settings.effort, &open.reported.effort),
    )
}

/// `--model` and `--thinking` for these.
pub fn flags(open: &Open) -> Vec<String> {
    let (model, effort) = wanted(open);
    [("--model", model), ("--thinking", effort)]
        .into_iter()
        .filter_map(|(flag, value)| Some([flag.to_owned(), value?.to_owned()]))
        .flatten()
        .collect()
}

/// Model and reasoning: what the tool last said, and the change the user waits for.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    told: ReportedSettings,
    asked: Option<(SettingKey, Option<String>)>,
    /// The number of the command that carries the change. Only a state asked from it on can end
    /// the change without its value.
    since: u64,
    /// An answer had another value for the waiting key, and it was not reported.
    withheld: bool,
}

/// The permission is never changed or reported here.
fn value_of(settings: &ReportedSettings, key: SettingKey) -> Option<&str> {
    match key {
        SettingKey::Model => settings.model.as_deref(),
        SettingKey::Effort => settings.effort.as_deref(),
        SettingKey::Permission => None,
    }
}

fn refuse(step: &mut Step, key: SettingKey, message: String) {
    step.events.push(Event::SettingRefused { key, message });
}

fn ask_state(step: &mut Step, pipe: &mut Pipe, after: After) -> u64 {
    pipe.ask(step, Why::State { after }, "get_state", json!({}))
}

/// Writes the command that sets `value` and gives its number. `None` when it cannot be written.
fn write(
    step: &mut Step,
    pipe: &mut Pipe,
    key: SettingKey,
    value: &str,
    back: bool,
) -> Option<u64> {
    let (why, name, fields): (Why, &str, Value) = match key {
        SettingKey::Model => match value.split_once('/') {
            Some((provider, model)) if !provider.is_empty() && !model.is_empty() => (
                Why::Model { back },
                "set_model",
                json!({"provider": provider, "modelId": model}),
            ),
            _ => return None,
        },
        SettingKey::Effort => (
            Why::Effort { back },
            "set_thinking_level",
            json!({"level": value}),
        ),
        SettingKey::Permission => return None,
    };
    Some(pipe.ask(step, why, name, fields))
}

impl Settings {
    /// Takes the state the conversation was opened with. The adapter reports it, with the
    /// permission.
    pub fn begin(&mut self, state: &ToolState) -> ReportedSettings {
        self.told = state.reported();
        self.told.clone()
    }

    pub fn set(
        &mut self,
        step: &mut Step,
        pipe: &mut Pipe,
        key: SettingKey,
        value: Option<String>,
    ) {
        // Neither tool changes it while it runs.
        if key == SettingKey::Permission {
            return refuse(step, key, String::new());
        }
        self.since = match &value {
            Some(value) => match write(step, pipe, key, value, false) {
                Some(number) => number,
                None => return refuse(step, key, BAD_MODEL.into()),
            },
            None => ask_state(step, pipe, After::Set),
        };
        self.withheld = false;
        self.asked = Some((key, value));
    }

    /// `set_model` or `set_thinking_level` was answered.
    pub fn answered(&mut self, step: &mut Step, pipe: &mut Pipe, why: &Why, error: Option<&str>) {
        let (key, back) = match why {
            Why::Model { back } => (SettingKey::Model, *back),
            Why::Effort { back } => (SettingKey::Effort, *back),
            _ => return,
        };
        if back {
            // Whether it worked shows in the state. It must not end a later change.
            ask_state(step, pipe, After::Change);
            return;
        }
        let Some(error) = error else {
            ask_state(step, pipe, After::Set);
            return;
        };
        if self.asked.take_if(|(asked, _)| *asked == key).is_some() {
            refuse(step, key, message(error));
            if std::mem::take(&mut self.withheld) {
                ask_state(step, pipe, After::Change);
            }
        }
    }

    /// `get_state` was answered; `None` when it failed.
    pub fn told(
        &mut self,
        step: &mut Step,
        pipe: &mut Pipe,
        after: After,
        state: Option<&ToolState>,
    ) {
        // Only an answer to a question written after the change can end it without its value.
        // A loss, or the response to an earlier change, may have asked before.
        let ours = matches!(after, After::Set | After::Lost) && pipe.heard() >= self.since;
        let Some(state) = state else {
            if ours && let Some((key, _)) = self.asked.take() {
                refuse(step, key, UNKNOWN.into());
            }
            return;
        };
        let mut now = state.reported();
        let Some((key, value)) = self.asked.take() else {
            return self.report(step, now);
        };
        if now.settles(key, value.as_deref()) {
            self.keep(&now);
            step.events.push(Event::Reported(now));
        } else if !ours {
            // The tools say that the level changed before they answer the command.
            let waited = match key {
                SettingKey::Model => now.model.take(),
                SettingKey::Effort => now.effort.take(),
                SettingKey::Permission => None,
            };
            let told = value_of(&self.told, key);
            self.withheld |= waited.is_some_and(|waited| Some(waited.as_str()) != told);
            self.report(step, now);
            self.asked = Some((key, value));
        } else {
            let put_back = if let Some(value) = value {
                let message = match key {
                    SettingKey::Model => format!("모델을 바꾸지 못했습니다: {value}"),
                    _ => format!("이 모델에서 쓸 수 없는 추론 수준입니다: {value}"),
                };
                refuse(step, key, message);
                value_of(&self.told, key)
                    .is_some_and(|earlier| write(step, pipe, key, earlier, true).is_some())
            } else {
                refuse(step, key, UNKNOWN.into());
                false
            };
            // Otherwise the tool keeps what it has now.
            if !put_back {
                self.report(step, now);
            }
        }
    }

    /// What was not said keeps its earlier value.
    fn keep(&mut self, now: &ReportedSettings) {
        let told = &mut self.told;
        told.model = now.model.clone().or(told.model.take());
        told.effort = now.effort.clone().or(told.effort.take());
    }

    fn report(&mut self, step: &mut Step, now: ReportedSettings) {
        let before = self.told.clone();
        self.keep(&now);
        if self.told != before {
            step.events.push(Event::Reported(now));
        }
    }

    /// The tool says that something changed.
    pub fn changed(&mut self, step: &mut Step, pipe: &mut Pipe) {
        // A response still to come was written after this notice, so it has the new value.
        if !pipe.waits(|why| matches!(why, Why::State { .. })) {
            ask_state(step, pipe, After::Change);
        }
    }

    /// The line of a change did not arrive. `Pipe` has already refused it.
    pub fn forget(&mut self) {
        self.asked = None;
    }
}
