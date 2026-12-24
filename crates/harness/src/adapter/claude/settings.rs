//! What changes on an open tool: a `Set`, one line at a time, and what the tool changes by itself.

use super::open::{commands, effort_text, permission};
use super::wire::{self, Settings};
use super::{Pending, Session, message};
use crate::adapter::{Event, Step, WriteKind};
use crate::model::{ReportedSettings, SettingKey};
use serde_json::{Value, json};

const NEW_SETTINGS: &str = "이 폴더에 Claude Code 설정이 새로 생겨 지금은 바꿀 수 없습니다. 대화를 다시 열 때 \
                            그 설정을 쓸지 묻습니다.";

impl Pending {
    /// The `Set` this message is part of.
    pub(super) fn sets(&self) -> Option<SettingKey> {
        match self {
            Self::LookModel | Self::SetModel { .. } | Self::ModelRead { .. } => {
                Some(SettingKey::Model)
            }
            Self::LookEffort { .. } | Self::ApplyEffort { .. } | Self::EffortRead { .. } => {
                Some(SettingKey::Effort)
            }
            Self::LookPermission(_) | Self::AsksThen(_) | Self::SetMode(_) => {
                Some(SettingKey::Permission)
            }
            Self::Start
            | Self::Check
            | Self::Settings
            | Self::Asks
            | Self::Model
            | Self::Mode(_)
            | Self::Context
            | Self::Interrupt { .. } => None,
        }
    }
}

fn refuse(step: &mut Step, key: SettingKey, message: impl Into<String>) {
    step.events.push(Event::SettingRefused {
        key,
        message: message.into(),
    });
}

impl Session {
    pub(super) fn set(&mut self, step: &mut Step, key: SettingKey, value: Option<String>) {
        match (key, value) {
            (SettingKey::Model, Some(model)) => self.set_model(step, Some(model.clone()), model),
            (SettingKey::Model, None) => self.look(step, Pending::LookModel),
            (SettingKey::Effort, value) => self.look(step, Pending::LookEffort { value }),
            (SettingKey::Permission, Some(mode)) if self.0.asked_plan => self.switch(step, mode),
            (SettingKey::Permission, Some(mode)) => self.look(step, Pending::LookPermission(mode)),
            // Only by opening the tool again.
            (SettingKey::Permission, None) => refuse(step, key, ""),
        }
    }

    fn send(&mut self, step: &mut Step, pending: Pending, request: Value) {
        if let Some(key) = pending.sets() {
            self.ask(step, pending, WriteKind::Setting(key), request);
        }
    }

    /// Asked only after the answer before it: sent together, this one is answered first and
    /// tells the old values.
    fn look(&mut self, step: &mut Step, pending: Pending) {
        self.send(step, pending, json!({"subtype": "get_settings"}));
    }

    fn set_model(&mut self, step: &mut Step, asked: Option<String>, sent: String) {
        let request = json!({"subtype": "set_model", "model": sent});
        self.send(step, Pending::SetModel { asked, sent }, request);
    }

    fn switch(&mut self, step: &mut Step, mode: String) {
        let request = json!({"subtype": "set_permission_mode", "mode": mode});
        self.send(step, Pending::SetMode(mode), request);
    }

    /// `apply_flag_settings` reads every settings file again, so hooks and rules that came to
    /// the folder since the opening would start to work. `get_settings` turns nothing on and
    /// tells the files there are now.
    fn let_in(&self, step: &mut Step, key: SettingKey, settings: &Settings) -> bool {
        let Some(sources) = &settings.sources else {
            refuse(step, key, "");
            return false;
        };
        let new = sources.iter().any(|source| match source.source.as_deref() {
            Some("projectSettings") => !self.0.project_settings,
            Some("localSettings") => !self.0.local_settings,
            _ => false,
        });
        if new {
            refuse(step, key, NEW_SETTINGS);
        }
        !new
    }

    pub(super) fn setting(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Option<&str>, String>,
    ) {
        let Some(key) = pending.sets() else {
            return;
        };
        let body = match reply {
            Ok(body) => body.unwrap_or("{}"),
            Err(error) => return refuse(step, key, message(&error)),
        };
        let settings = || serde_json::from_str::<Settings>(body).unwrap_or_default();
        match pending {
            Pending::LookModel => {
                let effective = settings().effective.and_then(|effective| effective.model);
                self.set_model(step, None, effective.unwrap_or_else(|| "default".into()));
            }
            Pending::SetModel { asked, sent } => {
                let answer: wire::ModelSet = serde_json::from_str(body).unwrap_or_default();
                let resolved = answer.model;
                if let Some(resolved) = &resolved {
                    self.0.named = Some((sent, resolved.clone()));
                }
                self.look(step, Pending::ModelRead { asked, resolved });
            }
            Pending::ModelRead { asked, resolved } => {
                let applied = settings().applied.unwrap_or_default();
                let held = match &asked {
                    Some(_) => applied.model.is_some() && applied.model == resolved,
                    None => applied.model.is_some(),
                };
                let name = applied.model.as_deref().map(|model| self.name_of(model));
                let model = asked.filter(|_| held).or(name);
                self.tell_model(step, applied, model);
                if !held {
                    refuse(step, key, "");
                }
            }
            Pending::LookEffort { value } => {
                if self.let_in(step, key, &settings()) {
                    let request = json!({
                        "subtype": "apply_flag_settings",
                        "settings": {"effortLevel": value},
                    });
                    self.send(step, Pending::ApplyEffort { value }, request);
                }
            }
            Pending::ApplyEffort { value } => self.look(step, Pending::EffortRead { value }),
            Pending::EffortRead { value } => {
                let applied = settings().applied.unwrap_or_default();
                let now = applied.effort.clone();
                let name = applied.model.as_deref().map(|model| self.name_of(model));
                self.tell_model(step, applied, name);
                if let Some(value) = value
                    && now.as_ref() != Some(&value)
                {
                    refuse(step, key, effort_text(&value, now.as_deref()));
                }
            }
            Pending::LookPermission(mode) => {
                if self.let_in(step, key, &settings()) {
                    let request = json!({
                        "subtype": "apply_flag_settings",
                        "settings": {"useAutoModeDuringPlan": false},
                    });
                    self.send(step, Pending::AsksThen(mode), request);
                }
            }
            Pending::AsksThen(mode) => {
                self.0.asked_plan = true;
                self.switch(step, mode);
            }
            Pending::SetMode(sent) => {
                let answer: wire::ModeSet = serde_json::from_str(body).unwrap_or_default();
                let held = answer.mode.as_ref() == Some(&sent);
                if let Some(mode) = answer.mode {
                    step.events.push(Event::Reported(ReportedSettings {
                        permission: Some(permission(&mode)),
                        ..ReportedSettings::default()
                    }));
                    self.0.mode = Some(mode);
                    self.heard_mode();
                }
                if !held {
                    refuse(step, key, "");
                }
            }
            // Questions of the opening.
            Pending::Start
            | Pending::Check
            | Pending::Settings
            | Pending::Asks
            | Pending::Model
            | Pending::Mode(_)
            | Pending::Context
            | Pending::Interrupt { .. } => {}
        }
    }

    /// Both values even when they did not change: the daemon waits for them.
    fn tell_model(&mut self, step: &mut Step, applied: wire::Applied, model: Option<String>) {
        let effort = message(applied.effort.as_deref().unwrap_or_default());
        self.0.model = applied.model.or(self.0.model.take());
        step.events.push(Event::Reported(ReportedSettings {
            model,
            effort: Some(effort),
            permission: None,
        }));
    }

    /// `init` and `status`: what differs from what was last told, unless a `Set` of it is on its
    /// way and will tell.
    pub(super) fn changed(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Changed>() else {
            return;
        };
        let init = line.subtype.as_deref() == Some("init");
        let setting = |key| (self.0.pending.values()).any(|pending| pending.sets() == Some(key));
        let model = said
            .model
            .filter(|_| init && !setting(SettingKey::Model))
            .filter(|model| self.0.model.as_ref() != Some(model));
        let mode = said
            .permission_mode
            .filter(|_| !setting(SettingKey::Permission))
            .filter(|mode| self.0.mode.as_ref() != Some(mode));
        if model.is_none() && mode.is_none() {
            return;
        }
        let told = ReportedSettings {
            model: model.as_deref().map(|model| self.name_of(model)),
            effort: None,
            permission: mode.as_deref().map(permission),
        };
        self.0.model = model.or(self.0.model.take());
        self.0.mode = mode.clone().or(self.0.mode.take());
        self.heard_mode();
        step.events.push(Event::Reported(told));
        if let Some(mode) = mode {
            self.chose_by_plan(step, &mode);
        }
    }

    pub(super) fn commands_changed(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let changed: Option<wire::CommandsChanged> = line.read();
        let Some(listed) = changed.and_then(|changed| changed.commands) else {
            return;
        };
        self.0.commands = commands(&listed);
        // Before `Opened` they go out with it.
        if self.is_open() {
            step.events.push(Event::Commands(self.0.commands.clone()));
        }
    }
}
