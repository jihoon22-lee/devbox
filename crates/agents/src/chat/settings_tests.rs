//! The rules of a changed setting: what is wider, what waits, and what an answer of the tool does
//! to it. The scripted tool takes the model with an instruction, the effort by itself and the
//! permission only by opening again.

use super::apply_fixture::*;
use super::model::*;
use super::next::PendingSetting;
use super::queue::{chat_queue, decide};
use super::settings::{self, AskedSetting, PendingRow};
use super::submit::Refusal;
use super::test_fixture::Fixture;
use super::wire::*;
use crate::model::AgentsError;
use devbox_harness::{
    adapter::{Command, Event},
    model::{ChosenSettings, PermissionChoice, ReportedPermission, ReportedSettings, SettingKey},
};

use PendingState::{Asked, Confirm, Refused, Waiting};
use SettingKey::{Effort, Model, Permission};

fn offered() -> Vec<PermissionChoice> {
    let choice = |value: &str| PermissionChoice {
        value: value.into(),
        ..Default::default()
    };
    vec![choice("plan"), choice("narrow"), choice("wide")]
}

/// A running tool that was opened with an effort `low` and the permission `narrow`.
pub(super) fn running() -> ChatRecord {
    let chosen = ChosenSettings {
        model: None,
        effort: Some("low".into()),
        permission: Some("narrow".into()),
    };
    ChatRecord {
        tool: "synthetic".into(),
        process: ChatProcess::On,
        opening: chosen.clone(),
        chosen,
        ..Default::default()
    }
}

pub(super) fn changed(record: &mut ChatRecord, key: SettingKey, value: Option<&str>) {
    settings::change(record, key, value.map(Into::into), 5);
}

pub(super) fn effort(value: &str) -> ReportedSettings {
    ReportedSettings {
        effort: Some(value.into()),
        ..Default::default()
    }
}

/// `key`, value, state and `before` of each row.
pub(super) fn rows(
    record: &ChatRecord,
) -> Vec<(SettingKey, Option<&str>, PendingState, Option<&str>)> {
    let mut rows = vec![];
    for PendingRow { shown, before, .. } in &record.pending {
        let value = shown.value.as_deref();
        rows.push((shown.key, value, shown.state, before.as_deref()));
    }
    rows
}

pub(super) fn asked(record: &ChatRecord) -> Option<(SettingKey, Option<&str>)> {
    let asked = record.asked.as_ref();
    asked.map(|asked| (asked.key, asked.value.as_deref()))
}

/// The effort `value` is out.
pub(super) fn asking(value: &str) -> ChatRecord {
    let mut record = running();
    changed(&mut record, Effort, Some(value));
    let command = settings::ask(&mut record, 6);
    let value = Some(value.to_owned());
    assert_eq!(command, Some(Command::Set { key: Effort, value }));
    record
}

#[test]
fn a_permission_is_wider_by_its_place() {
    let cases = [
        (Some("narrow"), Some("wide"), true),
        (Some("plan"), Some("narrow"), true),
        (Some("wide"), Some("narrow"), false),
        (Some("wide"), Some("wide"), false),
        // A place that is not known counts as wider, whichever it is.
        (None, Some("plan"), true),
        (Some("other"), Some("plan"), true),
        (Some("wide"), None, true),
        (Some("wide"), Some("other"), true),
        (None, None, true),
    ];
    for (present, to, wider) in cases {
        assert_eq!(
            settings::widens(&offered(), present, to),
            wider,
            "{present:?} {to:?}"
        );
    }
    assert!(settings::widens(&[], Some("wide"), Some("wide")));
}

#[test]
fn what_waits_says_what_comes_next() {
    let mut record = running();
    assert_eq!(settings::setting(&record), None);
    // The next instruction carries it.
    changed(&mut record, Model, Some("m"));
    assert_eq!((settings::setting(&record), rows(&record)), (None, vec![]));
    changed(&mut record, Effort, Some("high"));
    assert_eq!(settings::setting(&record), Some(PendingSetting::ByItself));
    // An opening passes everything on, so it comes first.
    changed(&mut record, Permission, Some("wide"));
    assert_eq!(settings::setting(&record), Some(PendingSetting::Reopen));
    // Nobody has answered for the folder. The answer and a new choice both end that.
    settings::ask_trust(&mut record);
    assert_eq!(settings::setting(&record), Some(PendingSetting::Held));
    settings::trusted(&mut record);
    assert_eq!(settings::setting(&record), Some(PendingSetting::Reopen));
    settings::ask_trust(&mut record);
    changed(&mut record, Permission, Some("wide"));
    assert_eq!(settings::setting(&record), Some(PendingSetting::Reopen));
    settings::ask_trust(&mut record);
    settings::put_off(&mut record, 6);
    assert_eq!(settings::setting(&record), Some(PendingSetting::Held));
    assert!(!settings::asks_trust(&record));
    assert_eq!(
        rows(&record)[1],
        (Permission, Some("wide"), Confirm, Some("narrow"))
    );

    let mut record = asking("high");
    assert_eq!(settings::setting(&record), Some(PendingSetting::Asked));
    changed(&mut record, Permission, Some("wide"));
    assert_eq!(settings::setting(&record), Some(PendingSetting::Asked));
    settings::refused(&mut record, Effort, String::new(), 7);
    assert_eq!(settings::setting(&record), Some(PendingSetting::Held));
    // Of a tool this version does not know nobody can say how a change reaches it.
    let mut record = asking("high");
    record.tool = "other".into();
    record.asked = None;
    record.pending[0].shown.state = Waiting;
    assert_eq!(settings::setting(&record), Some(PendingSetting::Held));
}

#[test]
fn the_answer_to_a_set_ends_it() {
    // Another value, or another setting, is told: nothing is answered yet.
    let mut record = asking("high");
    for other in [effort("high-2026"), ReportedSettings::default()] {
        settings::reported(&mut record, &other, 7);
        assert_eq!(asked(&record), Some((Effort, Some("high"))));
        assert_eq!(rows(&record), [(Effort, Some("high"), Asked, Some("low"))]);
    }
    settings::reported(&mut record, &effort("high"), 7);
    assert_eq!((asked(&record), rows(&record)), (None, vec![]));

    // It was changed again meanwhile.
    let mut record = asking("medium");
    changed(&mut record, Effort, Some("high"));
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Waiting, Some("low"))]
    );
    settings::reported(&mut record, &effort("medium"), 7);
    assert_eq!(asked(&record), None);
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Waiting, Some("medium"))]
    );
}

#[test]
fn a_set_that_did_not_arrive_goes_out_again() {
    let mut record = asking("high");
    settings::not_set(&mut record, Effort, 7);
    assert_eq!(asked(&record), None);
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Waiting, Some("low"))]
    );
    assert_eq!(settings::setting(&record), Some(PendingSetting::ByItself));
}

#[test]
fn a_refused_set_gives_the_value_back() {
    let mut record = asking("max");
    let version = record.settings_version;
    settings::refused(&mut record, Effort, "not with this model".into(), 7);
    assert_eq!(asked(&record), None);
    assert_eq!(rows(&record), [(Effort, Some("max"), Refused, Some("low"))]);
    let shown = &record.pending[0].shown;
    assert_eq!(
        (shown.message.as_deref(), shown.at_ms),
        (Some("not with this model"), 7)
    );
    assert_eq!(record.chosen.effort.as_deref(), Some("low"));
    assert_eq!(record.settings_version, version + 1);
    // Nothing is out, so a late one says nothing.
    let before = record.clone();
    settings::refused(&mut record, Effort, "late".into(), 8);
    assert_eq!(record, before);

    // The refusal of a value that was changed meanwhile is dropped.
    let mut record = asking("max");
    changed(&mut record, Effort, Some("high"));
    let version = record.settings_version;
    settings::refused(&mut record, Effort, "no".into(), 7);
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Waiting, Some("low"))]
    );
    assert_eq!(record.chosen.effort.as_deref(), Some("high"));
    assert_eq!(record.settings_version, version);
}

#[test]
fn a_value_that_is_back_needs_nothing() {
    let mut record = running();
    changed(&mut record, Permission, Some("wide"));
    changed(&mut record, Permission, Some("narrow"));
    assert_eq!(rows(&record), []);
    // While one is out it still has to be taken back.
    let mut record = asking("high");
    changed(&mut record, Effort, Some("low"));
    assert_eq!(rows(&record), [(Effort, Some("low"), Waiting, Some("low"))]);
    let mut refused = record.clone();
    settings::refused(&mut refused, Effort, String::new(), 7);
    assert_eq!(rows(&refused), []);
    settings::reported(&mut record, &effort("high"), 7);
    assert_eq!(
        rows(&record),
        [(Effort, Some("low"), Waiting, Some("high"))]
    );
    // Chosen again while it is out, it is what is waited for.
    let mut record = asking("high");
    changed(&mut record, Effort, Some("medium"));
    changed(&mut record, Effort, Some("high"));
    assert_eq!(rows(&record), [(Effort, Some("high"), Asked, Some("low"))]);
}

#[test]
fn what_an_answer_chose_leaves_a_later_choice_alone() {
    let wide = Some("wide".to_owned());
    // Nothing waits: the tool has it already.
    let mut record = running();
    settings::chose(&mut record, Permission, wide.clone(), 8);
    assert_eq!((rows(&record), record.settings_version), (vec![], 1));
    assert_eq!(record.chosen.permission, wide);
    // Something else waits.
    let mut record = running();
    changed(&mut record, Permission, Some("plan"));
    settings::chose(&mut record, Permission, wide.clone(), 8);
    assert_eq!(
        rows(&record),
        [(Permission, Some("plan"), Waiting, Some("wide"))]
    );
    assert_eq!(record.chosen.permission.as_deref(), Some("plan"));
    assert_eq!(record.settings_version, 2);
    // The same waits.
    let mut record = running();
    changed(&mut record, Permission, Some("wide"));
    settings::chose(&mut record, Permission, wide, 8);
    assert_eq!((rows(&record), record.settings_version), (vec![], 2));
    // A `Set` is ended by what the tool reports alone.
    let mut record = asking("high");
    settings::chose(&mut record, Effort, Some("high".into()), 8);
    assert_eq!(asked(&record), Some((Effort, Some("high"))));
    assert_eq!(rows(&record), [(Effort, Some("high"), Asked, Some("high"))]);
}

#[test]
fn a_refused_value_can_be_left_for_the_one_before() {
    let mut record = asking("max");
    settings::refused(&mut record, Effort, "no".into(), 7);
    settings::chose(&mut record, Effort, Some("high".into()), 8);
    assert_eq!(record.chosen.effort.as_deref(), Some("high"));
    assert_eq!(
        rows(&record),
        [(Effort, Some("max"), Refused, Some("high"))]
    );
    // The tool has `high` now, so `low` has to go to it.
    changed(&mut record, Effort, Some("low"));
    assert_eq!(
        rows(&record),
        [(Effort, Some("low"), Waiting, Some("high"))]
    );
}

#[test]
fn an_open_tool_has_a_row_for_all_it_does_not_have() {
    let mut record = running();
    record.process = ChatProcess::Starting;
    changed(&mut record, Permission, Some("wide"));
    changed(&mut record, Effort, Some("high"));
    changed(&mut record, Model, Some("m"));
    // Those that were changed back are gone, and one nobody wrote down is found.
    changed(&mut record, Effort, Some("low"));
    record.chosen.effort = Some("medium".into());
    record.process = ChatProcess::On;
    settings::opened(&mut record, 9);
    assert_eq!(
        rows(&record),
        [
            (Permission, Some("wide"), Waiting, Some("narrow")),
            (Effort, Some("medium"), Waiting, Some("low")),
        ]
    );
    assert_eq!(record.carried.as_ref(), Some(&record.opening));
    // The next opening passes them all on; a refusal stays until the user takes it away.
    let mut record = asking("max");
    settings::refused(&mut record, Effort, "no".into(), 7);
    changed(&mut record, Permission, Some("wide"));
    settings::over(&mut record);
    assert_eq!(rows(&record), [(Effort, Some("max"), Refused, Some("low"))]);
    let mut record = asking("high");
    settings::over(&mut record);
    assert_eq!((asked(&record), rows(&record)), (None, vec![]));
    // While it is off a change is only kept for the next opening.
    record.process = ChatProcess::Off;
    changed(&mut record, Permission, Some("wide"));
    assert_eq!(rows(&record), []);
    assert_eq!(record.chosen.permission.as_deref(), Some("wide"));
}

pub(super) fn request(id: &str, version: u32, change: SettingChange) -> ConfigureChat {
    ConfigureChat {
        id: id.into(),
        generation: 1,
        version,
        change,
        widen: false,
        stop_running: false,
        confirmed: None,
        trust: None,
    }
}

pub(super) fn set(key: SettingKey, value: &str) -> SettingChange {
    let value = Some(value.to_owned());
    SettingChange::Set { key, value }
}

pub(super) async fn configure(
    f: &Fixture,
    id: &str,
    p: ConfigureChat,
    held: bool,
) -> Result<(), AgentsError> {
    f.write(id, move |tx, chat, _| {
        Ok(match settings::configure(tx, chat, &p, &offered(), held) {
            Ok(()) => Ok(()),
            Err(Refusal::Domain(error)) => Err(error),
            Err(Refusal::Sql(error)) => return Err(error),
        })
    })
    .await
}

/// An idle conversation with the values of [`running`], which the tool reports.
pub(super) async fn idle(f: &Fixture, id: &str) {
    f.running(id).await;
    f.write(id, |_, chat, _| {
        let head = chat.record.head;
        chat.record = running();
        chat.record.started = true;
        chat.record.head = head;
        chat.record.reported.permission = Some(ReportedPermission {
            value: Some("narrow".into()),
            detail: "narrow".into(),
        });
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_rejected_first_start_cannot_save_a_setting_for_a_new_generation() {
    let f = Fixture::new();
    idle(&f, "a").await;
    f.write("a", |_, chat, _| {
        chat.record.bound_start_pending = true;
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let mut p = request("a", 0, set(Permission, "wide"));
    p.widen = true;
    assert!(matches!(
        configure(&f, "a", p, false).await,
        Err(AgentsError::ResumeUnavailable)
    ));
    let record = f.row("a").await.record;
    assert_eq!(record.settings_version, 0);
    assert!(record.pending.is_empty());
}

#[tokio::test]
async fn a_change_is_checked_in_this_order() {
    let f = Fixture::new();
    idle(&f, "a").await;
    let code = |error: AgentsError| error.to_string();
    let wide = set(Permission, "wide");
    let mut p = request("a", 9, set(Permission, "other"));
    p.generation = 2;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        Ok(())
    })
    .await;
    let mut refusals = vec![];
    refusals.push(configure(&f, "a", p.clone(), false).await.map_err(code));
    p.generation = 1;
    refusals.push(configure(&f, "a", p.clone(), false).await.map_err(code));
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::On;
        Ok(())
    })
    .await;
    refusals.push(configure(&f, "a", p.clone(), false).await.map_err(code));
    p.version = 0;
    refusals.push(configure(&f, "a", p, false).await.map_err(code));
    let long = "m".repeat(201);
    let p = request("a", 0, set(Model, &long));
    refusals.push(configure(&f, "a", p, false).await.map_err(code));
    let mut p = request("a", 0, wide);
    refusals.push(configure(&f, "a", p.clone(), false).await.map_err(code));
    let codes: Vec<_> = refusals
        .into_iter()
        .map(|r| r.expect_err("refused"))
        .collect();
    let expected = [
        "agents.chat_changed",
        "agents.old_process",
        "agents.settings_changed",
        "agents.setting_unknown",
        "agents.invalid_input",
        "agents.setting_widens",
    ];
    for (code, expected) in codes.iter().zip(expected) {
        assert!(code.contains(expected), "{code} is not {expected}");
    }
    // The tool would be opened again at once: only whoever holds the conversation stores that.
    p.widen = true;
    configure(&f, "a", p.clone(), false).await.expect("checked");
    let record = f.row("a").await.record;
    assert_eq!(
        (record.settings_version, record.chosen),
        (0, running().chosen)
    );
    configure(&f, "a", p, true).await.expect("stored");
    let record = f.row("a").await.record;
    assert_eq!(record.settings_version, 1);
    // A daemon that ends here goes on with it, before anything else goes out.
    assert_eq!(
        rows(&record),
        [(Permission, Some("wide"), Waiting, Some("narrow"))]
    );
}

#[tokio::test]
async fn a_change_is_taken_back() {
    let f = Fixture::new();
    idle(&f, "a").await;
    f.apply("a", vec![started("t1")]).await;
    let mut p = request("a", 0, set(Permission, "wide"));
    p.widen = true;
    configure(&f, "a", p, false).await.expect("waits");
    let cancel = SettingChange::Cancel { key: Permission };
    let p = request("a", 1, cancel.clone());
    configure(&f, "a", p, false).await.expect("taken back");
    let record = f.row("a").await.record;
    assert_eq!((rows(&record), record.settings_version), (vec![], 2));
    assert_eq!(record.chosen, running().chosen);
    // With nothing to take back it is done as well.
    let p = request("a", 2, cancel);
    configure(&f, "a", p, false).await.expect("nothing to do");
    assert_eq!(f.row("a").await.record.chosen, running().chosen);
}

#[tokio::test]
async fn a_held_setting_holds_what_waits() {
    let f = Fixture::new();
    idle(&f, "a").await;
    f.instruct("a", "typed", InstructionState::Queued).await;
    let next = |f: &Fixture| {
        let f = f.svc.clone();
        async move {
            let decided = f.chat_write("a", 1, |tx, chat, task| {
                let decided = decide(tx, chat, task, false).expect("decided");
                let queue = chat_queue(tx, chat).expect("queue");
                Ok((format!("{decided:?}"), queue.paused))
            });
            match decided.await.expect("written") {
                super::ChatWrite::Done(done) => done,
                _ => panic!("not written"),
            }
        }
    };
    let starts =
        |(decided, _): &(String, Option<PauseReason>), with: &str| decided.starts_with(with);
    assert!(starts(&next(&f).await, "Send"));
    for (state, paused, expected) in [
        (Waiting, None, ("Set", None)),
        (Refused, None, ("Nothing", Some(PauseReason::Setting))),
        (
            Refused,
            Some(PauseReason::User),
            ("Nothing", Some(PauseReason::Setting)),
        ),
        (
            Refused,
            Some(PauseReason::Trust),
            ("Nothing", Some(PauseReason::Trust)),
        ),
        // A change is not held up by a queue that stands.
        (
            Waiting,
            Some(PauseReason::User),
            ("Set", Some(PauseReason::User)),
        ),
    ] {
        f.write("a", move |_, chat, _| {
            chat.record.pending.clear();
            chat.record.chosen = running().chosen;
            changed(&mut chat.record, Effort, Some("high"));
            chat.record.pending[0].shown.state = state;
            chat.record.paused = paused;
            // Typed by hand, it goes out also while the reservations stand.
            chat.record.direct = Some("typed".into());
            Ok(())
        })
        .await;
        let found = next(&f).await;
        assert!(
            starts(&found, expected.0),
            "{state:?} {paused:?}: {found:?}"
        );
        assert_eq!(found.1, expected.1, "{state:?} {paused:?}");
    }
}

#[tokio::test]
async fn an_accepted_instruction_says_what_it_carried() {
    let f = Fixture::new();
    idle(&f, "a").await;
    let first = ChosenSettings {
        model: Some("first".into()),
        ..Default::default()
    };
    for (id, generation) in [("of-this", 1), ("of-before", 9)] {
        f.instruct("a", id, InstructionState::Sending).await;
        let with = first.clone();
        f.write("a", move |tx, chat, _| {
            chat.record.carried = None;
            let (_, mut row) = super::store::instruction(tx, id)?.expect("row");
            row.stored.as_mut().expect("stored").sent_with = Some((generation, with));
            super::store::put_instruction(tx, chat, &row)
        })
        .await;
        let instruction = id.to_owned();
        f.apply("a", vec![event(Event::Accepted { instruction })])
            .await;
        let carried = f.row("a").await.record.carried;
        assert_eq!(carried, (generation == 1).then(|| first.clone()), "{id}");
    }
}

#[test]
fn what_was_stored_before_settings_still_reads() {
    let record: ChatRecord = serde_json::from_str(r#"{"tool":"codex"}"#).expect("record");
    assert_eq!((record.settings_version, record.pending.len()), (0, 0));
    let instruction = r#"{"content":{"type":"text","text":"go"}}"#;
    let instruction: StoredInstruction = serde_json::from_str(instruction).expect("instruction");
    assert_eq!(instruction.sent_with, None);
    let asked = AskedSetting {
        key: Effort,
        value: None,
        at_ms: 1,
    };
    let text = serde_json::to_string(&asked).expect("written");
    assert_eq!(
        serde_json::from_str::<AskedSetting>(&text).expect("read"),
        asked
    );
}
