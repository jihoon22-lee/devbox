//! What comes while an actor looks whether its tool may be ended.

use super::{
    super::{
        idle_tests::rested,
        model::{ChatProcess, ChatRecord, SubmitHow, SubmitInstruction},
        restore::Scopes,
        store as chats,
        test_fixture::Fixture,
    },
    Actor, ActorMessage,
};
use crate::{state::AgentState, store};
use devbox_harness::{
    adapter::{self, ChatContent, Family, Open},
    client::HostTarget,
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

/// A host whose tool ends when it is told to. Answers the lines it was given for the tool.
fn host(target: &HostTarget) -> mpsc::UnboundedReceiver<String> {
    let folder = target.socket.parent().expect("folder");
    std::fs::create_dir_all(folder).expect("owned folder");
    let listener = UnixListener::bind(&target.socket).expect("owned socket");
    let hello = FromHost::Hello {
        protocol: PROTOCOL,
        task: target.task.clone(),
        generation: target.generation,
        // No process has it, so none can be signalled.
        host_pid: u32::MAX,
        first_seq: 1,
        next_seq: 1,
        last_write: 0,
    };
    let end = FromHost::Entry {
        seq: 1,
        at_ms: 1,
        entry: Entry::End {
            code: Some(0),
            signal: None,
        },
    };
    let (told, lines) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("connection");
        while let Ok(Some((message, body))) = read_frame::<ToHost>(&mut stream).await {
            match message {
                ToHost::Hello { .. } => {
                    write_frame(&mut stream, &hello, &[]).await.expect("hello");
                }
                ToHost::Write { .. } => {
                    let line = String::from_utf8(body).expect("UTF-8");
                    let closes = line.contains("\"close\"");
                    let _ = told.send(line);
                    if closes {
                        write_frame(&mut stream, &end, &[]).await.expect("end");
                    }
                }
                ToHost::Ack { seq: 1 } => return,
                _ => {}
            }
        }
    });
    lines
}

/// A conversation that nobody has used for longer than it may rest, with its host.
async fn resting(
    f: &Fixture,
) -> (
    Actor,
    mpsc::UnboundedSender<ActorMessage>,
    mpsc::UnboundedReceiver<String>,
) {
    let mut task = f.chat("a", AgentState::Idle).await;
    task.profile = "synth".into();
    let written = f.svc.db.write(move |tx| store::put(tx, &task)).await;
    written.expect("owned write");
    let open = Open {
        generation: 1,
        ..Default::default()
    };
    let saved = adapter::tool(Family::Synthetic).open(open.clone()).save();
    f.write("a", move |tx, chat, _| {
        chat.adapter = Some(saved);
        chat.record = ChatRecord {
            open: Some(open),
            started: true,
            work: Some(Vec::new()),
            ..rested()
        };
        chats::update(tx, chat)
    })
    .await;
    let (sender, messages) = mpsc::unbounded_channel();
    let mut actor = Actor::new(f.svc.clone(), "a".into(), messages);
    let lines = host(&actor.target(1));
    actor.attach(&Scopes::NotAsked).await;
    assert!(actor.link.is_some(), "connected");
    actor.rest.used = Instant::now() - Duration::from_secs(2 * 60 * 60);
    (actor, sender, lines)
}

#[tokio::test]
async fn an_instruction_during_the_look_goes_to_the_present_tool() {
    let f = Fixture::new();
    let (mut actor, sender, mut lines) = resting(&f).await;
    let (reply, answered) = oneshot::channel();
    let request = SubmitInstruction {
        id: "a".into(),
        request_id: "go".into(),
        generation: 1,
        content: ChatContent::Text { text: "go".into() },
        how: SubmitHow::Send,
        trust: None,
    };
    let sent = sender.send(ActorMessage::Submit { request, reply });
    assert!(sent.is_ok());
    actor.rest().await;
    soon(answered).await.expect("answer").expect("taken");
    let line = soon(lines.recv()).await.expect("a line for the tool");
    assert!(line.contains("\"instruct\""), "{line}");
    // It was used, so it is not looked at again at once.
    assert!(actor.rests_at().is_some_and(|at| at > Instant::now()));
    drop(actor);
    assert_eq!(soon(lines.recv()).await, None, "nothing told it to close");
    let record = f.row("a").await.record;
    assert_eq!(
        (record.process, record.idle_stopped),
        (ChatProcess::On, false)
    );
}

#[tokio::test]
async fn without_one_the_same_tool_is_ended() {
    let f = Fixture::new();
    let (mut actor, _sender, mut lines) = resting(&f).await;
    assert!(actor.rests_at().is_some_and(|at| at <= Instant::now()));
    actor.rest().await;
    let line = soon(lines.recv()).await.expect("a line for the tool");
    assert!(line.contains("\"close\""), "{line}");
    let record = f.row("a").await.record;
    assert_eq!(
        (record.process, record.idle_stopped),
        (ChatProcess::Off, true)
    );
    assert!(record.work.is_none());
}
