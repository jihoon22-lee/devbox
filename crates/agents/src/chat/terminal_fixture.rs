//! Every known tool as its scripted stand-in in a terminal, on the tmux server of the fixture, and
//! conversations whose tool is off.

use super::{
    model::ChatRecord,
    test_fixture::Fixture,
    to_terminal::{MovedToTerminal, ToTerminal},
};
use crate::{
    hooks::HookSource,
    model::*,
    past_tests::{had, put, talk},
    service::Result,
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_harness::adapter::rpc::Record;
use devbox_protocol::Fail;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub(super) const TALK: &str = "019b1c2d-0000-7000-8000-000000000001";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tool {
    /// Its profile, which is also its name in the store.
    pub(super) id: &'static str,
    program: &'static str,
    /// Below `crates/harness/fixtures`.
    script: &'static str,
    /// What says where the stand-in keeps its files.
    keeps: Keeps,
    /// The words of the terminal's command before the ID.
    pub(super) asks: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Keeps {
    Variable(&'static str),
    /// `--dir`, after the name of the tool it plays.
    Option,
}

const fn tool(
    id: &'static str,
    program: &'static str,
    script: &'static str,
    keeps: Keeps,
    asks: &'static str,
) -> Tool {
    Tool {
        id,
        program,
        script,
        keeps,
        asks,
    }
}

pub(super) const CODEX: Tool = tool(
    "codex",
    "codex",
    "codex/fake-codex.py",
    Keeps::Variable("CODEX_HOME"),
    "resume",
);
pub(super) const ANTIGRAVITY: Tool = tool(
    "antigravity",
    "agy",
    "acp/fake-acp.py",
    Keeps::Option,
    "--conversation",
);
pub(super) const TOOLS: [Tool; 6] = [
    CODEX,
    tool(
        "claude",
        "claude",
        "claude/fake-claude.py",
        Keeps::Variable("CLAUDE_CONFIG_DIR"),
        "--resume",
    ),
    tool(
        "opencode",
        "opencode",
        "acp/fake-acp.py",
        Keeps::Option,
        "-s",
    ),
    ANTIGRAVITY,
    tool(
        "pi",
        "pi",
        "pi/fake-pi.py",
        Keeps::Variable("PI_CODING_AGENT_DIR"),
        "--session-id",
    ),
    tool(
        "omp",
        "omp",
        "omp/fake-omp.py",
        Keeps::Variable("PI_CODING_AGENT_DIR"),
        "--resume",
    ),
];

/// Every known tool as its stand-in, which has the conversation [`TALK`] in `folder`.
pub(super) struct Place {
    pub(super) f: Fixture,
    pub(super) home: PathBuf,
    pub(super) folder: PathBuf,
}

impl Place {
    pub(super) async fn new() -> Self {
        Self::with_profile(None).await
    }

    pub(super) async fn with_profile(profile: Option<crate::profile::ToolProfile>) -> Self {
        let mut f = Fixture::new();
        if let Some(profile) = profile {
            std::sync::Arc::get_mut(&mut f.svc)
                .expect("own service")
                .profiles
                .push(profile);
        }
        let home = f.svc.paths.home.canonicalize().expect("own home");
        let folder = home.join("work");
        std::fs::create_dir(&folder).expect("work folder");
        let place = Self { f, home, folder };
        // All of them before the first start: one that is missing here may be installed.
        for tool in TOOLS {
            place.stand_in(&tool);
        }
        place.f.svc.initialize().await.expect("initialized");
        place
    }

    fn keeps(&self, tool: &Tool) -> PathBuf {
        self.home.join(format!("fake-{}", tool.id))
    }

    /// Where every lookup finds it.
    fn stand_in(&self, tool: &Tool) {
        let keeps = self.keeps(tool);
        std::fs::create_dir(&keeps).expect("folder of a stand-in");
        self.knows(tool, &self.folder);
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../harness/fixtures")
            .join(tool.script);
        let quoted = |path: &Path| crate::plan::sh_quote(&path.to_string_lossy());
        let (script, dir) = (quoted(&script), quoted(&keeps));
        let run = match tool.keeps {
            Keeps::Variable(name) => format!("{name}={dir} exec python3 -B {script} \"$@\""),
            Keeps::Option => {
                format!(
                    "exec python3 -B {script} --as {} --dir {dir} \"$@\"",
                    tool.id
                )
            }
        };
        let body = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n{run}\n",
            quoted(&keeps.join("starts"))
        );
        let program = self.home.join("fixture-bin").join(tool.program);
        devbox_test_support::write_executable(&program, &body);
    }

    /// The conversation is one of `folder`.
    pub(super) fn knows(&self, tool: &Tool, folder: &Path) {
        let past = json!([{"id":TALK,"folder":folder,"title":"","items":[]}]);
        let script = json!({"words":true,"past":past});
        std::fs::write(self.keeps(tool).join("fake.json"), script.to_string())
            .expect("script of a stand-in");
    }

    /// The arguments of each start on a conversation.
    pub(super) fn starts(&self, tool: &Tool) -> Vec<String> {
        let starts = self.keeps(tool).join("starts");
        let starts = std::fs::read_to_string(starts).unwrap_or_default();
        // OpenCode is asked first which options it has.
        let on_one = starts.lines().filter(|line| *line != "--help");
        on_one.map(str::to_owned).collect()
    }

    pub(super) fn task(&self, id: &str, tool: &Tool) -> AgentTask {
        AgentTask {
            profile: tool.id.into(),
            location: TaskLocation::Directory,
            workdir: self.folder.display().to_string(),
            worktree_path: None,
            branch: None,
            base_branch: None,
            project_id: None,
            ..talk(id, None)
        }
    }

    pub(super) fn record(&self, tool: &Tool, id: &str) -> Option<ChatRecord> {
        if !matches!(tool.id, "pi" | "omp") {
            return had(tool.id, id);
        }
        let record = Record {
            id: id.into(),
            file: self.kept(tool, id),
            folder: self.folder.clone(),
        };
        had(tool.id, &serde_json::to_string(&record).expect("record"))
    }

    /// Where Devbox looks whether the tool still has the conversation `id`.
    fn kept(&self, tool: &Tool, id: &str) -> PathBuf {
        let folder = match tool.id {
            "claude" => self.home.join(".claude/projects/work"),
            _ => self.keeps(tool),
        };
        folder.join(format!("{id}.jsonl"))
    }

    /// A conversation whose tool is off, and which was told something.
    pub(super) async fn chat(&self, id: &str, tool: &Tool) {
        if *tool == CODEX {
            self.rollout(TALK, &self.folder);
        }
        let kept = self.kept(tool, TALK);
        std::fs::create_dir_all(kept.parent().expect("folder")).expect("folder");
        std::fs::write(kept, "").expect("record");
        put(&self.f, self.task(id, tool), self.record(tool, TALK)).await;
    }

    /// What the app server of Codex writes of a conversation (0.180.0), which its terminal
    /// program goes on with.
    pub(super) fn rollout(&self, id: &str, folder: &Path) -> PathBuf {
        let sessions = self.home.join(".codex/sessions/2026/12/25");
        std::fs::create_dir_all(&sessions).expect("sessions");
        let path = sessions.join(format!("rollout-{id}.jsonl"));
        let payload = json!({"id":id,"timestamp":"2026-12-25T00:00:00Z","cwd":folder,
            "originator":"devbox","source":"vscode"});
        let line = json!({"type":"session_meta","payload":payload});
        std::fs::write(&path, format!("{line}\n")).expect("rollout");
        path
    }

    pub(super) async fn moves(&self, id: &str) -> Result<MovedToTerminal> {
        self.f.svc.to_terminal(asked(&self.f.svc, id).await?).await
    }

    pub(super) async fn binding(&self, id: &str) -> Binding {
        let id = id.to_owned();
        let read = self.f.svc.db.read(move |tx| store::binding(tx, &id)).await;
        read.expect("read").expect("binding")
    }

    pub(super) async fn state(&self, id: &str, state: AgentState) -> AgentTask {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let task = self.f.svc.get(id).await.expect("task");
            if task.state == state {
                return task;
            }
            assert!(Instant::now() < end, "{task:?}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// This test's own tmux server.
    pub(super) fn tmux(&self, arguments: &[&str]) -> String {
        let mut command = Command::new("tmux");
        command.args(["-L", self.f.svc.terminal.tmux().socket()]);
        command.env_remove("TMUX").env_remove("TMUX_TMPDIR");
        let output = command.args(arguments).output().expect("tmux");
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Types `words` in the terminal of `task`.
    pub(super) fn types(&self, task: &AgentTask, words: &str) {
        let pane = task.terminal_id.as_deref().expect("terminal");
        self.tmux(&["send-keys", "-t", pane, words, "Enter"]);
    }

    /// The program that runs there has the conversation open.
    pub(super) async fn answers(&self, task: &AgentTask, words: &str) {
        self.types(task, words);
        let pane = task.terminal_id.as_deref().expect("terminal");
        let answer = format!("echo: {words}");
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let shown = self.tmux(&["capture-pane", "-p", "-J", "-t", pane]);
            if shown.contains(&answer) {
                return;
            }
            assert!(Instant::now() < end, "{shown}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    pub(super) fn terminals(&self) -> usize {
        let socket = self.f.svc.terminal.tmux().socket();
        let mut command = Command::new("tmux");
        command.args(["-L", socket, "list-sessions"]);
        command.env_remove("TMUX").env_remove("TMUX_TMPDIR");
        let output = command.output().expect("tmux");
        String::from_utf8_lossy(&output.stdout).lines().count()
    }

    /// A report of the tool's hooks, from the launch that is current.
    pub(super) async fn hears(&self, id: &str, source: HookSource, payload: Value) {
        let report = AgentEventParams {
            agent_id: id.into(),
            launch_id: self.binding(id).await.launch_id,
            source,
            payload: payload.to_string(),
            code: None,
        };
        self.f.svc.event(report).await.expect("report");
    }

    /// One turn, as the connection of the tool reports it, begins and ends.
    pub(super) async fn turn(&self, id: &str, tool: &Tool) {
        let (source, begins, ends) = match tool.id {
            "claude" => (
                HookSource::Claude,
                json!({"hook_event_name":"UserPromptSubmit","session_id":TALK}),
                json!({"hook_event_name":"Stop","session_id":TALK}),
            ),
            "opencode" | "pi" => (
                if tool.id == "pi" {
                    HookSource::Pi
                } else {
                    HookSource::Opencode
                },
                json!({"v":1,"event":"working","sessionId":TALK}),
                json!({"v":1,"event":"idle"}),
            ),
            "antigravity" => (
                HookSource::Antigravity,
                json!({"hookEventName":"PreInvocation","conversationId":TALK}),
                json!({"hookEventName":"Stop","conversationId":TALK}),
            ),
            // Codex tells of the end alone; that a turn began, after the launch, is in its record.
            "codex" => {
                let path = self.rollout(TALK, &self.folder);
                let begun = json!({"type":"event_msg","timestamp":"2099-01-01T00:00:00Z",
                    "payload":{"type":"task_started","turn_id":"turn-1"}});
                let mut file = std::fs::OpenOptions::new()
                    .append(true)
                    .open(path)
                    .expect("rollout");
                writeln!(file, "{begun}").expect("rollout");
                let ended = json!({"type":"agent-turn-complete","thread-id":TALK,
                    "turn-id":"turn-1","cwd":self.folder,"last-assistant-message":"done"});
                (HookSource::Codex, Value::Null, ended)
            }
            other => panic!("{other} tells nothing"),
        };
        if begins.is_null() {
            let end = Instant::now() + Duration::from_secs(30);
            while self.binding(id).await.turn_id.is_none() {
                assert!(Instant::now() < end, "the turn was not found");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        } else {
            self.hears(id, source, begins).await;
        }
        self.state(id, AgentState::Running).await;
        self.hears(id, source, ends).await;
        self.state(id, AgentState::Idle).await;
    }
}

pub(super) async fn asked(svc: &crate::AgentsService, id: &str) -> Result<ToTerminal> {
    let plan = svc.terminal_plan(GetAgent { id: id.into() }).await?.plan;
    let queue = svc.conversation(GetAgent { id: id.into() }).await?.queue;
    Ok(ToTerminal {
        plan,
        id: id.into(),
        generation: 1,
        stop_running: false,
        confirmed: None,
        reservations: Some(
            queue
                .items
                .into_iter()
                .map(|row| (row.id, row.version))
                .collect(),
        ),
    })
}

pub(super) fn held(answer: AgentsError) -> (String, String) {
    match answer {
        AgentsError::ConversationHeld { task, title } => (task, title),
        other => panic!("{other:?}"),
    }
}

pub(super) fn domain<T: std::fmt::Debug>(answer: Result<T>) -> AgentsError {
    match answer {
        Err(Fail::Domain(error)) => error,
        other => panic!("{other:?}"),
    }
}

/// What a command-line task is after its tool ended with code 0.
pub(super) fn has_ended(task: &AgentTask) {
    assert_eq!(task.mode, AgentMode::Cli);
    assert!(task.was_chat && task.tool_exited);
    assert_eq!(task.state, AgentState::Review);
    assert_eq!(task.reason, None);
    assert_eq!(task.terminal_id, None);
    assert_eq!(task.chat, None);
    assert_eq!(task.session_id.as_deref(), Some(TALK));
}
