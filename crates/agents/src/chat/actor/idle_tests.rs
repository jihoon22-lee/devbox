//! What comes while an actor looks whether its tool may be ended.

use super::{
    super::{
        idle_tests::rested,
        model::{
            ChangeQueue, ChatProcess, ChatRecord, InstructionState, PauseReason, QueueChange,
            QueuedInstruction, SubmitHow, SubmitInstruction,
        },
        restore::Scopes,
        settings_tests::changed,
        store as chats,
        test_fixture::Fixture,
    },
    Actor, ActorMessage, Ask, Sends, Watch,
    hold::Taken,
};
use crate::{
    model::{AgentTask, TaskLocation},
    service::Result,
    state::AgentState,
    store,
};
use devbox_harness::{
    adapter::{self, ChatContent, ChatFeatures, Family, Input, Open, Stream},
    client::HostTarget,
    model::SettingKey,
    wire::{Entry, FromHost, PROTOCOL, ToHost, read_frame, write_frame},
};
use tokio::{
    net::UnixListener,
    sync::{mpsc, oneshot},
    time::{Duration, Instant, timeout},
};

async fn soon<T>(what: impl Future<Output = T>) -> T {
    let limit = Duration::from_secs(20);
    timeout(limit, what).await.expect("in time")
}

/// The host of a conversation, played by the test.
pub(crate) struct Host {
    /// What it was given for the tool.
    pub(crate) lines: mpsc::UnboundedReceiver<String>,
    says: mpsc::UnboundedSender<(FromHost, Vec<u8>)>,
}

impl Host {
    /// Its tool says one event, as record `seq`.
    pub(crate) fn say(&self, seq: u64, kind: &str, value: &str) {
        let line = (entry(seq, Entry::Out), said(kind, value));
        assert!(self.says.send(line).is_ok());
    }
}

/// Behind anything a test lets the tool say.
const LAST: u64 = 9;

/// With `ends` its tool ends when it is told to. Otherwise nothing ends it, and it stays.
pub(super) fn host(target: &HostTarget, ends: bool) -> Host {
    // No process has it, so none can be signalled.
    host_with_pid(target, ends, u32::MAX)
}

pub(crate) fn host_with_pid(target: &HostTarget, ends: bool, host_pid: u32) -> Host {
    let folder = target.socket.parent().expect("folder");
    std::fs::create_dir_all(folder).expect("owned folder");
    let listener = UnixListener::bind(&target.socket).expect("owned socket");
    let hello = FromHost::Hello {
        protocol: PROTOCOL,
        task: target.task.clone(),
        generation: target.generation,
        host_pid,
        first_seq: 1,
        next_seq: 1,
        last_write: 0,
    };
    let (told, lines) = mpsc::unbounded_channel();
    let (says, mut said) = mpsc::unbounded_channel::<(FromHost, Vec<u8>)>();
    let answers = says.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("connection");
        let (mut read, mut write) = stream.into_split();
        let writer = tokio::spawn(async move {
            while let Some((message, body)) = said.recv().await {
                write_frame(&mut write, &message, &body)
                    .await
                    .expect("written");
            }
        });
        while let Ok(Some((message, body))) = read_frame::<ToHost>(&mut read).await {
            match message {
                ToHost::Hello { .. } => {
                    answers.send((hello.clone(), Vec::new())).expect("hello");
                }
                ToHost::Write { .. } => {
                    let line = String::from_utf8(body).expect("UTF-8");
                    let closes = line.contains("\"close\"");
                    let _ = told.send(line);
                    if closes && ends {
                        let (code, signal) = (Some(0), None);
                        let end = entry(LAST, Entry::End { code, signal });
                        answers.send((end, Vec::new())).expect("end");
                    }
                }
                ToHost::Ack { seq: LAST } => break,
                _ => {}
            }
        }
        writer.abort();
        if !ends {
            // Its socket stays.
            std::future::pending::<()>().await;
        }
        drop(listener);
    });
    Host { lines, says }
}

fn entry(seq: u64, entry: Entry) -> FromHost {
    let at_ms = 1;
    FromHost::Entry { seq, at_ms, entry }
}

/// A conversation that nobody has used for longer than it may rest. It has no host.
pub(super) async fn conversation(
    f: &Fixture,
    change: fn(&mut ChatRecord),
) -> (Actor, mpsc::UnboundedSender<ActorMessage>, AgentTask) {
    let mut task = f.chat("a", AgentState::Idle).await;
    task.profile = "synth".into();
    let row = task.clone();
    let written = f.svc.db.write(move |tx| store::put(tx, &row)).await;
    written.expect("owned write");
    f.write("a", move |tx, chat, _| {
        chat.record = ChatRecord {
            started: true,
            work: Some(Vec::new()),
            ..rested()
        };
        change(&mut chat.record);
        chats::update(tx, chat)
    })
    .await;
    let (sender, messages) = mpsc::unbounded_channel();
    let mut actor = Actor::new(f.svc.clone(), "a".into(), messages);
    actor.rest.used = Instant::now() - Duration::from_secs(2 * 60 * 60);
    (actor, sender, task)
}

/// Connects it to a host whose tool is open, or still opens.
pub(super) async fn hosted(f: &Fixture, actor: &mut Actor, opened: bool, ends: bool) -> Host {
    let host = scripted(f, "a", opened, ends).await;
    actor.attach(&Scopes::NotAsked).await;
    assert!(actor.link.is_some(), "connected");
    host
}

/// A host for a service test that lets the real actor attach on the first request.
pub(crate) async fn scripted(f: &Fixture, id: &str, opened: bool, ends: bool) -> Host {
    let open = Open {
        generation: 1,
        ..Default::default()
    };
    let mut adapter = adapter::tool(Family::Synthetic).open(open.clone());
    if opened {
        let bytes = said(
            "opened",
            r#"{"conversation":"c","version":"1.0.0","replaced":false}"#,
        );
        let stream = Stream::Out;
        adapter.step(Input::Line {
            stream,
            bytes: &bytes,
        });
    }
    let saved = adapter.save();
    f.write(id, move |tx, chat, _| {
        chat.adapter = Some(saved);
        chat.record.open = Some(open);
        chats::update(tx, chat)
    })
    .await;
    host(
        &HostTarget {
            task: id.into(),
            generation: 1,
            socket: f.svc.paths.agent_socket(id, 1),
        },
        ends,
    )
}

/// A line of the scripted tool.
fn said(kind: &str, value: &str) -> Vec<u8> {
    format!(r#"{{"event":{{"type":"{kind}","value":{value}}}}}"#).into_bytes()
}

fn submission(words: &str) -> SubmitInstruction {
    SubmitInstruction {
        id: "a".into(),
        request_id: words.into(),
        generation: 1,
        content: ChatContent::Text {
            text: words.into(),
            images: vec![],
        },
        how: SubmitHow::Send,
        trust: None,
        stop_running: false,
        confirmed: None,
    }
}

type Answer = oneshot::Receiver<Result<QueuedInstruction>>;

fn submit(sender: &mpsc::UnboundedSender<ActorMessage>, words: &str) -> Answer {
    let (reply, answered) = oneshot::channel();
    let request = submission(words);
    let sent = sender.send(ActorMessage::Submit { request, reply });
    assert!(sent.is_ok());
    answered
}

async fn stands(f: &Fixture) -> (ChatProcess, bool) {
    let record = f.row("a").await.record;
    (record.process, record.idle_stopped)
}

#[tokio::test]
async fn an_instruction_during_the_look_goes_to_the_present_tool() {
    let f = Fixture::new();
    let (mut actor, sender, task) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    let (sent, answered) = oneshot::channel();
    // It comes once the processes are being read, and not before.
    let scan = async {
        assert!(sent.send(submit(&sender, "go")).is_ok());
        f.svc.still_running(&task).await
    };
    actor.rest_after(scan).await;
    let answer = soon(answered).await.expect("sent");
    soon(answer).await.expect("answer").expect("taken");
    let line = soon(host.lines.recv()).await.expect("a line for the tool");
    assert!(line.contains("\"instruct\""), "{line}");
    // It was used, so it is not looked at again at once.
    assert!(actor.rests_at().is_some_and(|at| at > Instant::now()));
    drop(actor);
    let more = soon(host.lines.recv()).await;
    assert_eq!(more, None, "nothing told it to close");
    assert_eq!(stands(&f).await, (ChatProcess::On, false));
}

#[tokio::test]
async fn a_turn_that_begins_after_the_look_keeps_the_tool() {
    let f = Fixture::new();
    let (mut actor, _sender, task) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    let scan = async {
        let running = f.svc.still_running(&task).await;
        let turn = said("turnStarted", r#"{"turn":"t","by":"tool","quiet":false}"#);
        assert!(host.says.send((entry(1, Entry::Out), turn)).is_ok());
        running
    };
    actor.rest_after(scan).await;
    assert!(f.row("a").await.record.turn.is_some(), "taken in");
    assert_eq!(stands(&f).await, (ChatProcess::On, false));
    drop(actor);
    let more = soon(host.lines.recv()).await;
    assert_eq!(more, None, "nothing told it to close");
}

#[tokio::test]
async fn what_extensions_only_draw_does_not_keep_the_tool() {
    let f = Fixture::new();
    let (mut actor, _sender, task) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    let draws = |seq, method: &str| {
        let line = format!(r#"{{"type":"extension_ui_request","id":"1","method":"{method}"}}"#);
        assert!(
            host.says
                .send((entry(seq, Entry::Out), line.into_bytes()))
                .is_ok()
        );
    };
    let used = actor.rest.used;
    draws(1, "setStatus");
    let link = actor.link.as_mut().expect("a link");
    let first = soon(link.client.next()).await;
    actor.records(first).await;
    assert_eq!(actor.rest.used, used, "a status line is no use");
    let scan = async {
        draws(2, "setWidget");
        tokio::time::sleep(Duration::from_millis(200)).await;
        draws(3, "setTitle");
        f.svc.still_running(&task).await
    };
    actor.rest_after(scan).await;
    let line = soon(host.lines.recv()).await.expect("a line for the tool");
    assert!(line.contains("\"close\""), "{line}");
    assert_eq!(stands(&f).await, (ChatProcess::Off, true));
}

#[tokio::test]
async fn a_turn_behind_many_redraws_is_not_overlooked() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
    let host = hosted(&f, &mut actor, true, true).await;
    let draws = br#"{"type":"extension_ui_request","id":"1","method":"setStatus"}"#;
    let turn = said("turnStarted", r#"{"turn":"t","by":"tool","quiet":false}"#);
    // More than one turn of the runtime takes in.
    for seq in 1..=200 {
        let line = (entry(seq, Entry::Out), draws.to_vec());
        assert!(host.says.send(line).is_ok());
    }
    assert!(host.says.send((entry(201, Entry::Out), turn)).is_ok());
    let link = actor.link.as_ref().expect("a link");
    soon(async {
        while link.client.queued() != Some(201) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(!actor.silent().await);
}

#[tokio::test]
async fn what_the_user_reads_is_a_use() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
    let host = hosted(&f, &mut actor, true, true).await;
    let used = actor.rest.used;
    let line = br#"{"type":"extension_ui_request","id":"1","method":"notify"}"#;
    assert!(
        host.says
            .send((entry(1, Entry::Out), line.to_vec()))
            .is_ok()
    );
    let link = actor.link.as_mut().expect("a link");
    let first = soon(link.client.next()).await;
    actor.records(first).await;
    assert!(actor.rest.used > used);
}

#[tokio::test]
async fn an_approved_future_follow_up_keeps_the_idle_actor_open_only_until_revoked() {
    future_follow_up(true).await;
}

#[tokio::test]
async fn an_unconnected_actor_does_not_inherit_another_daemons_future_follow_up() {
    future_follow_up(false).await;
}

async fn future_follow_up(connected: bool) {
    use devbox_workflows::*;
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    f.svc
        .db
        .write(|tx| tx.execute_batch(MIGRATIONS[0].sql))
        .await
        .expect("workflow schema");
    let store = WorkflowStore::new(f.svc.db.clone(), f.svc.hub.clone());
    let now = crate::service::now_ms();
    let at = now + 2 * 60 * 60 * 1000;
    let id = uuid::Uuid::new_v4().to_string();
    let definition = WorkflowDefinition {
        id: id.clone(),
        version: 1,
        name: "fixture".into(),
        steps: vec![WorkflowStep {
            id: "follow".into(),
            label: "owned".into(),
            needs: vec![],
            action: WorkflowAction::FollowUp {
                task: "a".into(),
                instruction: "review".into(),
                share: vec![],
            },
        }],
    };
    let binding = WorkflowBinding {
        step: "follow".into(),
        marker: "a".repeat(64),
        project_id: None,
        path: None,
        branch: None,
        profile: None,
        model: None,
        permission: None,
        detail: "fixture".into(),
    };
    let preview = AutomationPreview {
        run: new_run(id.clone(), definition, vec![binding], now),
        request: AutomationRequest {
            id,
            scope: AutomationScope::Task {
                task: "a".into(),
                instruction: "review".into(),
                trigger: AutomationTrigger::AtTime {},
            },
            expires_ms: at + 60 * 60 * 1000,
            not_before_ms: Some(at),
            max_calls: 1,
            allow_transfer: false,
        },
        observation: AutomationObservation {
            key: "b".repeat(64),
            point: at,
            detail: "future".into(),
        },
        expect: "c".repeat(64),
        now_ms: now,
    };
    let grant = store
        .approve(preview, "daemon".into(), now)
        .await
        .expect("approved");
    if !connected {
        actor.rest().await;
        assert_eq!(stands(&f).await, (ChatProcess::Off, true));
        return;
    }
    assert!(f.svc.connect_workflow_daemon("daemon"));
    assert!(!f.svc.connect_workflow_daemon("another"));
    assert!(actor.rests_at().is_some_and(|at| at <= Instant::now()));
    actor.rest().await;
    assert_eq!(stands(&f).await, (ChatProcess::On, false));
    assert!(
        host.lines.try_recv().is_err(),
        "no close and no early instruction"
    );
    store
        .revoke(
            RevokeAutomation {
                id: grant.id,
                expect: grant.version,
            },
            crate::service::now_ms(),
        )
        .await
        .expect("revoked");
    actor.rest().await;
    let line = soon(host.lines.recv())
        .await
        .expect("close after revocation");
    assert!(line.contains("\"close\""), "{line}");
    assert_eq!(stands(&f).await, (ChatProcess::Off, true));
}

#[tokio::test]
async fn without_one_the_same_tool_is_ended() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    assert!(actor.rests_at().is_some_and(|at| at <= Instant::now()));
    actor.rest().await;
    let line = soon(host.lines.recv()).await.expect("a line for the tool");
    assert!(line.contains("\"close\""), "{line}");
    assert_eq!(stands(&f).await, (ChatProcess::Off, true));
    assert!(f.row("a").await.record.work.is_none());
}

#[tokio::test]
async fn what_waits_for_a_tool_that_stays_is_stopped() {
    let f = Fixture::new();
    let (mut actor, sender, _) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, false).await;
    let mut answered = None;
    let late = async {
        let line = soon(host.lines.recv()).await.expect("a line for the tool");
        assert!(line.contains("\"close\""), "{line}");
        // From here on both steps of the end are waited out at once.
        tokio::time::pause();
        answered = Some(submit(&sender, "late"));
    };
    tokio::join!(actor.rest(), late);
    let answer = answered.and_then(|mut answer| answer.try_recv().ok());
    let answer = answer.expect("answered meanwhile");
    assert_eq!(answer.expect("stored").state, InstructionState::Queued);
    assert_eq!(stands(&f).await, (ChatProcess::Unknown, false));
    assert!(matches!(actor.watch, Some(Watch::Gone { .. })));
    assert_eq!(stopped(&f).await, Some(PauseReason::Ended));
}

/// A write that sends nothing finds a chosen setting to open again for. Nobody compared the yes that
/// came with it to what runs, so it is no yes to end that.
#[tokio::test]
async fn a_yes_that_nobody_looked_at_ends_nothing() {
    let mut ends = Vec::new();
    for meanwhile in [false, true] {
        let f = Fixture::new();
        let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
        let _host = hosted(&f, &mut actor, true, true).await;
        f.write("a", |tx, chat, _| {
            changed(&mut chat.record, SettingKey::Permission, Some("wide"));
            chats::update(tx, chat)
        })
        .await;
        let (reply, answered) = oneshot::channel();
        let request = ChangeQueue {
            id: "a".into(),
            generation: 1,
            change: QueueChange::Pause,
            trust: None,
            stop_running: true,
            confirmed: Some("of another time".into()),
        };
        let message = ActorMessage::Queue { request, reply };
        if meanwhile {
            actor.asked_meanwhile(Taken::Message(message)).await;
        } else {
            actor.handle(message).await;
        }
        soon(answered).await.expect("answer").expect("stored");
        ends.push(actor.reopen_wanted);
    }
    assert_eq!(ends, [Some(false); 2]);
}

/// The tool is off, an instruction came while it ended, and nobody has answered for the settings
/// files of its folder.
async fn unanswered(f: &Fixture) -> (Actor, tempfile::TempDir) {
    let (mut actor, _, mut task) = conversation(f, |record| {
        record.process = ChatProcess::Off;
        record.idle_stopped = true;
    })
    .await;
    let folder = tempfile::tempdir().expect("work folder");
    let settings = folder.path().join(".synthetic");
    std::fs::create_dir(&settings).expect("owned folder");
    std::fs::write(settings.join("config.json"), "{}").expect("owned file");
    task.workdir = folder.path().display().to_string();
    task.location = TaskLocation::Directory;
    let written = f.svc.db.write(move |tx| store::put(tx, &task)).await;
    written.expect("owned write");
    let mut late = Ask::submit(
        submission("late"),
        ChatFeatures::default(),
        f.svc.paths.clone(),
    );
    late.sends = Sends::Nothing;
    actor.asked(late).await.expect("stored");
    assert_eq!(f.row("a").await.record.direct.as_deref(), Some("late"));
    (actor, folder)
}

/// Why what waits is stopped. A direct one left behind would have every [보내기] refused.
async fn stopped(f: &Fixture) -> Option<PauseReason> {
    let record = f.row("a").await.record;
    assert_eq!(record.direct, None);
    record.paused
}

#[tokio::test]
async fn what_waits_for_an_answer_about_the_folder_is_stopped() {
    let f = Fixture::new();
    let (mut actor, _folder) = unanswered(&f).await;
    actor.open_for_waiting().await;
    assert_eq!(stopped(&f).await, Some(PauseReason::Trust));
}

#[tokio::test]
async fn what_waits_is_stopped_when_the_way_to_its_tool_is_not_stored() {
    let f = Fixture::new();
    let (mut actor, _folder) = unanswered(&f).await;
    // The question about the folder is one for the task.
    let refuses =
        "CREATE TRIGGER nope BEFORE UPDATE ON agents_tasks BEGIN SELECT RAISE(ABORT,'nope'); END";
    let written = f.svc.db.write(|tx| tx.execute_batch(refuses)).await;
    written.expect("owned write");
    actor.open_for_waiting().await;
    assert_eq!(stopped(&f).await, Some(PauseReason::Ended));
}

#[tokio::test]
async fn an_opening_that_the_user_ended_says_nothing_about_resting() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |record| {
        record.process = ChatProcess::Starting;
        record.idle_stopped = true;
    })
    .await;
    let _host = hosted(&f, &mut actor, false, true).await;
    actor.end_tool().await.expect("ended");
    assert_eq!(stands(&f).await, (ChatProcess::Off, true));
    assert!(f.svc.chats.rests("synthetic"));
    let dump = f.dump("a").await;
    assert!(!dump.iter().any(|row| row.contains("idleStopOff")));
}
