//! The chosen settings of a conversation and how a change reaches its tool: with the next
//! instruction, by a `Set` of its own, or by opening the tool again. What the tool does not have
//! yet has a row in `ChatRecord.pending`, and no instruction goes out over one.

use super::{
    actor::{ActorMessage, Ask, Sends},
    model::*,
    next::PendingSetting,
    reopen::ReopenFor,
    requests::same_generation,
    store::{self as chats, ChatRow},
    submit::Refusal,
    trust::end_question,
    wire::{ChatConversation, ChatPending, ConfigureChat, PendingState, SettingChange},
};
use crate::{
    model::{AgentsError, GetAgent},
    reserve::named_tool,
    service::{AgentsService, Result, now_ms},
};
use devbox_harness::{
    adapter::{Command, Tool},
    model::{Applies, ChosenSettings, PermissionChoice, ReportedSettings, SettingKey},
};
use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const KEYS: [SettingKey; 3] = [
    SettingKey::Model,
    SettingKey::Effort,
    SettingKey::Permission,
];

/// A changed setting that has not reached the tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRow {
    #[serde(flatten)]
    pub shown: ChatPending,
    /// The chosen value the tool has now. `None` is its own setting.
    #[serde(default)]
    pub before: Option<String>,
    /// Its `Set` could not be written once and goes out for the last time.
    #[serde(default)]
    pub unwritten: bool,
    /// The tool was to be opened for it and nobody has answered for its folder, so it waits for
    /// the user. The queue shows as stopped for `Trust` as long as nothing else stops it.
    #[serde(default)]
    pub asks_trust: bool,
}

/// The `Set` whose answer is waited for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedSetting {
    pub key: SettingKey,
    pub value: Option<String>,
    pub at_ms: i64,
}

fn chosen(settings: &ChosenSettings, key: SettingKey) -> &Option<String> {
    match key {
        SettingKey::Model => &settings.model,
        SettingKey::Effort => &settings.effort,
        SettingKey::Permission => &settings.permission,
    }
}

fn choose(settings: &mut ChosenSettings, key: SettingKey, value: Option<String>) {
    match key {
        SettingKey::Model => settings.model = value,
        SettingKey::Effort => settings.effort = value,
        SettingKey::Permission => settings.permission = value,
    }
}

/// `None` for a tool this version does not know.
fn applies(record: &ChatRecord, key: SettingKey, value: Option<&str>) -> Option<Applies> {
    named_tool(&record.tool).map(|tool| tool.applies(key, value))
}

/// Whether `row` waits to be sent in the way `how`.
fn waits(record: &ChatRecord, row: &PendingRow, how: Applies) -> bool {
    let row = &row.shown;
    row.state == PendingState::Waiting
        && applies(record, row.key, row.value.as_deref()) == Some(how)
}

/// What is chosen but not in use yet, for `next_step`. The files of the folder are opened with
/// anew like a setting.
pub(crate) fn setting(record: &ChatRecord) -> Option<PendingSetting> {
    let rows = &record.pending;
    let any = |how| {
        rows.iter()
            .any(|row| waits(record, row, how) && !row.asks_trust)
    };
    if held(record) {
        Some(PendingSetting::Held)
    } else if record.asked.is_some() {
        Some(PendingSetting::Asked)
    } else if any(Applies::Reopen) || record.folder_changed {
        Some(PendingSetting::Reopen)
    } else if asks_trust(record) {
        Some(PendingSetting::Held)
    } else if any(Applies::ByItself) {
        Some(PendingSetting::ByItself)
    } else {
        // One that nobody can say how to send holds the rest.
        (!rows.is_empty()).then_some(PendingSetting::Held)
    }
}

/// Whether a change waits for the user.
pub(super) fn held(record: &ChatRecord) -> bool {
    use PendingState::{Confirm, Refused};
    let mut rows = record.pending.iter();
    rows.any(|row| matches!(row.shown.state, Refused | Confirm))
}

/// Whether a change waits for the user's answer about the folder.
pub(crate) fn asks_trust(record: &ChatRecord) -> bool {
    record.pending.iter().any(|row| row.asks_trust)
}

/// The user has answered: what waited for it has the tool opened now.
pub(super) fn trusted(record: &mut ChatRecord) {
    for row in &mut record.pending {
        row.asks_trust = false;
    }
}

/// Takes out the rows with nothing left to send.
fn tidy(record: &mut ChatRecord) {
    let out = record.asked.as_ref().map(|asked| asked.key);
    let mut rows = std::mem::take(&mut record.pending);
    rows.retain(|PendingRow { shown, before, .. }| {
        let how = applies(record, shown.key, shown.value.as_deref());
        shown.state == PendingState::Refused
            || out == Some(shown.key)
            || (shown.value != *before && how != Some(Applies::WithInstruction))
    });
    record.pending = rows;
}

fn unpick(record: &mut ChatRecord, key: SettingKey) {
    record.picked.retain(|picked| *picked != key);
}

fn wait(row: &mut PendingRow, at_ms: i64) {
    row.shown.state = PendingState::Waiting;
    row.shown.at_ms = at_ms;
}

fn waiting(
    key: SettingKey,
    value: Option<String>,
    before: Option<String>,
    at_ms: i64,
) -> PendingRow {
    PendingRow {
        shown: ChatPending {
            key,
            value,
            state: PendingState::Waiting,
            message: None,
            at_ms,
        },
        before,
        unwritten: false,
        asks_trust: false,
    }
}

/// Chooses `value`. A tool that is off gets it when it is opened, so nothing waits then.
pub(super) fn change(record: &mut ChatRecord, key: SettingKey, value: Option<String>, at_ms: i64) {
    let earlier = record.pending.iter().position(|row| row.shown.key == key);
    let earlier = earlier.map(|at| record.pending.remove(at).before);
    let before = earlier.unwrap_or_else(|| chosen(&record.chosen, key).clone());
    choose(&mut record.chosen, key, value.clone());
    record.settings_version += 1;
    unpick(record, key);
    record.picked.push(key);
    if matches!(record.process, ChatProcess::Off | ChatProcess::Unknown) {
        return;
    }
    let mut row = waiting(key, value, before, at_ms);
    let out = record.asked.as_ref();
    if let Some(asked) = out.filter(|asked| asked.key == key && asked.value == row.shown.value) {
        (row.shown.state, row.shown.at_ms) = (PendingState::Asked, asked.at_ms);
    }
    record.pending.push(row);
    tidy(record);
}

/// Stores the next `Set` as on its way.
pub(super) fn ask(record: &mut ChatRecord, at_ms: i64) -> Option<Command> {
    let mut rows = record.pending.iter();
    let at = rows.position(|row| waits(record, row, Applies::ByItself))?;
    let row = &mut record.pending[at].shown;
    (row.state, row.at_ms) = (PendingState::Asked, at_ms);
    let (key, value) = (row.key, row.value.clone());
    record.asked = Some(AskedSetting {
        key,
        value: value.clone(),
        at_ms,
    });
    Some(Command::Set { key, value })
}

/// What the tool says it uses ends the `Set` that asked for it. Any other value refuses nothing.
pub(super) fn reported(record: &mut ChatRecord, said: &ReportedSettings, at_ms: i64) {
    let settled = |asked: &mut AskedSetting| said.settles(asked.key, asked.value.as_deref());
    let Some(asked) = record.asked.take_if(settled) else {
        return;
    };
    if chosen(&record.chosen, asked.key) == &asked.value {
        unpick(record, asked.key);
    }
    if let Some(row) = row_of(record, asked.key) {
        wait(row, at_ms);
        row.before = asked.value;
        row.unwritten = false;
    }
    tidy(record);
}

fn row_of(record: &mut ChatRecord, key: SettingKey) -> Option<&mut PendingRow> {
    record.pending.iter_mut().find(|row| row.shown.key == key)
}

/// The `Set` of `key` certainly did not reach the tool, so it goes out again. Once: a tool that
/// closed its input takes nothing, and the next write would follow this one without an end.
pub(super) fn not_set(record: &mut ChatRecord, key: SettingKey, at_ms: i64) {
    let Some(asked) = record.asked.clone().filter(|asked| asked.key == key) else {
        return;
    };
    let again = |row: &&mut PendingRow| row.unwritten && row.shown.value == asked.value;
    if row_of(record, key).filter(again).is_some() {
        return refused(record, key, String::new(), at_ms);
    }
    record.asked = None;
    if let Some(row) = row_of(record, key) {
        wait(row, at_ms);
        row.unwritten = row.shown.value == asked.value;
    }
    tidy(record);
}

/// The tool does not take the value. Kept as chosen, the next opening would be refused too.
pub(super) fn refused(record: &mut ChatRecord, key: SettingKey, message: String, at_ms: i64) {
    let Some(asked) = record.asked.take_if(|asked| asked.key == key) else {
        return;
    };
    // One that was changed meanwhile is sent instead.
    let still = |row: &&mut PendingRow| row.shown.value == asked.value;
    if let Some(row) = row_of(record, key).filter(still) {
        row.shown.state = PendingState::Refused;
        row.shown.message = Some(message).filter(|message| !message.is_empty());
        row.shown.at_ms = at_ms;
        let before = row.before.clone();
        choose(&mut record.chosen, key, before);
        record.settings_version += 1;
        unpick(record, key);
    }
    tidy(record);
}

/// The user's answer to a request changed the setting in the tool. What the user picked since the
/// instruction went out stays, also where nothing had to wait: the answer can allow more.
pub(super) fn chose(record: &mut ChatRecord, key: SettingKey, value: Option<String>, at_ms: i64) {
    let waits = |row: &mut PendingRow| row.shown.state != PendingState::Refused;
    let later = record.picked.contains(&key) || row_of(record, key).is_some_and(waits);
    if !later {
        choose(&mut record.chosen, key, value.clone());
    }
    if let Some(row) = row_of(record, key) {
        row.before = value;
    } else if later {
        let kept = chosen(&record.chosen, key).clone();
        record.pending.push(waiting(key, kept, value, at_ms));
    }
    record.settings_version += 1;
    tidy(record);
}

/// The tool was opened with `opening`: what was chosen since still has to reach it.
pub(super) fn opened(record: &mut ChatRecord, at_ms: i64) {
    record.carried = Some(record.opening.clone());
    for key in KEYS {
        let value = chosen(&record.chosen, key).clone();
        let before = chosen(&record.opening, key).clone();
        if value == before {
            // The opening took along what was changed before it.
            let refused = |row: &PendingRow| row.shown.state == PendingState::Refused;
            let rows = &mut record.pending;
            rows.retain(|row| row.shown.key != key || refused(row));
            continue;
        }
        if let Some(row) = row_of(record, key).filter(|row| row.shown.value == value) {
            row.before = before;
            continue;
        }
        record.pending.retain(|row| row.shown.key != key);
        record.pending.push(waiting(key, value, before, at_ms));
    }
    tidy(record);
}

/// The process has ended, and the next one is opened with all of `chosen` and with the files the
/// folder has then.
pub(super) fn over(record: &mut ChatRecord) {
    record.asked = None;
    record.folder_held = false;
    if record.blocked_reopen.is_none() {
        record.folder_changed = false;
        record
            .pending
            .retain(|row| row.shown.state == PendingState::Refused);
    }
}

fn each_reopening(record: &mut ChatRecord, wait: impl Fn(&mut PendingRow)) {
    let mut rows = std::mem::take(&mut record.pending);
    let reopening = rows.iter_mut();
    reopening
        .filter(|row| waits(record, row, Applies::Reopen))
        .for_each(wait);
    record.pending = rows;
}

/// The tool is not opened again before the user has said yes to it. That asks about the folder
/// as well.
pub(super) fn put_off(record: &mut ChatRecord, at_ms: i64) {
    each_reopening(record, |row| {
        (row.shown.state, row.shown.at_ms) = (PendingState::Confirm, at_ms);
        row.asks_trust = false;
    });
}

/// The tool is not opened again before the user has answered for its folder.
pub(super) fn ask_trust(record: &mut ChatRecord) {
    each_reopening(record, |row| row.asks_trust = true);
}

/// An instruction goes out with all of `chosen`: what is picked from here on is later than it.
pub(super) fn sent(record: &mut ChatRecord) -> ChosenSettings {
    record.picked.clear();
    record.chosen.clone()
}

/// What goes along with an instruction: all that has to hold for it, without what the tool was
/// told on its own. `open` is what the tool was opened with, as `Tool::recall` corrected it.
pub(super) fn carried_by(
    record: &ChatRecord,
    tool: &dyn Tool,
    open: &ChosenSettings,
) -> ChosenSettings {
    let mut settings = open.clone();
    for key in KEYS {
        let value = chosen(&record.chosen, key);
        if value != chosen(&record.opening, key) {
            choose(&mut settings, key, value.clone());
        }
        if tool.applies(key, chosen(&settings, key).as_deref()) == Applies::ByItself {
            choose(&mut settings, key, None);
        }
    }
    settings
}

/// Whether `to` allows more than `present`. The choices stand narrowest first; one whose place is
/// not known counts as wider.
pub(super) fn widens(
    offered: &[PermissionChoice],
    present: Option<&str>,
    to: Option<&str>,
) -> bool {
    let place = |value: Option<&str>| offered.iter().position(|of| Some(&*of.value) == value);
    match (place(present), place(to)) {
        (Some(present), Some(to)) => to > present,
        _ => true,
    }
}

/// Whether a model or an effort can be passed on; only the tool knows which there are.
pub(crate) fn plain(value: Option<&str>) -> bool {
    value.is_none_or(|value| value.len() <= 200 && !value.chars().any(char::is_control))
}

/// Whether the tool certainly works with the value from before the change of `key`. A `Set` that is
/// out may have given it another one, and so may the opening that goes on. It holds only while no
/// tool mixes `WithInstruction` with another way of changing inside one setting: a value chosen
/// `WithInstruction` leaves no row, so `before` could be a value the tool does not have yet.
fn has_before(record: &ChatRecord, key: SettingKey) -> bool {
    use PendingState::{Confirm, Waiting};
    let out = record.asked.as_ref().is_some_and(|asked| asked.key == key);
    let mut rows = record.pending.iter().filter(|row| row.shown.key == key);
    record.process == ChatProcess::On
        && !out
        && rows.any(|row| matches!(row.shown.state, Waiting | Confirm))
}

/// The tool is open and does nothing, and nothing is on its way to it.
pub(super) fn idle(c: &Connection, chat: &ChatRow) -> rusqlite::Result<bool> {
    let record = &chat.record;
    let free = record.process == ChatProcess::On
        && record.failure.is_none()
        && record.turn.is_none()
        && record.awaiting_turn.is_none()
        && record.compacting.is_none()
        && record.asked.is_none();
    Ok(free && !chats::sending(c, &chat.id)? && chats::open_requests(c, &chat.id)?.is_empty())
}

/// Whether a change of `key` would have the idle tool opened again now.
fn reopens(c: &Connection, chat: &ChatRow, key: SettingKey) -> rusqlite::Result<bool> {
    let record = &chat.record;
    let mut rows = record.pending.iter();
    let waiting = rows.any(|row| row.shown.key == key && waits(record, row, Applies::Reopen));
    Ok(waiting && idle(c, chat)?)
}

/// Every check comes before the write. A change that would have the tool opened again at once is
/// stored only for whoever holds the conversation (`held`); for others the version stays.
pub(super) fn configure(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    p: &ConfigureChat,
    offered: &[PermissionChoice],
    held: bool,
) -> std::result::Result<(), Refusal> {
    same_generation(chat, p.generation)?;
    let record = &mut chat.record;
    if record.needs_new_task() {
        return Err(AgentsError::ResumeUnavailable.into());
    }
    if record.process == ChatProcess::Unknown {
        return Err(AgentsError::OldProcess {}.into());
    }
    if p.version != record.settings_version {
        let version = record.settings_version;
        return Err(AgentsError::SettingsChanged { version }.into());
    }
    let (key, value) = match &p.change {
        SettingChange::Set { key, value } => (*key, value.clone()),
        SettingChange::Cancel { key } => {
            let row = row_of(record, *key);
            match row.filter(|row| row.shown.state != PendingState::Refused) {
                Some(row) => (*key, row.before.clone()),
                // A refused value is not chosen any more: only its row goes.
                None => {
                    record.pending.retain(|row| row.shown.key != *key);
                    record.settings_version += 1;
                    return Ok(());
                }
            }
        }
    };
    let back = matches!(p.change, SettingChange::Cancel { .. });
    if back && has_before(record, key) {
        // Nothing is sent, so the tool is allowed no more than it is now.
    } else if key == SettingKey::Permission {
        let known = |value| offered.iter().any(|choice| choice.value == value);
        if !value.as_deref().is_none_or(known) {
            return Err(AgentsError::SettingUnknown { key }.into());
        }
        // What an ended tool used allows nothing.
        let on = record.process == ChatProcess::On;
        let present = match record.reported.permission.as_ref().filter(|_| on) {
            Some(told) => told.value.as_deref(),
            None => record.chosen.permission.as_deref(),
        };
        if !p.widen && widens(offered, present, value.as_deref()) {
            return Err(AgentsError::SettingWidens {}.into());
        }
    } else if !plain(value.as_deref()) {
        return Err(AgentsError::InvalidInput.into());
    }
    let before = chat.record.clone();
    change(&mut chat.record, key, value, now_ms());
    if back {
        unpick(&mut chat.record, key);
    }
    // Setting a key back to its original value also cancels the change.
    if chat.record.blocked_reopen.is_some()
        && !chat.record.folder_changed
        && !chat
            .record
            .pending
            .iter()
            .any(|row| waits(&chat.record, row, Applies::Reopen))
    {
        chat.record.blocked_reopen = None;
    }
    if reopens(tx, chat, key)? {
        let room = crate::delegation::again::room(tx, &chat.id)?;
        if !held || room.is_err() {
            chat.record = before;
        }
        room.map_err(AgentsError::from)?;
    }
    Ok(())
}

impl Ask<bool> {
    /// Answers whether the tool has to be opened again now for the change, by whoever holds the
    /// conversation.
    pub(super) fn configure(p: ConfigureChat, offered: Vec<PermissionChoice>, held: bool) -> Self {
        let version = p.version;
        let (SettingChange::Set { key, .. } | SettingChange::Cancel { key }) = p.change;
        Ask {
            delegated: None,
            sends: Sends::Nothing,
            generation: p.generation,
            trust: None,
            ends: None,
            act: Box::new(move |tx, chat, task, _| {
                let asked = asks_trust(&chat.record);
                configure(tx, chat, &p, &offered, held)?;
                if asked && !asks_trust(&chat.record) {
                    end_question(task);
                }
                Ok(None)
            }),
            answer: Arc::new(move |tx, chat| {
                if held {
                    reopens(tx, chat, key)
                } else {
                    Ok(chat.record.settings_version == version)
                }
            }),
        }
    }
}

impl AgentsService {
    pub async fn configure(&self, p: ConfigureChat) -> Result<ChatConversation> {
        let id = p.id.clone();
        let request = p.clone();
        let reopens = self
            .chats
            .ask(&id, |reply| ActorMessage::Configure {
                request,
                held: false,
                reply,
            })
            .await?;
        if reopens {
            // Named first is what ends with it. Refused here, nothing is chosen.
            let task = self.get(&id).await?;
            let held = self
                .hold_chat(&task, p.stop_running, p.confirmed.as_deref())
                .await?;
            let trust = p.trust.clone();
            if held.configure(p).await? {
                held.reopen(ReopenFor::Setting, trust).await?;
            }
        }
        self.conversation(GetAgent { id }).await
    }
}
