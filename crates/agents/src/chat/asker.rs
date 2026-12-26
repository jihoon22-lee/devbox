//! Delegation records share the transaction of their host sequence number.
//! Only the work to do once it commits leaves this module.
use super::{apply, model::ChatRecord, store::ChatRow};
use crate::{
    AgentsService,
    delegation::{
        CONNECT,
        calls::{self, AskedAs},
        seats::Caller,
        settings::DelegateLink,
    },
    service::now_ms,
};
use devbox_harness::{
    client::Received,
    delegate::{Asked, DelegateWay},
    model::{NoticeCode, NoticeLevel},
    wire::{AskerState, Entry},
};
use rusqlite::Transaction;
use tokio::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Run(Caller),
    Refuse(String, &'static str),
}

fn set(record: &mut ChatRecord, state: DelegateLink) {
    record.announce |= record.delegate != state;
    record.delegate = state;
}

pub(super) fn reset(record: &mut ChatRecord) {
    set(record, DelegateLink::Off);
    record.opened_ms = None;
    record.delegate_again = false;
    record.grant = None;
    record.lost_turn = false;
}

pub(super) fn opening(record: &mut ChatRecord, attached: bool, way: DelegateWay) {
    reset(record);
    if attached {
        set(record, DelegateLink::Waiting);
        record.delegate_again = matches!(way, DelegateWay::Server { again: true, .. });
    }
}

pub(super) fn ended(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    if chat.record.delegate != DelegateLink::Off {
        calls::over(tx, chat, chat.generation, None)?;
    }
    reset(&mut chat.record);
    Ok(())
}

impl AgentsService {
    pub(super) fn connect_until(&self, record: &ChatRecord) -> Option<Instant> {
        if record.delegate != DelegateLink::Waiting {
            return None;
        }
        let limit = self
            .test_limit("DEVBOX_TEST_CONNECT_MS")
            .unwrap_or(CONNECT)
            .min(CONNECT);
        let elapsed = now_ms().saturating_sub(record.opened_ms?).max(0);
        Some(Instant::now() + limit.saturating_sub(Duration::from_millis(elapsed as u64)))
    }
}

pub(super) fn registered(record: &mut ChatRecord, on: bool) {
    if record.delegate != DelegateLink::Off {
        set(
            record,
            if on {
                DelegateLink::On
            } else {
                DelegateLink::Missing
            },
        );
    }
}

pub(super) fn expired(record: &mut ChatRecord) {
    if record.delegate == DelegateLink::Waiting && record.opened_ms.is_some() {
        set(record, DelegateLink::Missing);
    }
}

pub(super) fn entry(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    received: Received,
) -> rusqlite::Result<()> {
    let generation = chat.generation;
    let record = &mut chat.record;
    if record.delegate == DelegateLink::Off
        || !record
            .open
            .as_ref()
            .is_some_and(|open| open.generation == generation && open.delegate.is_some())
    {
        return Ok(());
    }
    match received.entry {
        Entry::Asker { state } => {
            record.announce = true;
            match state {
                AskerState::Came => set(record, DelegateLink::On),
                AskerState::Left if record.delegate_again => {}
                AskerState::Left => set(record, DelegateLink::Missing),
                AskerState::Refused { .. } => {
                    if record.delegate != DelegateLink::On {
                        set(record, DelegateLink::Missing);
                    }
                    let turn = record.turn.as_ref().map(|turn| turn.id.clone());
                    apply::notice(
                        tx,
                        chat,
                        received.at_ms,
                        turn,
                        NoticeLevel::Warning,
                        NoticeCode::AskerRefused,
                        "",
                    )?;
                }
            }
        }
        Entry::Asked { call, name } => {
            let Ok(arguments) = String::from_utf8(received.body) else {
                record
                    .dispatch
                    .push(Action::Refuse(call, crate::delegation::text::UNREADABLE));
                return Ok(());
            };
            let ask = Asked {
                call,
                name,
                arguments,
            };
            match calls::asked_at(tx, chat, &ask, received.seq)? {
                AskedAs::New(from) => chat.record.dispatch.push(Action::Run(from)),
                AskedAs::Again(Some(_)) => chat.record.tells.push(ask.call),
                AskedAs::Again(None) => {}
                AskedAs::Other(text) => chat.record.dispatch.push(Action::Refuse(ask.call, text)),
            }
        }
        Entry::AskOver { call } => {
            calls::over(tx, chat, generation, Some(&call))?;
        }
        Entry::Told { call } => calls::told(tx, chat, generation, &call)?,
        _ => unreachable!(),
    }
    Ok(())
}

impl AgentsService {
    pub(super) fn remove_asker(&self, id: &str, generation: u32) {
        use std::{fs, os::unix::fs::FileTypeExt};
        let socket = self.paths.agent_ask_socket(id, generation);
        let script = socket.with_extension("js");
        if socket
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            let _ = fs::remove_file(socket);
        }
        if script.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let _ = fs::remove_file(script);
        }
    }

    /// The host listens before it starts its server. A failed greeting or
    /// an unreadable socket is not evidence of death.
    pub(super) async fn clean_asker(&self, id: &str, generation: u32) {
        let host = self.paths.agent_socket(id, generation);
        if super::actor::gone(&host, Duration::ZERO).await {
            self.remove_asker(id, generation);
        }
    }

    pub(super) async fn remove_stale_askers(&self) {
        let Ok(files) = std::fs::read_dir(&self.paths.agent_sockets) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name();
            let Some((short, number)) = name.to_str().and_then(|n| {
                n.strip_suffix(".ask")
                    .or_else(|| n.strip_suffix(".js"))?
                    .split_once('-')
            }) else {
                continue;
            };
            if short.len() != 12
                || !short
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                continue;
            }
            let Ok(generation) = number.parse::<u32>() else {
                continue;
            };
            if generation.to_string() != number {
                continue;
            }
            let id = format!("a{short}");
            self.clean_asker(&id, generation).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{
        apply::Change,
        apply_fixture::{completed, record, started},
        test_fixture::Fixture,
    };
    use devbox_harness::{
        adapter::Open,
        delegate::{Delegate, ServerParent},
    };
    use std::os::unix::{fs::symlink, net::UnixListener};

    async fn waiting(f: &Fixture) {
        f.running("parent").await;
        f.write("parent", |_, chat, _| {
            opening(
                &mut chat.record,
                true,
                DelegateWay::Server {
                    parent: ServerParent::Tool,
                    again: true,
                },
            );
            chat.record.open = Some(Open {
                generation: 1,
                delegate: Some(Delegate {
                    file: None,
                    server: "mine".into(),
                    program: String::new(),
                    arguments: vec![],
                }),
                ..Default::default()
            });
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_refused_registration_owns_nothing() {
        use super::super::apply_fixture::{event, item};
        use devbox_harness::{
            adapter::Event,
            model::{ChatItemBody, ItemStatus},
        };
        let f = Fixture::new();
        waiting(&f).await;
        f.write("parent", |_, chat, _| {
            opening(&mut chat.record, true, DelegateWay::OwnLine);
            let open = chat.record.open.as_mut().expect("open");
            open.delegate.as_mut().expect("host tools").server.clear();
            Ok(())
        })
        .await;
        let tool = |key: &str| {
            item(
                key,
                None,
                false,
                ChatItemBody::Tool {
                    server: None,
                    name: "devbox_start_child".into(),
                    input: String::new(),
                    output: Default::default(),
                    status: ItemStatus::Done,
                },
            )
        };
        f.apply(
            "parent",
            vec![
                tool("pending"),
                event(Event::Delegates(true)),
                tool("ours"),
                event(Event::Delegates(false)),
                tool("user"),
            ],
        )
        .await;
        assert_eq!(f.row("parent").await.record.delegate, DelegateLink::Missing);
        let items = f.items("parent").await;
        assert_eq!(
            items.iter().map(|i| i.own).collect::<Vec<_>>(),
            [false, true, false]
        );
        assert!(matches!(&items[2].body,ChatItemBody::Tool{name,..} if name=="devbox_start_child"));
    }

    #[tokio::test]
    async fn a_restarted_timer_uses_the_first_opened_time() {
        let f = Fixture::new();
        waiting(&f).await;
        assert!(f.svc.connect_until(&f.row("parent").await.record).is_none());
        f.write("parent", |_, chat, _| {
            chat.record.opened_ms = Some(now_ms() - 30_000);
            Ok(())
        })
        .await;
        let read = f.row("parent").await.record;
        assert!(f.again().connect_until(&read).expect("waiting deadline") <= Instant::now());
        f.apply("parent", vec![Change::ConnectExpired]).await;
        let read = f.row("parent").await.record;
        assert_eq!(read.delegate, DelegateLink::Missing);
        assert!(f.svc.connect_until(&read).is_none());
        let came = record(
            1,
            Entry::Asker {
                state: AskerState::Came,
            },
            "",
        );
        f.apply("parent", vec![Change::Entry(came), Change::ConnectExpired])
            .await;
        assert_eq!(f.row("parent").await.record.delegate, DelegateLink::On);
    }

    #[tokio::test]
    async fn a_call_is_settled_in_its_own_turn_even_in_a_single_batch() {
        let f = Fixture::new();
        waiting(&f).await;
        let question = record(
            1,
            Entry::Asked {
                call: "1".into(),
                name: "list_targets".into(),
            },
            "{}",
        );
        let batch = [(
            question.clone(),
            vec![
                started("first"),
                Change::Entry(question),
                completed("first"),
                started("second"),
            ],
        )];
        f.feed("parent", &batch).await;
        f.feed("parent", &batch).await;
        assert_eq!(f.row("parent").await.applied_seq, 1);
        f.write("parent", |tx, chat, _| {
            let reply = calls::pending(tx, &chat.id, 1, "1")?.expect("settled reply");
            assert!(reply.error);
            assert_eq!(reply.text, crate::delegation::text::NO_TURN);
            entry(tx, chat, record(2, Entry::AskOver { call: "1".into() }, ""))?;
            assert!(calls::pending(tx, &chat.id, 1, "1")?.is_none());
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn only_generation_files_of_dead_hosts_are_removed() {
        let f = Fixture::new();
        let paths = &f.svc.paths;
        let dir = &paths.agent_sockets;
        std::fs::create_dir_all(dir).expect("socket folder");
        let id = "a0123456789ab";
        let socket = paths.agent_ask_socket(id, 1);
        drop(UnixListener::bind(&socket).expect("stale socket"));
        let file = socket.with_extension("js");
        std::fs::write(&file, "").expect("script");
        let link = paths.agent_ask_socket(id, 2).with_extension("js");
        symlink(&file, &link).expect("unrelated link");
        let other = dir.join("0123456789ab-01.js");
        std::fs::write(&other, "").expect("foreign file");
        let regular = paths.agent_ask_socket(id, 3);
        std::fs::write(&regular, "").expect("file in place of a socket");
        f.svc.remove_stale_askers().await;
        assert!(!socket.exists() && !file.exists());
        assert!(link.is_symlink() && regular.exists() && other.exists());
    }
}

#[cfg(test)]
mod lost_tests {
    use crate::chat::{
        apply::Change,
        apply_fixture::{record, started},
        calls_tests::{setup, start},
    };
    use crate::delegation::{calls, text};
    use devbox_harness::wire::Entry;

    #[tokio::test]
    async fn losing_the_turn_start_does_not_lend_work_to_a_later_turn() {
        let f = setup().await;
        f.write("p", |_, chat, _| {
            chat.record.turn = None;
            chat.record.awaiting_turn = Some("accepted".into());
            Ok(())
        })
        .await;
        start(&f, "before").await;
        f.apply(
            "p",
            vec![Change::Entry(record(3, Entry::Lost { from: 1, to: 2 }, ""))],
        )
        .await;
        f.write("p", |tx, chat, _| {
            let after = devbox_harness::delegate::Asked {
                call: "after".into(),
                name: "start_child".into(),
                arguments: "{}".into(),
            };
            calls::asked(tx, chat, &after)?;
            Ok(())
        })
        .await;
        f.apply("p", vec![started("later")]).await;
        f.write("p", |tx, _, _| {
            for id in ["before", "after"] {
                assert_eq!(
                    calls::pending(tx, "p", 1, id)?.expect("refusal").text,
                    text::NO_TURN
                );
            }
            Ok(())
        })
        .await;
    }
    #[tokio::test]
    async fn an_expired_turn_wait_survives_a_reconnect() {
        let f = setup().await;
        f.write("p", |_, chat, _| {
            chat.record.turn = None;
            chat.record.awaiting_turn = Some("unconfirmed".into());
            Ok(())
        })
        .await;
        let from = start(&f, "waiting").await;
        f.write("p", |tx, _, _| {
            tx.execute_batch("UPDATE agents_calls SET body=json_set(body,'$.turnUntil',1)")
        })
        .await;
        tokio::time::timeout(std::time::Duration::from_secs(2), f.again().run_call(from))
            .await
            .expect("bounded wait");
        f.apply("p", vec![started("later")]).await;
        f.write("p", |tx, _, _| {
            assert_eq!(
                calls::pending(tx, "p", 1, "waiting")?
                    .expect("refusal")
                    .text,
                text::NO_TURN
            );
            Ok(())
        })
        .await;
    }
}
