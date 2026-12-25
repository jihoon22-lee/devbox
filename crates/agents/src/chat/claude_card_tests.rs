//! Replay through the real adapter and the daemon's store. On reconnect the host records come
//! before confirmation of what it wrote.

use super::apply_fixture::event;
use super::requests_tests::{answer, choice, request};
use super::test_fixture::Fixture;
use devbox_harness::adapter::{
    Adapter, Event, Family, FolderSettings, Input, Open, Step, Stream, tool,
};
use devbox_harness::model::{ChatChoice, ChatItemBody, RequestState};
use serde_json::{Value, json};

const ID: &str = "11111111-2222-4333-8444-555555555555";

struct Chat {
    store: Fixture,
    adapter: Box<dyn Adapter>,
}

fn line(adapter: &mut dyn Adapter, value: Value) -> Step {
    adapter.step(Input::Line {
        stream: Stream::Out,
        bytes: value.to_string().as_bytes(),
    })
}

impl Chat {
    async fn running() -> Self {
        let mut adapter = tool(Family::Claude).open(Open {
            generation: 1,
            folder: "/w".into(),
            fresh: ID.into(),
            trust: FolderSettings::NotAsked,
            client: "1.2.3".into(),
            ..Default::default()
        });
        let mut pending = adapter.step(Input::Started).writes;
        let mut opened = false;
        while let Some(write) = pending.pop() {
            adapter.step(Input::Wrote(write.id));
            let sent: Value = serde_json::from_slice(&write.bytes).expect("request");
            let body = match sent["request"]["subtype"].as_str() {
                Some("initialize") => {
                    json!({"claude_code_version":"2.1.357","current_permission_mode":"default"})
                }
                Some("get_settings") => json!({"applied":{},"effective":{},"sources":[]}),
                Some("apply_flag_settings") => json!({}),
                _ => panic!("{sent}"),
            };
            let step = line(
                &mut *adapter,
                json!({"type":"control_response","response":{
                    "subtype":"success","request_id":sent["request_id"],"response":body
                }}),
            );
            opened |= step
                .events
                .iter()
                .any(|e| matches!(e, Event::Opened { .. }));
            if opened {
                break;
            }
            pending.extend(step.writes);
        }
        assert!(opened);
        let store = Fixture::new();
        store.running("a").await;
        let mut chat = Self { store, adapter };
        chat.receive(json!({"type":"system","subtype":"status","status":"requesting"}))
            .await;
        chat
    }

    async fn receive(&mut self, mut value: Value) {
        value["session_id"] = json!(ID);
        let step = line(&mut *self.adapter, value);
        self.store
            .apply("a", step.events.into_iter().map(event).collect())
            .await;
    }

    async fn ask(&mut self, key: &str, agent: Option<&str>) {
        self.receive(json!({"type":"control_request","request_id":key,"request":{
            "subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"},
            "tool_use_id":"c","agent_id":agent}}))
            .await;
    }

    async fn send(&mut self, key: &str, pick: ChatChoice) -> Step {
        let cmd = answer(&self.store, "a", key, choice(pick))
            .await
            .expect("answer")
            .expect("sent");
        let step = self.adapter.step(Input::Do(cmd));
        assert_eq!(step.writes.len(), 1);
        step
    }

    async fn confirm(&mut self, input: Input<'_>) {
        let step = self.adapter.step(input);
        self.store
            .apply("a", step.events.into_iter().map(event).collect())
            .await;
    }
}

#[tokio::test]
async fn a_background_card_survives_a_lost_answer_in_storage() {
    for arrived in [false, true] {
        let mut chat = Chat::running().await;
        for (parent, id, name, input) in [
            (None, "a", "Agent", json!({"description":"d","prompt":"p"})),
            (Some("a"), "c", "Bash", json!({"command":"ls"})),
        ] {
            chat.receive(json!({"type":"assistant","parent_tool_use_id":parent,
                "message":{"id":"msg_1","model":"opus","content":[{"type":"tool_use","id":id,"name":name,"input":input}]}})).await;
        }
        chat.ask("r", Some("a1")).await;
        let sent = chat.send("g1-r", ChatChoice::AllowOnce).await;
        let write = sent.writes[0].id;
        chat.receive(json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"ta","description":"task"}]})).await;
        chat.receive(json!({"type":"system","subtype":"task_started","task_id":"ta","tool_use_id":"a","description":"task"})).await;
        chat.receive(json!({"type":"result","subtype":"success","is_error":false,"result":"ok"}))
            .await;
        let (item, card) = request(&chat.store, "a", "g1-r").await;
        assert!(item.open && item.turn.is_none(), "{item:?}");
        assert!(matches!(card.state, RequestState::Answering { .. }));
        chat.confirm(if arrived {
            Input::Wrote(write)
        } else {
            Input::NotWritten(write)
        })
        .await;
        let items = chat.store.items("a").await;
        let cards: Vec<_> = items
            .iter()
            .filter(|item| matches!(item.body, ChatItemBody::Request(_)))
            .collect();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].open, !arrived);
        if !arrived {
            assert_eq!(
                request(&chat.store, "a", "g1-r").await.1.state,
                RequestState::Open
            );
            chat.send("g1-r", ChatChoice::AllowOnce).await;
        }
    }
}

#[tokio::test]
async fn a_failed_card_stop_leaves_the_other_card_answerable_in_storage() {
    for written in [false, true] {
        let mut chat = Chat::running().await;
        chat.ask("r", None).await;
        chat.ask("s", None).await;
        let sent = chat.send("g1-r", ChatChoice::RefuseAndStop).await;
        let write = &sent.writes[0];
        chat.receive(json!({"type":"control_cancel_request","request_id":"r"}))
            .await;
        if written {
            chat.confirm(Input::Wrote(write.id)).await;
            let sent: Value = serde_json::from_slice(&write.bytes).expect("interrupt");
            chat.receive(json!({"type":"control_response","response":{"subtype":"error","request_id":sent["request_id"],"error":"no"}})).await;
        } else {
            chat.confirm(Input::NotWritten(write.id)).await;
        }
        assert_eq!(
            chat.store.row("a").await.record.stop_answers,
            Vec::<String>::new()
        );
        chat.send("g1-s", ChatChoice::AllowOnce).await;
    }
}
