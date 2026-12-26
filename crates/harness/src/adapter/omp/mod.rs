//! `omp --mode rpc-ui`: JSON lines over pipes, one conversation per process.

mod approval;
mod delegate;
#[cfg(test)]
mod delegate_tests;
mod form;
mod html;
mod items;
mod launch;
mod open;
mod own;
mod recover;
mod rights;
mod skill;
mod stop;
pub mod trust;
mod turn;
mod work;

#[cfg(test)]
mod approval_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod item_tests;
#[cfg(test)]
mod left_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod recover_tests;
#[cfg(test)]
mod skill_tests;
#[cfg(test)]
mod steer_tests;
#[cfg(test)]
mod stop_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod unsettled_tests;
#[cfg(test)]
mod work_tests;

use super::rpc::dialogs::Dialogs;
use super::rpc::left::Left;
use super::rpc::pipe::{Pipe, Why};
use super::rpc::probe::{self, Asks, Opens, Probing};
use super::rpc::settings::Settings;
use super::rpc::talk::Talk;
use super::rpc::{self, Complaint};
use super::{
    Adapter, ChatFeatures, Command, Conversation, Event, FolderSettings, Helper, IgnoredOption,
    ImageForm, Input, Kept, Open, Place, Probe, ProcessStep, Saved, Step, Stream, Support,
    SupportItem, Tool, TrustFiles, WriteKind,
};
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("19.8.11");
const VERSION: u32 = 1;
pub const OMP_MIN_VERSION: &str = "19.8.0";
/// What omp was seen to do with `OMP_MIN_VERSION`.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{No, Unknown, Yes};
    use SupportItem::*;
    [
        (Approval, Yes),
        (Question, Yes),
        (Interrupt, Yes),
        (Steer, Yes),
        (Resume, Yes),
        (History, No),
        (Commands, Yes),
        (Context, Yes),
        (Compact, Yes),
        (Work, Yes),
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
    ]
};

const ASKS: Asks = Asks {
    needs: OMP_MIN_VERSION,
    support: &SUPPORT,
    efforts: open::efforts,
    // omp starts a daemon that all of this user's share, and that outlives the probe by some
    // seconds: a conversation opened then would run its services in it.
    variables: |folder| {
        vec![
            ("OMP_DAEMON_DIR", folder.join("omp-daemon").into()),
            ("OMP_DAEMON_TCP", "".into()),
        ]
    },
    opens: Opens::Ready {
        speaks: open::speaks,
        signed_out: open::signed_out,
        unknown: "unknown flag: --only-mcp",
    },
};

pub struct Omp;

impl Tool for Omp {
    fn delegates(&self) -> crate::delegate::DelegateWay {
        use crate::delegate::DelegateWay;
        if DELEGATION_VERIFIED {
            DelegateWay::OwnLine
        } else {
            DelegateWay::No
        }
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            stops_subagents: false,
            work: true,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
    }

    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        launch::recall(open, place);
        Ok(())
    }

    /// omp loads the `.env` of the folder it starts in.
    fn start_apart(&self, trust: FolderSettings) -> bool {
        trust != FolderSettings::Use
    }

    /// It watches [`trust::SETTINGS`] whatever it was told as it was opened, and what appears
    /// there counts at once: a file that ends approvals, and one that names extensions to load.
    fn reads_folder_again(&self, _open: &Open) -> bool {
        true
    }

    /// An extension it has loaded may stay.
    fn keeps_folder(&self) -> bool {
        true
    }

    fn helpers(&self) -> &'static [Helper] {
        &[Helper {
            name: "omp daemon",
            children: true,
            work: Some("omp"),
        }]
    }

    fn arguments(&self, open: &Open) -> Vec<String> {
        launch::arguments(open)
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust::files(place)
    }

    fn permissions(
        &self,
        trust: FolderSettings,
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        launch::permissions(trust, shown, command)
    }

    fn applies(&self, key: SettingKey, _value: Option<&str>) -> Applies {
        match key {
            SettingKey::Model | SettingKey::Effort => Applies::ByItself,
            SettingKey::Permission => Applies::Reopen,
        }
    }

    fn resume_proven(&self) -> Option<&'static str> {
        RESUME_PROVEN
    }

    /// `--cwd` wins over one of the command, whose folder nobody was asked about. No server has
    /// the last name, so none is started: one would keep omp's daemon for minutes.
    fn probe(&self, _client: &str) -> (Vec<String>, Box<dyn Probe>) {
        let arguments = [
            "--mode",
            "rpc-ui",
            "--cwd=.",
            "--no-lsp",
            "--no-session",
            "--only-mcp=devbox-none",
        ];
        let probing = Probing::new(&ASKS);
        (arguments.map(Into::into).into(), Box::new(probing))
    }

    /// It takes 2 to 5 seconds to come up, and longer with extensions.
    fn probe_limit(&self) -> Duration {
        Duration::from_secs(30)
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "acp",
            "agents",
            "anonymize",
            "auth",
            "auth-broker",
            "auth-gateway",
            "bash",
            "bench",
            "browser-relay",
            "cleanse",
            "clip",
            "collab",
            "commit",
            "completions",
            "compress",
            "config",
            "debug",
            "dry-balance",
            "find",
            "gallery",
            "gc",
            "git",
            "grep",
            "grievances",
            "if-bench",
            "images",
            "install",
            "join",
            "login",
            "models",
            "mv",
            "play",
            "plugin",
            "predict",
            "ps",
            "read",
            "render",
            "render-system",
            "say",
            "search",
            "secrets",
            "session",
            "setup",
            "sh",
            "share",
            "shell",
            "size-bench",
            "skill",
            "spot",
            "ssh",
            "stats",
            "stream",
            "tiny-models",
            "token",
            "toks",
            "ttsr",
            "update",
            "usage",
            "wm-bench",
            "worktree",
            "wrapped",
            "zsh",
        ]
    }

    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        probe::ignored(words, &["--mode", "--print", "-p", "--cwd"])
    }

    fn kept(&self, conversation: &Conversation, _place: &Place<'_>) -> Kept {
        rpc::Record::kept(conversation)
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        rpc::Record::cli_id(conversation)
    }

    fn cli_permission(&self, permission: &str) -> Option<Vec<String>> {
        Some(vec![
            "--approval-mode".into(),
            own::mode(permission)?.into(),
        ])
    }

    fn from_cli(&self, session: &str, stored: &Conversation) -> Option<Conversation> {
        rpc::Record::from_cli(session, stored)
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session(State::new(open)))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        if saved.version != VERSION {
            return None;
        }
        let mut state: State = serde_json::from_str(&saved.state).ok()?;
        state.talk.place(&state.open);
        Some(Box::new(Session(state)))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Opening,
    Opened,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    // No default: a state without it is not loaded.
    open: Open,
    #[serde(default)]
    pipe: Pipe,
    #[serde(default)]
    host: delegate::Host,
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    phase: Phase,
    /// omp has said `ready`.
    #[serde(default)]
    ready: bool,
    /// The end of the standard error, kept only until the tool is open.
    #[serde(default)]
    complaint: Complaint,
    /// Why omp said it cannot open, before `ready`.
    #[serde(default)]
    reason: Option<String>,
    /// The standard error said that nobody is signed in, or that the conversation is gone.
    #[serde(default)]
    signed_out: bool,
    #[serde(default)]
    gone: bool,
    /// Another process writes the conversation.
    #[serde(default)]
    in_use: bool,
    /// The model omp said it chose by itself.
    #[serde(default)]
    standing: Option<String>,
    /// The list of commands has the builtin that ends background work.
    #[serde(default)]
    builtin_jobs: bool,
    #[serde(default)]
    jobs: work::Jobs,
    #[serde(default)]
    talk: Talk,
    #[serde(default)]
    dialogs: Dialogs,
    #[serde(default)]
    rights: rights::Rights,
    /// The calls of `ask` of the latest answer of the model that have not ended.
    #[serde(default)]
    asking: BTreeSet<String>,
    #[serde(default)]
    runs: turn::Runs,
    /// The id of the conversation that was opened.
    #[serde(default)]
    session: String,
    #[serde(default)]
    left: Option<Left>,
    /// The input of the tool is being closed.
    #[serde(default)]
    closed: bool,
}

impl State {
    fn new(open: Open) -> Self {
        let mut talk = Talk::default();
        talk.place(&open);
        Self {
            open,
            pipe: Pipe::default(),
            host: delegate::Host::default(),
            settings: Settings::default(),
            phase: Phase::default(),
            ready: false,
            complaint: Complaint::default(),
            reason: None,
            signed_out: false,
            gone: false,
            in_use: false,
            standing: None,
            builtin_jobs: false,
            jobs: work::Jobs::default(),
            talk,
            dialogs: Dialogs::default(),
            rights: rights::Rights::default(),
            asking: BTreeSet::new(),
            runs: turn::Runs::default(),
            session: String::new(),
            left: None,
            closed: false,
        }
    }
}

pub(super) struct Session(State);

impl Adapter for Session {
    fn can_steer(&self, turn: &str) -> bool {
        self.0.pipe.checks.wait().is_none()
            && self.0.talk.turn.as_ref().is_some_and(|t| t.id == turn)
    }

    fn step(&mut self, input: Input<'_>) -> Step {
        let mut step = Step::default();
        if self.0.left.is_some() {
            self.after_leaving(&mut step, input);
            return step;
        }
        let turns = self.0.talk.turns;
        let wait = self.0.pipe.checks.wait();
        if let Some(wait) = wait
            && (wait.is_zero()
                || matches!(input, Input::Wake)
                || matches!(input, Input::Ended { .. }))
        {
            self.leave(&mut step, rpc::check::UNKNOWN);
            return step;
        }
        let turn = self.turn_id();
        match input {
            Input::Started => self.start(&mut step),
            Input::Line {
                stream: Stream::Out,
                bytes,
            } => self.line(&mut step, bytes),
            Input::Line {
                stream: Stream::Err,
                bytes,
            } => self.complained(bytes),
            Input::Do(Command::Tell { call, error, text }) => {
                self.tell(&mut step, call, error, text)
            }
            Input::Wrote(id) => {
                self.0.host.wrote(&mut step, id);
                match self.0.pipe.wrote(id) {
                    // One that omp took back in the meantime is closed already.
                    Some(WriteKind::Answer(request)) if self.0.dialogs.is_open(&request) => {
                        self.0.rights.settled(&request, true);
                        self.0.dialogs.wrote(&mut step, &request);
                    }
                    Some(WriteKind::Interrupt(turn)) => self.abort_written(&turn),
                    _ => {}
                }
            }
            Input::NotWritten(id) => self.not_written(&mut step, id),
            Input::Do(Command::Set { key, value }) => {
                if self.0.phase == Phase::Opened {
                    self.0.settings.set(&mut step, &mut self.0.pipe, key, value);
                }
            }
            Input::Do(Command::Instruct {
                id,
                content,
                images,
                ..
            }) => {
                // A value of `settings` that applies by itself has already been set.
                if self.0.phase == Phase::Opened {
                    self.instruct(&mut step, id, &content, &images);
                }
            }
            Input::Do(Command::Steer { id, turn, content }) => {
                // Protocol replays also exercise unaddressed prompts. The actor
                // always requires an active, matching turn before submitting.
                if self.0.pipe.checks.wait().is_some()
                    || (!turn.is_empty() && !self.can_steer(&turn))
                {
                    step.events
                        .push(crate::adapter::Event::Returned { instruction: id });
                } else if self.0.phase == Phase::Opened {
                    self.steer(&mut step, id, &content);
                }
            }
            Input::Do(Command::Compact) => {
                if self.0.phase == Phase::Opened {
                    rpc::compact(&mut step, &mut self.0.pipe, &self.0.talk);
                }
            }
            Input::Do(Command::EndWork { work }) => {
                if self.0.phase == Phase::Opened {
                    self.end_work(&mut step, work);
                }
            }
            Input::Do(Command::Answer { request, answer }) => {
                if self.0.phase == Phase::Opened {
                    self.answer(&mut step, &request, &answer);
                }
            }
            Input::Do(Command::Interrupt { turn }) => {
                if self.0.phase == Phase::Opened {
                    self.interrupt(&mut step, turn);
                }
            }
            Input::Close => {
                self.0.closed = true;
                step.process = Some(ProcessStep::CloseInput);
            }
            Input::Ended { .. } => self.ended(&mut step),
            Input::Lost
            | Input::TooLong {
                stream: Stream::Out,
            } => self.distrust(&mut step),
            Input::TooLong {
                stream: Stream::Err,
            }
            | Input::Wake => {}
        }
        if let Some(turn) = turn.filter(|turn| self.turn_id().as_ref() != Some(turn)) {
            self.0.dialogs.over(&mut step, &self.0.pipe, &turn);
            self.0.asking.clear();
            // Its answer must not end a later turn.
            self.0.pipe.give_up(|why| *why == Why::LastText);
        }
        if turns != self.0.talk.turns {
            self.0.pipe.checks.follow(&mut step);
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        self.0
            .left
            .and_then(Left::wait)
            .or_else(|| self.0.pipe.checks.wait())
    }

    fn save(&self) -> Saved {
        // Strings, numbers, UTF-8 paths and maps with such keys always serialize.
        let state = serde_json::to_string(&self.0).unwrap_or_default();
        Saved {
            version: VERSION,
            state,
        }
    }
}

impl Session {
    fn turn_id(&self) -> Option<String> {
        self.0.talk.turn.as_ref().map(|turn| turn.id.clone())
    }

    /// Takes out the failed answers of requests that are closed, which would open them again.
    fn of_open_requests(&self, events: &mut Vec<Event>) {
        events.retain(|event| match event {
            Event::AnswerFailed { request, .. } => self.0.dialogs.is_open(request),
            _ => true,
        });
    }

    fn not_written(&mut self, step: &mut Step, id: u64) {
        self.0.host.not_written(id);
        self.0.pipe.not_written(id, step);
        self.of_open_requests(&mut step.events);
        for event in &step.events {
            match event {
                Event::AnswerFailed { request, .. } => self.0.rights.settled(request, false),
                Event::SettingRefused { .. } => self.0.settings.forget(),
                // Else a later steer of the same text would be taken for this one.
                Event::Returned { instruction } => {
                    self.0.talk.handed.forget(instruction);
                    self.0
                        .runs
                        .held
                        .take_if(|held| held.instruction == *instruction);
                }
                // Else what is asked from now on would be cancelled unseen.
                Event::InterruptFailed { turn } => self.go_on(turn),
                _ => {}
            }
        }
    }
}
