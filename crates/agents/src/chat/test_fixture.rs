//! A service with its own database and tmux socket, and conversations to write.

use super::model::*;
use super::store::{self as chats, ChatRow, ReadChat};
use super::*;
use crate::{
    model::*, profile::ToolProfile, service::AgentsService, state::AgentState, store,
    tracker::Binding,
};
use devbox_core::{Db, Env, Hub, Instance, Migration, Paths};
use devbox_harness::model::ChatItemBody;
use devbox_projects::ProjectsService;
use devbox_terminal::TerminalService;
use rusqlite::Transaction;
use serde_json::json;
use std::sync::Arc;

struct TestEnv(std::path::PathBuf);
impl Env for TestEnv {
    fn var(&self, name: &str) -> Option<String> {
        let path = match name {
            "HOME" => self.0.clone(),
            // Without it the sockets would be in the user's own `/run/user`.
            "XDG_RUNTIME_DIR" => self.0.join("runtime"),
            _ => return None,
        };
        Some(path.display().to_string())
    }
    fn uid(&self) -> u32 {
        1000
    }
}

pub(crate) struct Fixture {
    pub svc: Arc<AgentsService>,
    _root: tempfile::TempDir,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        devbox_test_support::kill_tmux_server(self.svc.terminal.tmux().socket());
    }
}
impl Fixture {
    pub fn new() -> Self {
        let root = tempfile::tempdir().expect("owned fixture");
        let paths = Paths::resolve(
            Instance::parse(&format!(
                "test-chat-{}",
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            ))
            .expect("instance"),
            &TestEnv(root.path().into()),
        )
        .expect("paths");
        paths.ensure_dirs().expect("directories");
        let migrations: Vec<Migration> = crate::MIGRATIONS
            .iter()
            .chain(devbox_projects::MIGRATIONS)
            .chain(devbox_terminal::MIGRATIONS)
            .copied()
            .collect();
        let db = Db::open(&paths.db_path, &paths.backups_dir, "test", &migrations).expect("db");
        let hub = Arc::new(Hub::new());
        let projects = Arc::new(ProjectsService::new(
            db.clone(),
            hub.clone(),
            paths.home.clone(),
            vec![],
        ));
        let terminal = Arc::new(TerminalService::new(
            db.clone(),
            hub.clone(),
            paths.clone(),
            projects.clone(),
            devbox_core::config::TerminalConfig::default(),
        ));
        let shell = crate::command_path::fixture_shell(&paths.home);
        let svc = Arc::new(AgentsService::new(
            db,
            hub,
            paths,
            projects,
            terminal,
            vec![synth()],
            crate::AgentRuntime {
                mask: std::sync::Arc::new(|text| Box::pin(async move { Some(text) })),
                devbox_bin: "/owned/devbox".into(),
                use_scope: false,
                cleanup_after_close: false,
                shell,
                lookups: Arc::new(crate::command_path::LookupCache::stopped()),
                conversations: Default::default(),
            },
        ));
        Self { svc, _root: root }
    }

    /// The daemon started again on the same databases and folders.
    pub fn again(&self) -> Arc<AgentsService> {
        let svc = &self.svc;
        Arc::new(AgentsService::new(
            svc.db.clone(),
            svc.hub.clone(),
            svc.paths.clone(),
            svc.projects.clone(),
            svc.terminal.clone(),
            vec![synth()],
            crate::AgentRuntime {
                mask: std::sync::Arc::new(|text| Box::pin(async move { Some(text) })),
                devbox_bin: "/owned/devbox".into(),
                use_scope: false,
                cleanup_after_close: false,
                shell: svc.shell.clone(),
                lookups: Arc::new(crate::command_path::LookupCache::stopped()),
                conversations: Default::default(),
            },
        ))
    }

    /// A task in the folder of a project's worktree, with its conversation row in generation 1.
    pub async fn chat(&self, id: &str, state: AgentState) -> AgentTask {
        let task = task(id, "chat", state);
        let row = task.clone();
        self.svc
            .db
            .write(move |tx| {
                store::put(tx, &row)?;
                store::put_binding(tx, &row.id, &Binding::new(0))?;
                chats::insert(
                    tx,
                    &ChatRow {
                        id: row.id.clone(),
                        generation: 1,
                        applied_seq: 0,
                        change: 0,
                        record: ChatRecord {
                            tool: "codex".into(),
                            process: ChatProcess::On,
                            ..Default::default()
                        },
                        adapter: None,
                    },
                )
            })
            .await
            .expect("seed");
        task
    }

    /// Writes generation 1 of `id` and expects it to be done.
    pub async fn write<T: Send + 'static>(
        &self,
        id: &str,
        f: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> rusqlite::Result<T>
        + Send
        + 'static,
    ) -> T {
        let written = self
            .svc
            .chat_write(id, 1, move |tx, chat, task| {
                Ok(f(tx, chat, task).expect("write"))
            })
            .await
            .expect("chat_write");
        match written {
            ChatWrite::Done(value) => value,
            _ => panic!("the write was not done"),
        }
    }

    pub async fn row(&self, id: &str) -> ChatRow {
        let id = id.to_owned();
        match self
            .svc
            .db
            .read(move |tx| chats::read(tx, &id))
            .await
            .expect("read")
        {
            ReadChat::Found(row) => *row,
            _ => panic!("no conversation"),
        }
    }

    /// Everything stored of one conversation and its task, as text.
    pub async fn dump(&self, id: &str) -> Vec<String> {
        let id = id.to_owned();
        self.svc
            .db
            .read(move |tx| {
                let mut rows = vec![];
                for sql in [
                    "SELECT body FROM agents_tasks WHERE id=?1",
                    "SELECT generation||' '||applied_seq||' '||change||' '||body||ifnull(adapter,'') FROM agents_chats WHERE id=?1",
                    "SELECT position||key||change||kind||open||body FROM agents_items WHERE chat=?1 ORDER BY position",
                    "SELECT id||state||body FROM agents_instructions WHERE chat=?1 ORDER BY place",
                ] {
                    let mut statement = tx.prepare(sql)?;
                    for row in statement.query_map([&id], |row| row.get::<_, String>(0))? {
                        rows.push(row?);
                    }
                }
                Ok(rows)
            })
            .await
            .expect("dump")
    }
}

/// The profile of a tool that a conversation can be opened with, in so far as there is one.
fn synth() -> ToolProfile {
    serde_json::from_value(json!({
        "id":"synth","label":"synth","command":"synthetic","hooks":"synthetic"
    }))
    .expect("owned profile")
}

pub(crate) fn task(id: &str, mode: &str, state: AgentState) -> AgentTask {
    serde_json::from_value(json!({
        "id":id,"projectId":"p","title":"제목","profile":"codex","baseBranch":"main",
        "branch":"agent/x","worktreePath":"/owned/work","location":"worktree","workdir":"/owned/work",
        "sessionId":null,"terminalId":null,"state":state,"reason":null,"attention":null,"port":20000,
        "prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,
        "updatedMs":0,"closedMs":null,"mode":mode
    }))
    .expect("owned task")
}

pub(crate) fn item(body: ChatItemBody) -> StoredItem {
    StoredItem {
        tail: None,
        own: false,
        by_parent: false,
        at_ms: 1,
        generation: 1,
        turn: None,
        part: 0,
        item: body,
    }
}

pub(crate) fn answer(text: &str) -> StoredItem {
    item(ChatItemBody::Answer {
        text: text.into(),
        questions: vec![],
    })
}

/// The drop of the fixture does it, so it does when a test fails too.
#[tokio::test]
async fn a_fixture_ends_its_tmux_server() {
    let f = Fixture::new();
    let tmux = f.svc.terminal.tmux().clone();
    // Neither of the two starts a server.
    let answers = |asked: &[&str]| {
        let mut command = std::process::Command::new("tmux");
        command.args(["-L", tmux.socket()]).args(asked);
        command.env_remove("TMUX").env_remove("TMUX_TMPDIR");
        command.output().expect("tmux").status.success()
    };
    tmux.start_direct().await.expect("owned server");
    assert!(answers(&["show-options", "-g"]));
    drop(f);
    let left = answers(&["kill-server"]);
    assert!(!left, "{} was left", tmux.socket());
}
