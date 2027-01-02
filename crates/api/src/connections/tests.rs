use super::*;
use devbox_core::{Env, Instance, Paths};
use devbox_secrets::{MaskedText, SetSecret, mask::Known};
use serde_json::{Value, json};
use std::time::Duration;
mod fixture;
mod guards;
use fixture::*;

struct Home(String);
impl Env for Home {
    fn var(&self, k: &str) -> Option<String> {
        (k == "HOME").then(|| self.0.clone())
    }
    fn uid(&self) -> u32 {
        1000
    }
}
fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn scrub(mask: &Known, text: &str) -> MaskedText {
    let value = mask.mask(text);
    MaskedText {
        text: value.text,
        count: value.count,
    }
}

struct Setup {
    _dir: tempfile::TempDir,
    s: Arc<Connections>,
    server: Peer,
    c: AgentConnection,
}
impl Setup {
    async fn new(protocol: ExternalProtocol, write: bool) -> Self {
        let dir = tempfile::tempdir().expect("owned");
        let instance = Instance::parse(&format!("test-{}", &uuid()[..8])).expect("instance");
        let paths =
            Paths::resolve(instance, &Home(dir.path().display().to_string())).expect("paths");
        paths.ensure_dirs().expect("owned directories");
        let db = Db::open(
            &paths.db_path,
            &paths.backups_dir,
            "test",
            &[crate::MIGRATIONS, devbox_secrets::MIGRATIONS].concat(),
        )
        .expect("db");
        let secrets = Arc::new(
            SecretsService::with_key(
                db.clone(),
                paths,
                devbox_secrets::crypto::Key::from_bytes([9; 32]),
            )
            .await
            .expect("key"),
        );
        secrets
            .set(SetSecret {
                name: "FIXTURE_TOKEN".into(),
                value: TOKEN.into(),
            })
            .await
            .expect("secret");
        let s = Arc::new(Connections::new(db, Arc::new(Hub::new()), secrets, scrub));
        let server = Peer::start().await;
        let config = ConnectionConfig {
            name: "fixture".into(),
            protocol,
            endpoint: server.endpoint.clone(),
            card_url: None,
            secret_ref: Some("FIXTURE_TOKEN".into()),
            write,
        };
        let saved = s
            .save(SaveConnection {
                id: uuid(),
                expect: 0,
                config,
            })
            .await
            .expect("connection");
        assert!(saved.info.is_none());
        assert!(server.log.lock().expect("log").is_empty());
        let c = s
            .probe(ConnectionKey {
                id: saved.id.clone(),
                version: 1,
            })
            .await
            .expect("probe");
        Self {
            _dir: dir,
            s,
            server,
            c,
        }
    }

    fn intent(&self, text: &str) -> ConnectionIntent {
        ConnectionIntent {
            previous_update: None,
            connection: self.c.id.clone(),
            version: self.c.version,
            nonce: uuid(),
            previous: None,
            origin: None,
            input: Some(ExternalInput {
                message: text.into(),
                answers: vec![],
            }),
        }
    }
    fn key(&self) -> ConnectionKey {
        ConnectionKey {
            id: self.c.id.clone(),
            version: self.c.version,
        }
    }

    async fn review(&self, p: ConnectionIntent) -> ConnectionCommit {
        let preview = self.s.preview(p).await.expect("preview");
        ConnectionCommit {
            intent: preview.intent,
            expect: preview.expect,
        }
    }
    async fn settled(&self, id: &str) -> ExternalTask {
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                let task = self
                    .s
                    .task(ExternalKey {
                        connection: self.c.id.clone(),
                        task: id.into(),
                    })
                    .await
                    .expect("local read");
                if task.header.delivery != ExternalDelivery::Pending {
                    return task;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .expect("final state")
    }
}

#[tokio::test]
async fn lost_input_reply_queries_existing_remote_id_without_replaying_the_message() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let previous =
        f.s.fetch(ExternalFetch {
            id: f.c.id.clone(),
            version: 1,
            remote_id: "q".into(),
            previous: None,
        })
        .await
        .expect("observe question");
    assert_eq!(previous.header.state, ExternalState::InputRequired);
    let mut input = f.intent("reply");
    input.previous = Some(previous.header.id.clone());
    input.previous_update = Some(previous.header.update);
    let commit = f.review(input.clone()).await;
    let mut stale = commit.clone();
    stale.intent.input.as_mut().expect("input").message = "different".into();
    assert!(f.s.commit(stale, false).await.is_err());
    let pending = f.s.commit(commit.clone(), false).await.expect("send once");
    let last = f.settled(&pending.header.id).await;
    assert_eq!(last.header.state, ExternalState::Completed);
    assert_eq!(last.header.delivery, ExternalDelivery::Observed);
    assert!(!serde_json::to_string(&last).expect("json").contains(TOKEN));
    assert_eq!(last.snapshot.artifacts.len(), 1);
    assert_eq!(
        f.s.commit(commit, false)
            .await
            .expect("previous receipt")
            .header
            .id,
        pending.header.id
    );
    input.nonce = uuid();
    let another = f.review(input).await;
    assert!(f.s.commit(another, false).await.is_err());
    assert_eq!(
        f.server
            .log
            .lock()
            .expect("log")
            .iter()
            .filter(|body| body["method"] == "SendMessage")
            .count(),
        1
    );
    f.s.remove(f.key()).await.expect("archive");
    let archived =
        f.s.list(ListConnections { after: None })
            .await
            .expect("list");
    assert!(archived.items[0].archived);
    assert!(archived.items[0].config.secret_ref.is_none());
    assert_eq!(
        f.settled(&pending.header.id).await.header.state,
        ExternalState::Completed
    );
    assert!(f.s.probe(f.key()).await.is_err());
}

#[tokio::test]
async fn ambiguous_first_message_is_kept_without_a_retry_even_after_restarting() {
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let commit = f.review(f.intent("first")).await;
    let id =
        f.s.commit(commit.clone(), false)
            .await
            .expect("accepted")
            .header
            .id;
    let task = f.settled(&id).await;
    assert_eq!(task.header.delivery, ExternalDelivery::Unconfirmed);
    let again = Arc::new(Connections::new(
        f.s.db.clone(),
        f.s.hub.clone(),
        f.s.secrets.clone(),
        scrub,
    ));
    assert_eq!(again.commit(commit, false).await.expect("receipt"), task);
    assert_eq!(f.server.log.lock().expect("log").len(), 1);
}

#[tokio::test]
async fn connection_revision_card_and_explicit_write_setting_are_independent_checks() {
    let f = Setup::new(ExternalProtocol::A2a, false).await;
    assert!(f.s.preview(f.intent("deny")).await.is_err());
    let f = Setup::new(ExternalProtocol::A2a, true).await;
    let p = f.review(f.intent("work")).await;
    f.server
        .read_only
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(f.s.commit(p.clone(), false).await.is_err());
    let mut changed = f.c.config.clone();
    changed.endpoint = "https://new.invalid/".to_owned();
    changed.card_url = None;
    f.s.save(SaveConnection {
        id: f.c.id.clone(),
        expect: 1,
        config: changed,
    })
    .await
    .expect("edit");
    assert!(f.s.commit(p, false).await.is_err());
    assert!(f.s.remove(f.key()).await.is_err());
    assert!(f.server.log.lock().expect("log").is_empty());
}

#[tokio::test]
async fn stream_masks_authentication_and_never_delivers_a_hidden_value() {
    let f = Setup::new(ExternalProtocol::AgUi, true).await;
    let p = f.review(f.intent(&format!("mask {TOKEN}"))).await;
    assert!(
        !p.intent
            .input
            .as_ref()
            .expect("message")
            .message
            .contains(TOKEN)
    );
    let result = f.s.commit(p, false).await.expect("submit");
    let last = f.settled(&result.header.id).await;
    assert_eq!(last.header.delivery, ExternalDelivery::Observed);
    assert_eq!(last.header.state, ExternalState::Completed);
    assert_eq!(last.snapshot.run_id.as_ref(), Some(&last.header.id));
    let row: String =
        f.s.db
            .read(|tx| {
                tx.query_row("SELECT body FROM api_external_tasks LIMIT 1", [], |r| {
                    r.get(0)
                })
            })
            .await
            .expect("body");
    assert!(row.contains("response") && !row.contains(TOKEN));
    assert!(
        !f.server.log.lock().expect("log")[0]
            .to_string()
            .contains(TOKEN)
    );
    let mut input = ExternalInput {
        message: String::new(),
        answers: vec![ExternalAnswer {
            id: "a".into(),
            cancelled: false,
            payload: Some(format!(r#"{{"answer":"\u0066{}"}}"#, &TOKEN[1..])),
        }],
    };
    assert!(
        f.s.filter()
            .await
            .expect("filter")
            .input(&mut input)
            .expect("checked")
            > 0
    );
    assert!(!parse_json(input.answers[0].payload.as_ref().expect("value").as_bytes()).expect("JSON")["answer"].as_str().expect("string").contains(TOKEN));
}

#[tokio::test]
async fn dropping_a_local_stream_is_not_proof_that_the_server_canceled_its_run() {
    let f = Setup::new(ExternalProtocol::AgUi, true).await;
    let sent =
        f.s.commit(f.review(f.intent("hold")).await, false)
            .await
            .expect("send");
    tokio::time::timeout(Duration::from_secs(5), async {
        while f.server.log.lock().expect("log").is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("request");
    assert!(f.s.remove(f.key()).await.is_err());
    let mut cancel = f.intent("");
    cancel.previous = Some(sent.header.id.clone());
    cancel.input = None;
    f.s.commit(f.review(cancel).await, true)
        .await
        .expect("stop");
    let ended = f.settled(&sent.header.id).await;
    assert_eq!(ended.header.delivery, ExternalDelivery::Stopped);
    assert_eq!(ended.header.state, ExternalState::Disconnected);
    assert_eq!(f.server.log.lock().expect("log").len(), 1);
}

#[tokio::test]
async fn replay_of_a_local_answer_masks_secrets_without_any_outbound_request() {
    let f = Setup::new(ExternalProtocol::AgUi, false).await;
    let result =
        f.s.replay(vec![ExternalEvent {
            kind: ExternalEventKind::Answer,
            name: None,
            id: None,
            text: format!("secret {TOKEN}"),
        }])
        .await
        .expect("replay");
    assert!(
        result
            .events
            .last()
            .expect("terminal")
            .contains("RUN_FINISHED")
    );
    assert!(!result.events.join("").contains(TOKEN));
    assert!(f.server.log.lock().expect("log").is_empty());
}
