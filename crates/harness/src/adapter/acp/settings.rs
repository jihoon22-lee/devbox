//! The model, effort and mode of a conversation: what the tool offers in its `configOptions`, the
//! values it is opened with, and what is reported.

use super::wire::{ErrorReply, SessionReply};
use super::{Pending, Session, message};
use crate::adapter::{Event, OpenFailure, Step};
use crate::model::text::sha256_hex;
use crate::model::{ChatModel, NoticeCode, ReportedSettings, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

mod change;

use change::Change;

/// Of one option, and the models whose efforts are kept.
pub(super) const MAX_VALUES: usize = 500;
/// Of one model.
pub(super) const MAX_EFFORTS: usize = 32;

/// One of `configOptions`.
#[derive(Default, Deserialize)]
struct Listed {
    id: Option<Box<RawValue>>,
    category: Option<Box<RawValue>>,
    #[serde(rename = "currentValue")]
    current: Option<Box<RawValue>>,
    options: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
struct Choice {
    value: Option<Box<RawValue>>,
    name: Option<Box<RawValue>>,
}

fn text(raw: Option<Box<RawValue>>) -> Option<String> {
    serde_json::from_str(raw?.get()).ok()
}

/// Whether a value can be sent back to the tool as it is shown.
pub(super) fn choosable(value: &str) -> bool {
    !value.is_empty() && message(value) == value
}

struct Item {
    id: String,
    now: String,
    /// Value and name.
    values: Vec<(String, String)>,
}

impl Item {
    /// The category and the option. `None` for one that cannot be used.
    fn read(raw: &RawValue) -> Option<(String, Self)> {
        let listed: Listed = serde_json::from_str(raw.get()).ok()?;
        let now = text(listed.current).filter(|now| choosable(now))?;
        let options = listed.options?;
        let options: Vec<Box<RawValue>> = serde_json::from_str(options.get()).ok()?;
        let values = options
            .iter()
            .filter_map(|option| serde_json::from_str::<Choice>(option.get()).ok())
            .filter_map(|choice| {
                let value = text(choice.value).filter(|value| choosable(value))?;
                let name = text(choice.name).map(|name| message(&name));
                let name = name.filter(|name| !name.is_empty());
                Some((value.clone(), name.unwrap_or(value)))
            })
            .take(MAX_VALUES)
            .collect();
        let id = text(listed.id)?;
        Some((text(listed.category)?, Self { id, now, values }))
    }
}

/// The three options that count, the first of each category.
#[derive(Default)]
struct Config {
    model: Option<Item>,
    effort: Option<Item>,
    mode: Option<Item>,
}

impl Config {
    fn read(options: &[Box<RawValue>]) -> Self {
        let mut config = Self::default();
        for (category, item) in options.iter().filter_map(|option| Item::read(option)) {
            let slot = match category.as_str() {
                "model" => &mut config.model,
                "thought_level" => &mut config.effort,
                "mode" => &mut config.mode,
                _ => continue,
            };
            slot.get_or_insert(item);
        }
        config
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Setting {
    id: String,
    now: String,
}

impl From<&Item> for Setting {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.clone(),
            now: item.now.clone(),
        }
    }
}

/// The values the tool itself is set to.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Own {
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
}

/// What is kept of the options. The values that can be chosen are not: the tool judges them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Kept {
    model: Option<Setting>,
    effort: Option<Setting>,
    mode: Option<Setting>,
    /// By the mode's value.
    mode_names: BTreeMap<String, String>,
    /// By model, as far as it was learned.
    efforts: BTreeMap<String, Vec<String>>,
    own: Option<Own>,
    /// A reply listed the options: an effort that is not among them is not offered.
    listed: bool,
    /// A line that was not read may have changed them since they were last listed.
    doubted: bool,
    /// The SHA-256 of the last `Models`.
    models: Option<String>,
    /// The values of a list that came during a `Set` and is still to be told.
    held: Option<Vec<(String, String)>>,
    /// To be said after `Reported`: the effort that was given up.
    given_up: Option<String>,
    change: Option<Change>,
    /// The last `Reported`.
    told: Option<ReportedSettings>,
}

impl Kept {
    fn setting(&self, key: SettingKey) -> Option<&Setting> {
        match key {
            SettingKey::Model => self.model.as_ref(),
            SettingKey::Effort => self.effort.as_ref(),
            SettingKey::Permission => self.mode.as_ref(),
        }
    }

    /// The tool is known to be set to `value`.
    fn is(&self, key: SettingKey, value: &str) -> bool {
        !self.doubted && self.setting(key).is_some_and(|now| now.now == value)
    }

    fn learn(&mut self, model: &str, efforts: impl IntoIterator<Item = String>) {
        if self.efforts.len() >= MAX_VALUES && !self.efforts.contains_key(model) {
            return;
        }
        let efforts = efforts.into_iter().filter(|effort| choosable(effort));
        self.efforts
            .insert(model.into(), efforts.take(MAX_EFFORTS).collect());
    }
}

/// The settings are brought about in this order.
fn after(key: SettingKey) -> Option<SettingKey> {
    match key {
        SettingKey::Model => Some(SettingKey::Effort),
        SettingKey::Effort => Some(SettingKey::Permission),
        SettingKey::Permission => None,
    }
}

impl Session {
    /// Takes over what a reply says of the options and tells the models when they changed.
    /// Returns the efforts that can be chosen now. A reply without options changes nothing.
    fn read_options(&mut self, step: &mut Step, reply: &SessionReply, tell: bool) -> Vec<String> {
        let Some(options) = reply.config_options.as_deref() else {
            return Vec::new();
        };
        let config = Config::read(options);
        let kept = &mut self.state.kept;
        kept.listed = true;
        kept.doubted = false;
        kept.model = config.model.as_ref().map(Setting::from);
        kept.effort = config.effort.as_ref().map(Setting::from);
        kept.mode = config.mode.as_ref().map(Setting::from);
        if let Some(mode) = config.mode {
            kept.mode_names = mode.values.into_iter().collect();
        }
        let offered: Vec<String> = config
            .effort
            .map(|effort| effort.values.into_iter().map(|(value, _)| value).collect())
            .unwrap_or_default();
        if let Some(model) = config.model {
            let none = self.part.no_effort();
            let now = offered.iter().filter(|value| Some(value.as_str()) != none);
            kept.learn(&model.now, now.cloned());
            for (value, _) in &model.values {
                if *value != model.now
                    && let Some(efforts) = self.part.efforts(reply, value)
                {
                    kept.learn(value, efforts);
                }
            }
            if tell {
                kept.held = None;
                self.tell_models(step, model.values);
            } else {
                kept.held = Some(model.values);
            }
        }
        offered
    }

    fn tell_models(&mut self, step: &mut Step, values: Vec<(String, String)>) {
        let kept = &mut self.state.kept;
        let own = kept.own.as_ref().and_then(|own| own.model.as_deref());
        let models: Vec<ChatModel> = values
            .into_iter()
            .map(|(value, label)| ChatModel {
                efforts: kept.efforts.get(&value).cloned().unwrap_or_default(),
                default_effort: None,
                is_default: own == Some(value.as_str()),
                value,
                label,
            })
            .collect();
        // Strings and booleans always serialize.
        let hash = sha256_hex(&serde_json::to_vec(&models).unwrap_or_default());
        if kept.models.as_ref() != Some(&hash) {
            kept.models = Some(hash);
            step.events.push(Event::Models(models));
        }
    }

    /// The reply that opened: what the tool is set to, then what was chosen.
    pub(super) fn configure(&mut self, step: &mut Step, reply: &SessionReply, resumed: bool) {
        if self.part.knows_defaults(resumed) {
            let config = Config::read(reply.config_options.as_deref().unwrap_or_default());
            self.state.kept.own = Some(Own {
                model: config.model.map(|item| item.now),
                effort: config.effort.map(|item| item.now),
                mode: config.mode.map(|item| item.now),
            });
        }
        let offered = self.read_options(step, reply, true);
        self.settle(step, Some(SettingKey::Model), &offered);
    }

    /// The value the conversation has to have, if any.
    fn wanted(&self, key: SettingKey) -> Option<String> {
        let open = &self.state.open;
        // Without a choice, a reopened conversation goes on with what it last had. An empty
        // effort says that there was none, so it is no choice.
        let chosen = |effort: &&String| !effort.is_empty();
        let last = open.conversation.as_ref().map(|_| &open.reported);
        match key {
            SettingKey::Model => open
                .settings
                .model
                .as_ref()
                .or(last.and_then(|last| last.model.as_ref())),
            SettingKey::Effort => open
                .settings
                .effort
                .as_ref()
                .filter(chosen)
                .or(last.and_then(|last| last.effort.as_ref()).filter(chosen)),
            SettingKey::Permission => {
                let now = self.state.kept.mode.as_ref().map(|mode| mode.now.as_str());
                return self.part.mode_wish(open, now).map(str::to_owned);
            }
        }
        .cloned()
    }

    /// Writes the next value that differs, one at a time. With none left the conversation is open.
    fn settle(&mut self, step: &mut Step, from: Option<SettingKey>, offered: &[String]) {
        let mut next = from;
        while let Some(key) = next {
            next = after(key);
            let Some(value) = self.wanted(key) else {
                continue;
            };
            let effort = key == SettingKey::Effort;
            match self.state.kept.setting(key) {
                Some(setting) if setting.now == value => {}
                // An effort the model lacks is not even asked for.
                Some(setting) if !effort || offered.contains(&value) => {
                    let params = json!({
                        "sessionId": self.state.conversation,
                        "configId": setting.id,
                        "value": value,
                    });
                    let pending = Pending::Set { key, value };
                    self.request(step, pending, "session/set_config_option", params);
                    return;
                }
                // Told at the end.
                _ if effort => {}
                _ => {
                    self.fail(step, OpenFailure::OtherSettings);
                    return;
                }
            }
        }
        self.finish_as_chosen(step);
    }

    /// A later set may have changed what an earlier one or the opening reply had, so all that
    /// was chosen is compared with what the tool last said once more.
    fn finish_as_chosen(&mut self, step: &mut Step) {
        for key in [
            SettingKey::Model,
            SettingKey::Effort,
            SettingKey::Permission,
        ] {
            let Some(value) = self.wanted(key) else {
                continue;
            };
            let setting = self.state.kept.setting(key);
            if setting.is_some_and(|setting| setting.now == value) {
                continue;
            }
            if key != SettingKey::Effort {
                self.fail(step, OpenFailure::OtherSettings);
                return;
            }
            self.give_up(&value);
        }
        self.finish_opening(step);
    }

    /// The reply to a value that was set while opening.
    pub(super) fn set_answered(
        &mut self,
        step: &mut Step,
        key: SettingKey,
        value: &str,
        reply: Result<Box<RawValue>, ErrorReply>,
    ) {
        let offered = match reply {
            Ok(result) => self.read_options(step, &SessionReply::read(&result), true),
            Err(_) => Vec::new(),
        };
        // After an error or a reply without options the state is as it was, so the value is not
        // there either.
        let setting = self.state.kept.setting(key);
        let taken = setting.is_some_and(|setting| setting.now == value);
        if taken || key == SettingKey::Effort {
            self.settle(step, after(key), &offered);
        } else {
            self.fail(step, OpenFailure::OtherSettings);
        }
    }

    /// The efforts differ from model to model, so the conversation goes on without the one asked
    /// for.
    fn give_up(&mut self, value: &str) {
        let value = message(value);
        self.state.kept.given_up = match &self.state.kept.effort {
            Some(effort) => Some(format!(
                "이 모델은 추론 수준 {value}을(를) 제공하지 않아 {}(으)로 이어 갑니다.",
                effort.now
            )),
            // Asking for no effort loses nothing.
            None if Some(value.as_str()) == self.part.no_effort() => None,
            None => Some(format!(
                "이 모델은 추론 수준을 고를 수 없어 {value} 없이 이어 갑니다."
            )),
        };
    }

    /// Said on every opening: the daemon drops the earlier permission with a new generation.
    pub(super) fn report(&mut self, step: &mut Step) {
        let reported = self.current();
        self.state.kept.told = Some(reported.clone());
        step.events.push(Event::Reported(reported));
        if let Some(text) = self.state.kept.given_up.take() {
            self.notice(step, NoticeCode::Tool, text);
        }
    }

    /// What the tool is set to, as it is reported.
    fn current(&self) -> ReportedSettings {
        let kept = &self.state.kept;
        let mode = kept.mode.as_ref().map(|mode| {
            let name = kept.mode_names.get(&mode.now).unwrap_or(&mode.now);
            (mode.now.as_str(), name.as_str())
        });
        ReportedSettings {
            model: kept.model.as_ref().map(|model| model.now.clone()),
            // Empty: the model has none. `None` would leave the earlier one on record.
            effort: kept
                .effort
                .as_ref()
                .map(|effort| effort.now.clone())
                .or_else(|| kept.listed.then(String::new)),
            permission: Some(self.part.permission(&self.state.open, mode)),
        }
    }
}
