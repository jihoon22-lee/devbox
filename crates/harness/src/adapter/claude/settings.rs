//! What changes on an open tool: a `Set`, one line at a time, and what the tool changes by itself.

use super::open::{commands, effort_text, permission};
use super::wire::{self, Settings};
use super::{Pending, Session, message};
use crate::adapter::{Event, Step, WriteKind};
use crate::model::{ReportedSettings, SettingKey};
use serde_json::{Value, json};

const CHANGED_SETTINGS: &str = "이 폴더의 Claude Code 설정이 새로 생겼거나 바뀌어 지금은 바꿀 수 \
                                없습니다. 대화를 다시 열면 바꿀 수 있습니다.";

impl Pending {
    /// The key of the `Set` this message is part of.
    pub(super) fn sets(&self) -> Option<SettingKey> {
        self.of_set().map(|(key, _)| key)
    }

    /// The `Set` this message is part of: what was asked for.
    fn of_set(&self) -> Option<(SettingKey, Option<&String>)> {
        match self {
            Self::LookModel => Some((SettingKey::Model, None)),
            Self::SetModel { asked, .. } | Self::ModelRead { asked, .. } => {
                Some((SettingKey::Model, asked.as_ref()))
            }
            Self::LookEffort { value }
            | Self::ApplyEffort { value }
            | Self::EffortRead { value } => Some((SettingKey::Effort, value.as_ref())),
            Self::LookPermission(mode) | Self::AsksThen(mode) | Self::SetMode(mode) => {
                Some((SettingKey::Permission, Some(mode)))
            }
            Self::Start
            | Self::Check
            | Self::Settings
            | Self::Asks
            | Self::Model
            | Self::Mode(_)
            | Self::Context(_)
            | Self::Work(_)
            | Self::EndWork(_)
            | Self::Interrupt { .. }
            | Self::Gap { .. }
            | Self::Stop => None,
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

    /// Lines are missing, and the answer to a `Set` may be one of them: it starts again, with the
    /// look at the files of the folder. An answer that still comes belongs to nothing. After
    /// `Close` nothing is sent, and the end of the tool ends the `Set`.
    pub(super) fn set_again(&mut self, step: &mut Step) {
        if self.0.closing {
            return;
        }
        let sets = self.0.pending.values().filter_map(Pending::of_set);
        let sets: Vec<_> = sets.map(|(key, value)| (key, value.cloned())).collect();
        self.0.pending.retain(|_, pending| pending.sets().is_none());
        for (key, value) in sets {
            // Once: when the answer itself is the line that is too long, it would never end.
            if self.0.restarted.contains(&key) {
                refuse(step, key, "");
                self.end_of_set(step, key);
            } else {
                self.0.restarted.push(key);
                self.set(step, key, value);
            }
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
    fn let_in(&self, step: &mut Step, key: SettingKey, body: &str) -> bool {
        let settings: Settings = serde_json::from_str(body).unwrap_or_default();
        let Some(sources) = &settings.sources else {
            refuse(step, key, "");
            return false;
        };
        let has = |name: &str| {
            let mut sources = sources.iter();
            sources.any(|source| source.source.as_deref() == Some(name))
        };
        let (project, local) = (has("projectSettings"), has("localSettings"));
        // One kind stands for several files, so the content is compared too.
        let changed = match &self.0.folder_digest {
            Some(digest) => {
                project != self.0.project_settings
                    || local != self.0.local_settings
                    || *digest != wire::folder_digest(body)
            }
            None => project && !self.0.project_settings || local && !self.0.local_settings,
        };
        if changed {
            refuse(step, key, CHANGED_SETTINGS);
        }
        !changed
    }

    /// What was held of `key` is told when the `Set` ended without an answer that says what holds
    /// now. After the refusal: told before, the value asked for would end the `Set`.
    pub(super) fn end_of_set(&mut self, step: &mut Step, key: SettingKey) {
        if self.0.pending.values().any(|p| p.sets() == Some(key)) {
            return;
        }
        self.0.restarted.retain(|restarted| *restarted != key);
        let (model, mode) = match key {
            SettingKey::Model => (self.0.held_model.take(), None),
            SettingKey::Permission => (None, self.0.held_mode.take()),
            SettingKey::Effort => (None, None),
        };
        // The last look at the settings may name no model.
        let answered = |event: &Event| match (event, key) {
            (Event::Reported(told), SettingKey::Model) => told.model.is_some(),
            (Event::Reported(told), SettingKey::Permission) => told.permission.is_some(),
            _ => false,
        };
        if !step.events.iter().any(answered) {
            self.tell_changed(step, model, mode);
        }
    }

    /// The values that differ from what was last told.
    pub(super) fn tell_changed(
        &mut self,
        step: &mut Step,
        model: Option<String>,
        mode: Option<String>,
    ) {
        let model = model.filter(|model| self.0.model.as_ref() != Some(model));
        let mode = mode.filter(|mode| self.0.mode.as_ref() != Some(mode));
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

    pub(super) fn setting(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Option<&str>, String>,
    ) {
        let Some(key) = pending.sets() else {
            return;
        };
        self.answered(step, key, pending, reply);
        self.end_of_set(step, key);
    }

    fn answered(
        &mut self,
        step: &mut Step,
        key: SettingKey,
        pending: Pending,
        reply: Result<Option<&str>, String>,
    ) {
        let body = match reply {
            Ok(body) => body.unwrap_or("{}"),
            Err(error) => return refuse(step, key, message(&error)),
        };
        let settings = || serde_json::from_str::<Settings>(body).unwrap_or_default();
        // After `Close` nothing new goes out: neither the change nor the look at what came of it.
        let last = matches!(
            pending,
            Pending::ModelRead { .. } | Pending::EffortRead { .. } | Pending::SetMode(_)
        );
        if !last && self.0.closing {
            // A value the tool has just taken stays chosen: the end of the tool ends the `Set`.
            let taken = matches!(
                pending,
                Pending::SetModel { .. } | Pending::ApplyEffort { .. }
            );
            if !taken {
                refuse(step, key, "");
            }
            return;
        }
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
                if self.let_in(step, key, body) {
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
                if self.let_in(step, key, body) {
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
                    // A pick that was answered is newer than the approval of a plan.
                    self.0.plan_approved = false;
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
            | Pending::Context(_)
            | Pending::Work(_)
            | Pending::EndWork(_)
            | Pending::Interrupt { .. }
            | Pending::Gap { .. }
            | Pending::Stop => {}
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

    /// `init` and `status`: what differs from what was last told. While a `Set` of the key waits
    /// it is held, so that it cannot end the `Set` before the answer does.
    pub(super) fn changed(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Changed>() else {
            return;
        };
        let init = line.subtype.as_deref() == Some("init");
        let mut model = said.model.filter(|_| init);
        let mut mode = said.permission_mode;
        let setting = |key| (self.0.pending.values()).any(|pending| pending.sets() == Some(key));
        let (model_set, mode_set) = (setting(SettingKey::Model), setting(SettingKey::Permission));
        if model_set {
            self.0.held_model = model.take().or(self.0.held_model.take());
        }
        if mode_set {
            self.0.held_mode = mode.take().or(self.0.held_mode.take());
        }
        self.tell_changed(step, model, mode);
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
