//! A conversation that goes on in the terminal of its task, with the scripted tool of any of the
//! tools. No other program than the stand-in is started there.

use super::{
    chat::{Chat, PATIENCE, get, items_when, of_kind, start, state, task_when},
    codex::Codex,
    scripted::Scripted,
};
use devbox_cli::client::{Client, ClientError};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A new conversation whose first instruction was answered.
pub async fn answered(client: &Client, request: Value) -> String {
    let id = start(client, request).await;
    answers(client, &id).await;
    id
}

/// The conversation has an answer and waits for the next instruction.
pub async fn answers(client: &Client, id: &str) {
    let some = |items: &[Value]| !of_kind(items, "answer").is_empty();
    items_when(client, id, some).await;
    state(client, id, "idle").await;
}

/// The parameters of `agents.to_terminal` in the first generation.
pub async fn to_terminal(client: &Client, id: &str) -> Value {
    let plan = super::chat::call(client, "agents.terminal_plan", json!({"id":id})).await;
    let state = super::chat::call(client, "agents.conversation", json!({"id":id})).await;
    let reservations: Vec<_> = state["queue"]["items"]
        .as_array()
        .expect("queue")
        .iter()
        .filter(|row| row["state"] == "queued")
        .map(|row| json!([row["id"], row["version"]]))
        .collect();
    json!({"id":id,"generation":1,"plan":plan["plan"],"stopRunning":false, "reservations": reservations})
}

/// The answer once it is known what the task runs. The daemon of most tests has no scopes: any
/// process of this PC that hides its environment while it starts or ends may be one of the task's.
/// Codex is asked for its work only when a turn is over. What is not known counts as running.
pub async fn once_known(client: &Client, method: &str, params: Value) -> Value {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let (code, detail) = match client.raw_call(method, params.clone(), None).await {
            Ok(body) => return serde_json::from_str(&body).expect("JSON"),
            Err(ClientError::Rpc { code, detail, .. }) => (code, detail),
            Err(error) => panic!("{method}: {error}"),
        };
        let detail: Value = detail.map_or(Value::Null, |detail| {
            serde_json::from_str(detail.get()).expect("JSON")
        });
        let unknown = match code.as_str() {
            "agents.work_running" => detail["known"] == false && detail["total"] == 0,
            "agents.past_unavailable" => detail["reason"] == "running",
            _ => false,
        };
        assert!(
            unknown && Instant::now() < deadline,
            "{method}: {code} {detail}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The answer to the move of `id`, whose terminal has opened.
pub async fn moves(client: &Client, id: &str) -> Value {
    let answer = once_known(client, "agents.to_terminal", to_terminal(client, id).await).await;
    let task = &answer["task"];
    assert_eq!(task["mode"], "cli", "{answer}");
    assert_eq!(task["wasChat"], true, "{answer}");
    assert!(task["terminalId"].is_string(), "{answer}");
    answer
}

fn pane(task: &Value) -> &str {
    task["terminalId"].as_str().expect("terminal")
}

impl Chat {
    pub fn types(&self, task: &Value, words: &str) {
        let keys = ["send-keys", "-t", pane(task), words, "Enter"];
        self.daemon.tmux(&keys);
    }

    /// The program in the terminal of `task` answers `words`.
    pub async fn answers_there(&self, task: &Value, words: &str) {
        self.types(task, words);
        let answer = format!("echo: {words}");
        let deadline = Instant::now() + PATIENCE;
        loop {
            let shown = ["capture-pane", "-p", "-J", "-t", pane(task)];
            let shown = self.daemon.tmux(&shown);
            if shown.contains(&answer) {
                return;
            }
            assert!(Instant::now() < deadline, "{shown}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Only the program ends there. The task stays open.
    pub async fn leaves_there(&self, client: &Client, task: &Value) {
        self.types(task, "exit");
        let id = task["id"].as_str().expect("ID");
        task_when(client, id, |task| task["toolExited"] == true).await;
        assert_eq!(get(client, id).await["state"], "review");
    }

    /// The programs that were started with the conversation `session` as an argument of its own.
    pub fn in_terminal(&self, session: &Value) -> Vec<i32> {
        self.processes(session.as_str().expect("session"))
    }

    /// The conversation of the tool that the task `id` has.
    pub async fn conversation_of(&self, id: &str) -> Value {
        let sql = format!("SELECT body FROM agents_chats WHERE id='{id}'");
        let body: Value = serde_json::from_str(&self.query(&sql).await[0]).expect("record");
        body["conversation"].clone()
    }
}

impl Codex {
    /// What the app server of Codex 0.180.0 begins the record of a thread with. The scripted one
    /// writes none, and Devbox opens no terminal on a thread without it.
    pub fn writes_rollout(&self, thread: &str) {
        let folder = self
            .chat
            .daemon
            .home
            .path()
            .join(".codex/sessions/2026/12/25");
        std::fs::create_dir_all(&folder).expect("sessions");
        let payload = json!({"id":thread,"timestamp":"2026-12-25T00:00:00Z",
            "cwd":self.chat.folder,"originator":"devbox","source":"vscode"});
        let line = json!({"type":"session_meta","payload":payload});
        std::fs::write(
            folder.join(format!("rollout-{thread}.jsonl")),
            format!("{line}\n"),
        )
        .expect("rollout");
    }
}

impl Scripted {
    /// Moves the conversation of `id`, and its answer.
    pub async fn moves(&self, client: &Client, id: &str) -> Value {
        if let Self::Codex(codex) = self {
            let conversation = codex.chat.conversation_of(id).await;
            codex.writes_rollout(conversation["id"].as_str().expect("thread"));
        }
        moves(client, id).await
    }

    /// How often a program opened a conversation that another one had open. Codex refuses that by
    /// itself, and the others let it happen.
    pub fn overlaps(&self) -> usize {
        let folder = match self {
            Self::Claude(one) => &one.config,
            Self::Acp(one) => &one.dir,
            Self::Rpc(one) => &one.dir,
            Self::Codex(one) => {
                let received = one.received();
                let refused = received.iter().filter(|line| line.get("refused").is_some());
                return refused.count();
            }
        };
        let log = std::fs::read_to_string(folder.join("overlap.log"));
        log.unwrap_or_default().lines().count()
    }
}
