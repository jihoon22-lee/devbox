//! A changed setting beside what goes on: the notice of the turn that ended before it, a tool that
//! ends or is opened, and an answer that changes the same setting.

use super::apply::{Change, apply, apply_then, restarted};
use super::apply_fixture::*;
use super::launch::raise_generation;
use super::model::*;
use super::queue::{Decided, chat_queue, decide, mark_sending, stop};
use super::queue_tests;
use super::settings::{self, AskedSetting};
use super::settings_tests::*;
use super::store::ChatRow;
use super::test_fixture::Fixture;
use super::trust::hold_for_trust;
use super::wire::*;
use crate::{
    model::{AgentTask, AgentsError, GetAgent},
    service::Result,
    state::AgentState,
};
use devbox_harness::{
    adapter::{Event, FolderSettings, Open, TurnBy, TurnEnd},
    model::{ChosenSettings, ReportedPermission, ReportedSettings, SettingKey},
};
use rusqlite::Transaction;
use std::path::PathBuf;

use PendingState::{Confirm, Refused, Waiting};
use SettingKey::{Effort, Model, Permission};

/// One write of the actor: the changes, and then what comes next.
async fn step(f: &Fixture, changes: Vec<Change>) -> &'static str {
    f.write("a", move |tx, chat, task| {
        let mut next = "";
        apply_then(tx, chat, task, changes, |tx, chat, task| {
            next = match decide(tx, chat, task, false)? {
                Decided::Nothing => "nothing",
                Decided::Open => "open",
                Decided::Reopen => "reopen",
                Decided::Set => {
                    settings::ask(&mut chat.record, 7).expect("a setting");
                    "set"
                }
                Decided::Send(mut row) => {
                    mark_sending(tx, chat, &mut row)?;
                    "send"
                }
            };
            Ok(Vec::new())
        })
        .expect("apply");
        Ok(next)
    })
    .await
}

/// The state, and the number and the words of the notice.
async fn shown(f: &Fixture) -> (AgentState, Option<(u64, String)>) {
    let task = f.task("a").await;
    let told = task.attention.map(|told| {
        assert_eq!((told.kind.as_str(), told.at_ms), ("idle", 7));
        (told.seq.expect("numbered"), told.message)
    });
    (task.state, told)
}

fn told(seq: u64, words: &str) -> (AgentState, Option<(u64, String)>) {
    (AgentState::Idle, Some((seq, words.into())))
}

/// `key` was changed while a turn runs, and with `reserves` A waits behind it.
async fn changed_in_a_turn(f: &Fixture, key: SettingKey, value: &'static str, reserves: bool) {
    idle(f, "a").await;
    let answer = said("answer", "t1", false, "done");
    assert_eq!(step(f, vec![started("t1"), answer]).await, "nothing");
    if reserves {
        f.instruct("a", "A", InstructionState::Queued).await;
    }
    f.write("a", move |_, chat, _| {
        changed(&mut chat.record, key, Some(value));
        Ok(())
    })
    .await;
}

const GOES_ON: (AgentState, Option<(u64, String)>) = (AgentState::Running, None);

fn has_high() -> Change {
    event(Event::Reported(ReportedSettings {
        effort: Some("high".into()),
        ..Default::default()
    }))
}

#[tokio::test]
async fn an_instruction_behind_a_setting_goes_on() {
    let f = Fixture::new();
    changed_in_a_turn(&f, Effort, "high", true).await;
    assert_eq!(step(&f, vec![completed("t1")]).await, "set");
    assert_eq!(shown(&f).await, GOES_ON);
    assert_eq!(step(&f, vec![has_high()]).await, "send");
    assert_eq!(shown(&f).await, GOES_ON);
    let instruction = "A".to_owned();
    let accepted = event(Event::Accepted { instruction });
    let second = said("second", "t2", false, "both done");
    let turn = vec![accepted, started("t2"), second, completed("t2")];
    assert_eq!(step(&f, turn).await, "nothing");
    // The one notice of both.
    assert_eq!(shown(&f).await, told(1, "both done"));

    // Nothing follows this one.
    let f = Fixture::new();
    changed_in_a_turn(&f, Effort, "high", false).await;
    assert_eq!(step(&f, vec![completed("t1")]).await, "set");
    assert_eq!(shown(&f).await, told(1, "done"));
    assert_eq!(step(&f, vec![has_high()]).await, "nothing");
    assert_eq!(shown(&f).await, told(1, "done"));
}

#[tokio::test]
async fn an_answer_is_told_once_nothing_follows_it() {
    type Holds = fn(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> Result<()>;
    let refused: Holds = |tx, chat, task| {
        settings::refused(&mut chat.record, Effort, "no".into(), 8);
        apply(tx, chat, task, Vec::new())
    };
    let paused: Holds = |tx, chat, task| {
        stop(&mut chat.record, PauseReason::User);
        apply(tx, chat, task, Vec::new())
    };
    let put_off: Holds = |tx, chat, task| {
        settings::put_off(&mut chat.record, 8);
        apply(tx, chat, task, Vec::new())
    };
    for (key, value, next, holds) in [
        (Effort, "high", "set", refused),
        (Effort, "high", "set", paused),
        (Permission, "wide", "reopen", put_off),
        (Permission, "wide", "reopen", restarted),
    ] {
        let f = Fixture::new();
        changed_in_a_turn(&f, key, value, true).await;
        assert_eq!(step(&f, vec![completed("t1")]).await, next);
        assert_eq!(shown(&f).await, GOES_ON);
        f.write("a", move |tx, chat, task| {
            holds(tx, chat, task).expect("held");
            Ok(())
        })
        .await;
        assert_eq!(shown(&f).await, told(1, "done"));
        // Once.
        step(&f, Vec::new()).await;
        assert_eq!(shown(&f).await, told(1, "done"));
    }
}

#[tokio::test]
async fn an_instruction_behind_a_reopening_goes_on() {
    let f = Fixture::new();
    changed_in_a_turn(&f, Permission, "wide", true).await;
    assert_eq!(step(&f, vec![completed("t1")]).await, "reopen");
    assert_eq!(shown(&f).await, GOES_ON);
    f.apply("a", vec![over(true)]).await;
    assert_eq!(shown(&f).await, GOES_ON);
    // The next tool does not open: that is what is told.
    f.write("a", |tx, chat, task| {
        raise_generation(chat, "/work".into(), "fresh".into());
        chat.generation = 1;
        apply(tx, chat, task, Vec::new()).expect("apply");
        assert_eq!(
            (task.state, &task.attention),
            (AgentState::Preparing, &None)
        );
        let failure = ChatFailure::Lost;
        let failed = Change::Failed { at_ms: 9, failure };
        apply(tx, chat, task, vec![failed]).expect("apply");
        Ok(())
    })
    .await;
    let told = f.task("a").await.attention.expect("told");
    assert_eq!((&*told.kind, told.seq), ("failed", Some(1)));
    assert_eq!(f.row("a").await.record.untold, None);
}

#[tokio::test]
async fn sending_tells_when_it_was_sent() {
    let f = Fixture::new();
    idle(&f, "a").await;
    f.instruct("a", "A", InstructionState::Queued).await;
    assert_eq!(step(&f, Vec::new()).await, "send");
    let sending = async || {
        let id = "a".to_owned();
        let read = f.svc.conversation(GetAgent { id }).await;
        read.expect("read").sending.expect("sending")
    };
    let sent = sending().await;
    let instruction = "A".to_owned();
    f.apply("a", vec![event(Event::Accepted { instruction })])
        .await;
    let record = f.row("a").await.record;
    assert_eq!(record.awaiting_turn.as_deref(), Some("A"));
    assert_eq!(sending().await, sent);
}

#[tokio::test]
async fn a_tool_that_has_ended_uses_no_permission() {
    let f = Fixture::new();
    idle(&f, "a").await;
    let was = |process, chosen: &'static str| {
        f.write("a", move |_, chat, _| {
            chat.record.process = process;
            chat.record.chosen.permission = Some(chosen.into());
            chat.record.reported.permission = Some(ReportedPermission {
                value: Some("wide".into()),
                detail: "wide".into(),
            });
            Ok(())
        })
    };
    was(ChatProcess::Off, "wide").await;
    let narrow = request("a", 0, set(Permission, "narrow"));
    configure(&f, "a", narrow, false).await.expect("narrower");
    let wide = request("a", 1, set(Permission, "wide"));
    let wider = configure(&f, "a", wide.clone(), false).await;
    assert!(matches!(wider, Err(AgentsError::SettingWidens {})));
    // A running one has it already.
    was(ChatProcess::On, "narrow").await;
    configure(&f, "a", wide, false).await.expect("not wider");
}

/// The answer to taking back a permission that was changed to `narrow` over `before`, and the
/// conversation after it. `beside`: what else holds then.
async fn taken_back(
    before: Option<&'static str>,
    widen: bool,
    beside: impl Fn(&mut ChatRecord) + Send + 'static,
) -> (std::result::Result<(), AgentsError>, ChatRecord) {
    let f = Fixture::new();
    idle(&f, "a").await;
    f.write("a", move |_, chat, _| {
        let record = &mut chat.record;
        record.chosen.permission = before.map(Into::into);
        record.opening = record.chosen.clone();
        changed(record, Permission, Some("narrow"));
        beside(record);
        Ok(())
    })
    .await;
    let mut p = request("a", 1, SettingChange::Cancel { key: Permission });
    p.widen = widen;
    let answer = configure(&f, "a", p, false).await;
    (answer, f.row("a").await.record)
}

fn asks(record: &mut ChatRecord, key: SettingKey, value: &str) {
    record.asked = Some(AskedSetting {
        key,
        value: Some(value.into()),
        at_ms: 6,
    });
}

#[tokio::test]
async fn a_permission_that_waits_is_taken_back_without_a_question() {
    // Nobody can place the tool's own setting, nor one that is no longer offered. The tool has it.
    for before in [None, Some("gone")] {
        for state in [Waiting, Confirm] {
            let (answer, record) = taken_back(before, false, move |record| {
                record.pending[0].shown.state = state;
                asks(record, Effort, "high");
            })
            .await;
            answer.expect("taken back");
            assert_eq!(rows(&record), [], "{before:?} {state:?}");
            assert_eq!(record.chosen.permission.as_deref(), before);
            assert_eq!(record.settings_version, 2);
        }
    }
}

#[tokio::test]
async fn taking_back_asks_where_the_tool_may_allow_less_by_now() {
    // One is on its way to it, and what is taken back would be sent after that.
    let on_its_way = |record: &mut ChatRecord| asks(record, Permission, "plan");
    // It is being opened, and nobody knows with which.
    let starting = |record: &mut ChatRecord| record.process = ChatProcess::Starting;
    for beside in [on_its_way, starting] {
        let (answer, record) = taken_back(None, false, beside).await;
        assert!(matches!(answer, Err(AgentsError::SettingWidens {})));
        assert_eq!(record.chosen.permission.as_deref(), Some("narrow"));
        let (answer, _) = taken_back(Some("gone"), true, beside).await;
        assert!(matches!(answer, Err(AgentsError::SettingUnknown { .. })));
    }
    let (answer, record) = taken_back(None, true, on_its_way).await;
    answer.expect("confirmed");
    assert_eq!(rows(&record), [(Permission, None, Waiting, None)]);
}

/// A conversation whose folder is still being made, with the permission changed to `wide`.
fn before_the_first_opening() -> ChatRow {
    let mut record = running();
    record.opening = ChosenSettings::default();
    record.process = ChatProcess::Starting;
    changed(&mut record, Permission, Some("wide"));
    let mut chat = ChatRow {
        id: "a".into(),
        generation: 0,
        applied_seq: 0,
        change: 0,
        record,
        adapter: None,
    };
    raise_generation(&mut chat, "/work".into(), "fresh".into());
    chat
}

#[test]
fn the_first_opening_takes_a_change_along() {
    let mut record = before_the_first_opening().record;
    record.process = ChatProcess::On;
    settings::opened(&mut record, 9);
    assert_eq!((rows(&record), settings::setting(&record)), (vec![], None));
    assert_eq!(record.chosen.permission.as_deref(), Some("wide"));

    // Taken back while the tool opens with it.
    let mut record = before_the_first_opening().record;
    let before = record.pending[0].before.clone();
    settings::change(&mut record, Permission, before, 8);
    record.process = ChatProcess::On;
    settings::opened(&mut record, 9);
    assert_eq!(
        rows(&record),
        [(Permission, Some("narrow"), Waiting, Some("wide"))]
    );
    // What a tool refused stays until the user takes it away.
    let mut record = asking("max");
    settings::refused(&mut record, Effort, "no".into(), 7);
    settings::opened(&mut record, 9);
    assert_eq!(rows(&record), [(Effort, Some("max"), Refused, Some("low"))]);
}

#[tokio::test]
async fn a_change_the_opening_took_along_is_not_taken_back() {
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |_, chat, _| {
        let head = chat.record.head;
        *chat = before_the_first_opening();
        chat.record.process = ChatProcess::On;
        chat.record.head = head;
        settings::opened(&mut chat.record, 9);
        Ok(())
    })
    .await;
    let cancel = SettingChange::Cancel { key: Permission };
    configure(&f, "a", request("a", 1, cancel), true)
        .await
        .expect("nothing to do");
    let record = f.row("a").await.record;
    assert_eq!(record.chosen.permission.as_deref(), Some("wide"));
    assert_eq!(rows(&record), []);
}

#[test]
fn a_set_that_never_arrives_is_refused() {
    let mut record = asking("high");
    let version = record.settings_version;
    settings::not_set(&mut record, Effort, 7);
    settings::ask(&mut record, 8).expect("once more");
    settings::not_set(&mut record, Effort, 9);
    assert_eq!(settings::ask(&mut record, 10), None);
    assert_eq!(asked(&record), None);
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Refused, Some("low"))]
    );
    assert_eq!(record.pending[0].shown.message, None);
    assert_eq!(record.chosen.effort.as_deref(), Some("low"));
    assert_eq!(record.settings_version, version + 1);
    // Chosen once more, it is tried once more.
    changed(&mut record, Effort, Some("high"));
    settings::ask(&mut record, 11).expect("again");
    settings::not_set(&mut record, Effort, 12);
    assert_eq!(
        rows(&record),
        [(Effort, Some("high"), Waiting, Some("low"))]
    );
    // Another value was chosen meanwhile: the one that did not arrive says nothing about it.
    settings::ask(&mut record, 13).expect("a setting");
    changed(&mut record, Effort, Some("medium"));
    settings::not_set(&mut record, Effort, 14);
    assert_eq!(
        rows(&record),
        [(Effort, Some("medium"), Waiting, Some("low"))]
    );
}

#[test]
fn an_answer_never_widens_a_later_choice() {
    let wide = || Some("wide".to_owned());
    // One that goes with the next instruction has no row to show that it is later.
    let mut record = running();
    record.tool = "codex".into();
    settings::sent(&mut record);
    changed(&mut record, Permission, Some("plan"));
    settings::chose(&mut record, Permission, wide(), 8);
    assert_eq!((rows(&record), record.settings_version), (vec![], 2));
    assert_eq!(record.chosen.permission.as_deref(), Some("plan"));
    let mut record = running();
    changed(&mut record, Model, Some("m"));
    settings::chose(&mut record, Model, Some("other".into()), 8);
    assert_eq!(
        (rows(&record), record.chosen.model.as_deref()),
        (vec![], Some("m"))
    );

    // Chosen and chosen back, it is a choice as well, and the tool has to get it again.
    let mut record = running();
    changed(&mut record, Permission, Some("plan"));
    changed(&mut record, Permission, Some("narrow"));
    settings::chose(&mut record, Permission, wide(), 8);
    assert_eq!(record.chosen.permission.as_deref(), Some("narrow"));
    assert_eq!(
        rows(&record),
        [(Permission, Some("narrow"), Waiting, Some("wide"))]
    );

    // What was chosen before the instruction went out is not later than its answer.
    let mut record = running();
    record.tool = "codex".into();
    changed(&mut record, Permission, Some("plan"));
    assert_eq!(
        settings::sent(&mut record).permission.as_deref(),
        Some("plan")
    );
    settings::chose(&mut record, Permission, wide(), 8);
    assert_eq!(record.chosen.permission, wide());
    // Nor is what the tool was told on its own.
    let mut record = asking("high");
    settings::reported(&mut record, &effort("high"), 7);
    settings::chose(&mut record, Effort, Some("medium".into()), 8);
    assert_eq!(record.chosen.effort.as_deref(), Some("medium"));
    assert_eq!(rows(&record), []);
}

async fn paused(f: &Fixture) -> Option<PauseReason> {
    f.write("a", |tx, chat, _| Ok(chat_queue(tx, chat)?.paused))
        .await
}

const QUESTION: &str = "폴더의 도구 설정을 확인해야 이어 갑니다";

#[tokio::test]
async fn a_question_about_the_folder_outlives_a_turn_of_the_tool() {
    let f = Fixture::new();
    changed_in_a_turn(&f, Permission, "wide", false).await;
    assert_eq!(step(&f, vec![completed("t1")]).await, "reopen");
    f.write("a", |tx, chat, task| {
        hold_for_trust(tx, chat, task, 7).expect("held");
        Ok(())
    })
    .await;
    let question = async || {
        let (state, notice) = shown(&f).await;
        let (number, words) = notice.expect("told");
        assert_eq!((state, words.as_str()), (AgentState::Idle, QUESTION));
        number
    };
    let first = question().await;
    for (turn, end) in [
        ("t2", TurnEnd::Completed),
        ("t3", TurnEnd::Interrupted),
        ("t4", TurnEnd::Quiet),
    ] {
        let before = question().await;
        let begins = event(Event::TurnStarted {
            turn: turn.into(),
            by: TurnBy::Tool,
            quiet: false,
        });
        step(&f, vec![begins]).await;
        assert_eq!(shown(&f).await, GOES_ON, "{turn}");
        step(&f, vec![ended(turn, end)]).await;
        let after = question().await;
        assert!(after > before, "{turn}");
        // Once.
        step(&f, Vec::new()).await;
        assert_eq!(question().await, after, "{turn}");
    }
    // An answered one is not told again.
    f.write("a", |_, chat, _| {
        settings::trusted(&mut chat.record);
        settings::put_off(&mut chat.record, 8);
        Ok(())
    })
    .await;
    let begins = event(Event::TurnStarted {
        turn: "t5".into(),
        by: TurnBy::Tool,
        quiet: false,
    });
    step(&f, vec![begins, completed("t5")]).await;
    let (_, notice) = shown(&f).await;
    assert_ne!(notice.expect("the end of the turn").1, QUESTION);
    assert!(first > 0);
}

#[tokio::test]
async fn a_question_about_the_folder_leaves_an_earlier_stop() {
    use PauseReason::{Ended, Returned, Trust, User};
    for (before, seen) in [
        (None, Trust),
        (Some(Returned), Trust),
        (Some(User), User),
        (Some(Ended), Ended),
    ] {
        let f = Fixture::new();
        changed_in_a_turn(&f, Permission, "wide", true).await;
        f.write("a", move |_, chat, _| {
            chat.record.paused = before;
            Ok(())
        })
        .await;
        assert_eq!(
            step(&f, vec![completed("t1")]).await,
            "reopen",
            "{before:?}"
        );
        f.write("a", |tx, chat, task| {
            hold_for_trust(tx, chat, task, 7).expect("held");
            Ok(())
        })
        .await;
        let (state, notice) = shown(&f).await;
        assert_eq!(notice.expect("told").1, QUESTION, "{before:?}");
        assert_eq!(state, AgentState::Idle);
        assert_eq!(paused(&f).await, Some(seen), "{before:?}");
        assert_eq!(step(&f, Vec::new()).await, "nothing");
        // Taken back, the queue stands as it did.
        let mut p = request("a", 1, SettingChange::Cancel { key: Permission });
        p.version = f.row("a").await.record.settings_version;
        configure(&f, "a", p, false).await.expect("taken back");
        assert_eq!(paused(&f).await, before);
        let next = if before.is_none() { "send" } else { "nothing" };
        assert_eq!(step(&f, Vec::new()).await, next, "{before:?}");
    }
}

/// A direct instruction was given to the tool, which is another one than its folder's files say.
async fn held_back(f: &Fixture, before: Option<PauseReason>) {
    f.running("a").await;
    queue_tests::asked(f, "a", "later", SubmitHow::Queue).await;
    queue_tests::asked(f, "a", "typed", SubmitHow::Send).await;
    f.write("a", move |_, chat, _| {
        chat.record.paused = before;
        Ok(())
    })
    .await;
    assert_eq!(step(f, Vec::new()).await, "send");
    let returned = event(Event::Returned {
        instruction: "typed".into(),
    });
    let changed = Change::FolderChanged { at_ms: 7 };
    assert_eq!(step(f, vec![returned, changed]).await, "nothing");
}

#[tokio::test]
async fn an_instruction_held_back_for_the_folder_waits_first() {
    use PauseReason::{Interrupted, Returned, Trust, User};
    for (before, after) in [
        (None, Trust),
        (Some(Returned), Trust),
        (Some(User), User),
        (Some(Interrupted), Interrupted),
    ] {
        let f = Fixture::new();
        held_back(&f, before).await;
        let queue = f.write("a", |tx, chat, _| chat_queue(tx, chat)).await;
        let order: Vec<_> = queue.items.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(order, ["typed", "later"], "{before:?}");
        assert_eq!((queue.paused, queue.direct), (Some(after), None));
        // Nothing went wrong with it: the question alone is told, whatever stopped the queue.
        let (state, notice) = shown(&f).await;
        assert_eq!(notice.expect("told").1, QUESTION, "{before:?}");
        assert_eq!(state, AgentState::Idle);
    }
}

#[tokio::test]
async fn an_answer_about_new_files_has_the_tool_opened_first() {
    let f = Fixture::new();
    held_back(&f, None).await;
    let answered = async || {
        f.write("a", |_, chat, _| {
            chat.record.paused = None;
            chat.record.folder_changed = Some(FolderChanged::Opens);
            Ok(())
        })
        .await;
    };
    answered().await;
    // Not in the middle of a turn that the tool began.
    let begins = event(Event::TurnStarted {
        turn: "t2".into(),
        by: TurnBy::Tool,
        quiet: false,
    });
    assert_eq!(step(&f, vec![begins]).await, "nothing");
    assert_eq!(step(&f, vec![completed("t2")]).await, "reopen");
    // Files that came again since are asked about again.
    f.write("a", |tx, chat, task| {
        hold_for_trust(tx, chat, task, 7).expect("held");
        Ok(())
    })
    .await;
    assert_eq!(paused(&f).await, Some(PauseReason::Trust));
    assert_eq!(step(&f, Vec::new()).await, "nothing");
    assert_eq!(shown(&f).await.1.expect("told").1, QUESTION);
    answered().await;
    assert_eq!(step(&f, vec![over(true)]).await, "open");
    // The next one is opened with the files of then.
    assert_eq!(f.row("a").await.record.folder_changed, None);
}

#[test]
fn a_tool_finds_what_it_was_opened_with() {
    use FolderSettings::{NotAsked, Use, Without};
    let open = |trust, shown: &[&str]| Open {
        trust,
        shown: shown.iter().map(PathBuf::from).collect(),
        ..Default::default()
    };
    let cases = [
        ((NotAsked, &[][..]), (NotAsked, &[][..]), true),
        ((NotAsked, &[]), (Use, &["a"]), false),
        ((Use, &["a", "b"]), (Use, &["a"]), true),
        ((Use, &["a"]), (Use, &["a", "b"]), false),
        // The files are gone, or are left out now.
        ((Use, &["a"]), (NotAsked, &[]), false),
        ((Use, &["a"]), (Without, &["a"]), false),
    ];
    for ((trust, shown), (now, found), same) in cases {
        let used = UsedTrust {
            settings: now,
            shown: found.iter().map(PathBuf::from).collect(),
        };
        let opened = open(trust, shown);
        assert_eq!(used.is_of(&opened), same, "{opened:?} {used:?}");
    }
}
