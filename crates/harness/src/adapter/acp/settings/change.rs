//! Changing a setting of the open conversation, by the user or by the tool itself.

use super::{SessionReply, choosable};
use crate::adapter::acp::wire::{self, ErrorReply};
use crate::adapter::acp::{Pending, Phase, Session, message, model_key};
use crate::adapter::{Event, Step, WriteKind};
use crate::model::{Applies, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

const ABSENT: &str = "지금 모델에서는 고를 수 없습니다.";
const UNKNOWN: &str = "이 도구는 기본값을 알려 주지 않습니다. 목록에서 고르세요.";
const NOT_USED: &str = "도구가 고른 값을 쓰지 않습니다.";

/// The `Set` that is under way.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Change {
    #[serde(default)]
    request: u64,
    #[serde(default)]
    write: u64,
    #[serde(default = "model_key")]
    key: SettingKey,
    /// What was asked for. `None`: the tool's own value.
    #[serde(default)]
    asked: Option<String>,
    /// The value the tool is set to for it.
    #[serde(default)]
    value: String,
    /// This is the effort that goes after a new model, and no longer what was asked.
    #[serde(default)]
    follows: bool,
    /// Of such a follow-up: the model asked for, and the one chosen before it.
    #[serde(default)]
    model: String,
    #[serde(default)]
    before: Option<String>,
    /// Sent a second time, because the first reply may be lost.
    #[serde(default)]
    again: bool,
}

impl Session {
    /// The value the tool has when the user chose none, when it is known.
    fn own(&self, key: SettingKey) -> Option<String> {
        let own = self.state.kept.own.as_ref();
        match key {
            SettingKey::Model => own?.model.clone(),
            SettingKey::Effort => {
                (self.part.no_effort().map(str::to_owned)).or_else(|| own?.effort.clone())
            }
            SettingKey::Permission => own?.mode.clone(),
        }
    }

    /// One value of the open conversation. It ends with a `Reported` or a `SettingRefused`.
    pub(in crate::adapter::acp) fn set(
        &mut self,
        step: &mut Step,
        key: SettingKey,
        asked: Option<String>,
    ) {
        let refused = |message: &str| Event::SettingRefused {
            key,
            message: message.into(),
        };
        if self.state.phase != Phase::Opened {
            step.events.push(refused(""));
            return;
        }
        if let Some(why) = self.part.fixed(&self.state.open, key) {
            step.events.push(refused(why));
            return;
        }
        let Some(setting) = self.state.kept.setting(key).cloned() else {
            step.events.push(refused(ABSENT));
            return;
        };
        let Some(value) = asked.clone().or_else(|| self.own(key)) else {
            step.events.push(refused(UNKNOWN));
            return;
        };
        let change = Change {
            request: 0,
            write: 0,
            key,
            asked,
            value,
            follows: false,
            model: String::new(),
            before: None,
            again: false,
        };
        if self.state.kept.is(key, &change.value) {
            let model = self.state.kept.model.as_ref();
            let known = model.and_then(|model| self.state.kept.efforts.get(&model.now));
            let offered = known.cloned().unwrap_or_default();
            self.confirmed(step, change, &offered);
        } else {
            self.send_change(step, change, &setting.id);
        }
    }

    /// A line that was not read may have changed a setting.
    pub(in crate::adapter::acp) fn distrust(&mut self) {
        self.state.kept.doubted = true;
    }

    /// The reply to the `Set` that waits may be lost. It is sent once more, as a value is the
    /// same when it is set twice, and only the second reply counts.
    pub(in crate::adapter::acp) fn change_again(&mut self, step: &mut Step) {
        let change = self.state.kept.change.clone();
        let Some(mut change) = change.filter(|change| !change.again) else {
            return;
        };
        let setting = self.state.kept.setting(change.key).cloned();
        if let Some(setting) = setting.filter(|_| !self.state.turns.closing) {
            self.state.pending.remove(&change.request);
            self.state.writes.wrote(change.write);
            change.again = true;
            self.send_change(step, change, &setting.id);
        }
    }

    /// The `Set` that waits gets no reply any more.
    pub(in crate::adapter::acp) fn abandon_change(&mut self, step: &mut Step) {
        if let Some(change) = self.state.kept.change.take() {
            self.state.pending.remove(&change.request);
            step.events.push(Event::SettingRefused {
                key: change.key,
                message: String::new(),
            });
        }
    }

    fn send_change(&mut self, step: &mut Step, mut change: Change, id: &str) {
        let params = json!({
            "sessionId": self.state.conversation,
            "configId": id,
            "value": change.value,
        });
        self.state.last_request += 1;
        change.request = self.state.last_request;
        self.state.pending.insert(change.request, Pending::Change);
        let line = wire::request(change.request, "session/set_config_option", &params);
        // The effort that follows is written once more, as the protocol's own lines are.
        let kind = if change.follows {
            WriteKind::Protocol {
                again: line.clone(),
            }
        } else {
            WriteKind::Setting(change.key)
        };
        self.state.writes.push(step, kind, line);
        change.write = step.writes.last().map_or(0, |write| write.id);
        self.state.kept.change = Some(change);
    }

    /// The tool has the value, so it is chosen. A new model is given the chosen effort next.
    fn confirmed(&mut self, step: &mut Step, change: Change, offered: &[String]) {
        // A permission the tool only takes when it starts stays as it was started with.
        let value = change.asked.as_deref();
        let kept = self.part.applies(change.key, value) == Applies::Reopen;
        let settings = &mut self.state.open.settings;
        let before = settings.model.clone();
        match change.key {
            _ if kept => {}
            SettingKey::Model => settings.model = change.asked,
            SettingKey::Effort => settings.effort = change.asked,
            SettingKey::Permission => settings.permission = change.asked,
        }
        let chosen = settings.effort.clone().filter(|effort| !effort.is_empty());
        if change.key == SettingKey::Model
            && let Some(effort) = chosen
        {
            match self.state.kept.effort.clone() {
                Some(setting) if setting.now == effort => {}
                Some(setting)
                    if offered.contains(&effort)
                        || Some(effort.as_str()) == self.part.no_effort() =>
                {
                    let follow = Change {
                        key: SettingKey::Effort,
                        asked: None,
                        value: effort,
                        follows: true,
                        model: change.value,
                        before,
                        again: false,
                        ..change
                    };
                    self.send_change(step, follow, &setting.id);
                    return;
                }
                _ => self.give_up(&effort),
            }
        }
        self.end_change(step);
        self.report(step);
    }

    /// The `Set` is over, so the list that was held back for it is told.
    fn end_change(&mut self, step: &mut Step) {
        self.state.kept.change = None;
        if let Some(values) = self.state.kept.held.take() {
            self.tell_models(step, values);
        }
    }

    /// The reply to the value that was set. It is taken only if the reply lists it.
    pub(in crate::adapter::acp) fn changed(
        &mut self,
        step: &mut Step,
        reply: Result<Box<RawValue>, ErrorReply>,
    ) {
        let Some(change) = self.state.kept.change.clone() else {
            return;
        };
        // What was answered did arrive, whatever is said of the write later.
        self.state.writes.wrote(change.write);
        let (offered, error) = match reply {
            Ok(result) => {
                let reply = SessionReply::read(&result);
                (self.read_options(step, &reply, true), None)
            }
            Err(error) => (Vec::new(), Some(message(&error.message))),
        };
        let taken = self.state.kept.is(change.key, &change.value);
        if change.follows {
            let model = self.state.kept.model.as_ref();
            let left = model.is_none_or(|model| model.now != change.model);
            self.end_change(step);
            if left {
                self.state.open.settings.model = change.before;
                step.events.push(Event::SettingRefused {
                    key: SettingKey::Model,
                    message: NOT_USED.into(),
                });
            } else if !taken {
                // Not a refusal: what was asked for is set.
                self.give_up(&change.value);
            }
            self.report(step);
        } else if let Some(error) = error {
            self.refuse_change(step, change.key, error);
        } else if !taken {
            self.refuse_change(step, change.key, NOT_USED.into());
        } else {
            self.confirmed(step, change, &offered);
        }
    }

    fn refuse_change(&mut self, step: &mut Step, key: SettingKey, message: String) {
        self.end_change(step);
        step.events.push(Event::SettingRefused { key, message });
        self.report_changes(step);
    }

    /// The set written as `write` did not arrive. `false` when it is another write.
    pub(in crate::adapter::acp) fn change_lost(&mut self, step: &mut Step, write: u64) -> bool {
        let change = self.state.kept.change.clone();
        let Some(mut change) = change.filter(|change| change.write == write) else {
            return false;
        };
        let before = step.writes.len();
        self.state.writes.not_written(write, step);
        match step.writes.get(before) {
            Some(again) => {
                change.write = again.id;
                self.state.kept.change = Some(change);
                return true;
            }
            None => {
                self.state.pending.remove(&change.request);
                self.end_change(step);
            }
        }
        if change.follows {
            self.give_up(&change.value);
            self.report(step);
        } else {
            self.report_changes(step);
        }
        true
    }

    /// What the tool says it is set to now. While a `Set` is under way it is only read.
    pub(in crate::adapter::acp) fn options_changed(
        &mut self,
        step: &mut Step,
        options: Vec<Box<RawValue>>,
    ) {
        let reply = SessionReply {
            session_id: None,
            config_options: Some(options),
            models: None,
        };
        let tell = self.state.kept.change.is_none();
        self.read_options(step, &reply, tell);
        self.report_changes(step);
    }

    pub(in crate::adapter::acp) fn mode_changed(&mut self, step: &mut Step, value: String) {
        if let Some(mode) = &mut self.state.kept.mode
            && choosable(&value)
        {
            mode.now = value;
        }
        self.report_changes(step);
    }

    /// `Reported`, when it is not what was last told and nothing is under way.
    fn report_changes(&mut self, step: &mut Step) {
        if self.state.phase == Phase::Opened
            && self.state.kept.change.is_none()
            && self.state.kept.told.as_ref() != Some(&self.current())
        {
            self.report(step);
        }
    }
}
