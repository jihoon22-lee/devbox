//! `pi --mode rpc`: JSON lines over pipes, one conversation per process.

mod items;
mod open;
mod recover;
pub mod trust;
mod turn;

#[cfg(test)]
mod delegate_tests;
#[cfg(test)]
mod item_tests;
#[cfg(test)]
mod left_tests;
#[cfg(test)]
mod loss_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod recover_tests;
#[cfg(test)]
mod steer_tests;
#[cfg(test)]
mod stop_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod turn_tests;

#[cfg(test)]
pub(in crate::adapter) use open::efforts;

use super::rpc::dialogs::Dialogs;
use super::rpc::left::Left;
use super::rpc::pipe::{Pipe, Why};
use super::rpc::probe::{self, Asks, Opens, Probing};
use super::rpc::settings::Settings;
use super::rpc::talk::Talk;
use super::rpc::{self, Complaint};
use super::{
    Adapter, ChatFeatures, Command, Conversation, Event, FolderSettings, IgnoredOption, ImageForm,
    Input, Kept, Open, Place, Probe, ProcessStep, Saved, Step, Stream, Support, SupportItem, Tool,
    TrustFiles, WriteKind,
};
use crate::model::{Applies, PermissionChoice, SettingKey};
use recover::Held;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("1.11.0");
const VERSION: u32 = 1;
pub const PI_MIN_VERSION: &str = "1.10.0";
/// The only value of the permission: Pi asks before nothing.
const UNASKED: &str = "unasked";
/// What Pi was seen to do with `PI_MIN_VERSION`.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{No, Unknown, Yes};
    use SupportItem::*;
    [
        (Approval, No),
        (Question, Yes),
        (Interrupt, Yes),
        (Steer, Yes),
        (Resume, Yes),
        (History, No),
        (Commands, Yes),
        (Context, Yes),
        (Compact, Yes),
        (Work, No),
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
    ]
};

const ASKS: Asks = Asks {
    needs: PI_MIN_VERSION,
    support: &SUPPORT,
    efforts: open::efforts,
    variables: |_| Vec::new(),
    opens: Opens::AtOnce {
        unheard: open::ASKED,
    },
};
/// The options of the command that lose against ours, whichever conversation is opened. `--continue`
/// and its like do not: Pi ends when a new conversation has one.
const OVERRIDDEN: [&str; 7] = [
    "--mode",
    "--print",
    "-p",
    "--approve",
    "-a",
    "--no-approve",
    "-na",
];

pub struct Pi;

/// Checked before launching the tool, before it can load a stored record.
pub fn refused_resume(open: &Open) -> Option<&'static str> {
    open::refusal(open)
}

impl Tool for Pi {
    fn delegates(&self) -> crate::delegate::DelegateWay {
        use crate::delegate::{DelegateWay, ServerParent};
        if DELEGATION_VERIFIED {
            DelegateWay::Server {
                parent: ServerParent::Tool,
                again: true,
            }
        } else {
            DelegateWay::No
        }
    }

    fn delegate_file(&self, delegate: &crate::delegate::Delegate) -> Option<String> {
        use serde_json::json;
        Some(format!(
            "export default function (pi) {{ pi.registerMcpServer({}, {{command: {}, args: {}, exposure: \"direct\", timeout: 120}}); }}",
            json!(delegate.server),
            json!(delegate.program),
            json!(delegate.arguments),
        ))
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
            work: false,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Bytes
    }

    /// Pi's record has no id of our instructions, so none can be found, and what is left here
    /// would be taken as found.
    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        open.pi_home = open::default_home(place);
        open.unsettled.clear();
        Ok(())
    }

    fn arguments(&self, open: &Open) -> Vec<String> {
        open::arguments(open)
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust::files(place)
    }

    fn permissions(
        &self,
        _trust: FolderSettings,
        _shown: &[PathBuf],
        _command: &str,
    ) -> Vec<PermissionChoice> {
        vec![PermissionChoice {
            value: UNASKED.into(),
            label: "묻지 않고 실행".into(),
            note:
                "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다."
                    .into(),
        }]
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

    /// Nothing of a folder is read and no file is left.
    fn probe(&self, _client: &str) -> (Vec<String>, Box<dyn Probe>) {
        let arguments = ["--mode", "rpc", "--no-approve", "--no-session"];
        let probing = Probing::new(&ASKS);
        (arguments.map(Into::into).into(), Box::new(probing))
    }

    /// It loads every extension before it answers: 19 to 28 seconds where many were installed.
    fn probe_limit(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "install",
            "remove",
            "uninstall",
            "update",
            "list",
            "config",
            "auth",
            "mcp",
        ]
    }

    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        probe::ignored(words, &OVERRIDDEN)
    }

    fn kept(&self, conversation: &Conversation, _place: &Place<'_>) -> Kept {
        rpc::Record::kept(conversation)
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        rpc::Record::cli_id(conversation)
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
    settings: Settings,
    #[serde(default)]
    phase: Phase,
    /// The end of the standard error, kept only until the tool is open.
    #[serde(default)]
    complaint: Complaint,
    /// An extension asked something while Pi was opening. Pi hears no answer then.
    #[serde(default)]
    asked_while_opening: bool,
    /// The model Pi said it chose by itself.
    #[serde(default)]
    standing: Option<String>,
    #[serde(default)]
    talk: Talk,
    #[serde(default)]
    dialogs: Dialogs,
    /// The id of the conversation that was opened.
    #[serde(default)]
    session: String,
    /// The hashes of the prompts that are not answered, by the number of their command.
    #[serde(default)]
    sent: BTreeMap<u64, String>,
    #[serde(default)]
    held: Option<Held>,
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
            settings: Settings::default(),
            phase: Phase::default(),
            complaint: Complaint::default(),
            asked_while_opening: false,
            standing: None,
            talk,
            dialogs: Dialogs::default(),
            session: String::new(),
            sent: BTreeMap::new(),
            held: None,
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
                    && self.0.dialogs.wait().is_none_or(|other| wait <= other)
                || matches!(input, Input::Ended { .. }))
        {
            self.leave(&mut step, rpc::check::UNKNOWN);
            return step;
        }
        if !matches!(input, Input::Wake) {
            self.0.dialogs.expire(&mut step);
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
            Input::Wrote(id) => match self.0.pipe.wrote(id) {
                Some(WriteKind::Answer(request)) => self.0.dialogs.wrote(&mut step, &request),
                Some(WriteKind::Interrupt(turn)) => self.abort_written(&mut step, &turn),
                _ => {}
            },
            Input::NotWritten(id) => self.not_written(&mut step, id),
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
            Input::Do(Command::Set { key, value }) => {
                if self.0.phase == Phase::Opened {
                    self.0.settings.set(&mut step, &mut self.0.pipe, key, value);
                }
            }
            Input::Do(Command::Answer { request, answer }) => {
                if self.0.phase == Phase::Opened {
                    let State {
                        dialogs,
                        pipe,
                        talk,
                        ..
                    } = &mut self.0;
                    dialogs.answer(&mut step, pipe, talk, &request, &answer);
                }
            }
            Input::Do(Command::Interrupt { turn }) => {
                if self.0.phase == Phase::Opened {
                    self.interrupt(&mut step, turn);
                }
            }
            // Pi tells of no background work.
            Input::Do(Command::EndWork { .. } | Command::Tell { .. }) => {}
            Input::Close => {
                self.0.closed = true;
                step.process = Some(ProcessStep::CloseInput);
            }
            Input::Ended { .. } => self.ended(&mut step),
            Input::Wake => self.0.dialogs.woke(&mut step),
            Input::Lost
            | Input::TooLong {
                stream: Stream::Out,
            } => self.distrust(&mut step),
            Input::TooLong {
                stream: Stream::Err,
            } => {}
        }
        if let Some(turn) = turn.filter(|turn| self.turn_id().as_ref() != Some(turn)) {
            self.0.dialogs.over(&mut step, &self.0.pipe, &turn);
            // Its answer must not end a later turn.
            self.0.pipe.give_up(|why| *why == Why::LastText);
        }
        if turns != self.0.talk.turns {
            self.0.pipe.checks.follow(&mut step);
        }
        if self.0.open.delegate.is_some() {
            items::delegation(&mut step, &self.0.open);
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        match self.0.left {
            Some(left) => left.wait(),
            None => self
                .0
                .dialogs
                .wait()
                .into_iter()
                .chain(self.0.pipe.checks.wait())
                .min(),
        }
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

    /// No line is read or written any more.
    fn after_leaving(&mut self, step: &mut Step, input: Input<'_>) {
        match input {
            Input::Do(command) => Left::refuse(step, command),
            // What did not arrive is still said, and nothing is written again.
            Input::NotWritten(id) => {
                let mut unsent = Step::default();
                self.0.pipe.not_written(id, &mut unsent);
                self.of_open_requests(&mut unsent.events);
                step.events = unsent.events;
            }
            Input::Wake => {
                if let Some(left) = &mut self.0.left {
                    left.woke(step);
                }
            }
            Input::Ended { .. } => self.0.left = Some(Left::Stopped),
            _ => {}
        }
    }

    /// Takes out the failed answers of requests that are closed, which would open them again.
    fn of_open_requests(&self, events: &mut Vec<Event>) {
        events.retain(|event| match event {
            Event::AnswerFailed { request, .. } => self.0.dialogs.is_open(request),
            _ => true,
        });
    }

    /// Only the first outcome of the opening counts.
    fn fail(&mut self, step: &mut Step, failure: super::OpenFailure) {
        if self.0.phase == Phase::Opening {
            self.0.phase = Phase::Failed;
            self.0.complaint = Complaint::default();
            step.events.push(Event::OpenFailed(failure));
        }
    }

    fn not_written(&mut self, step: &mut Step, id: u64) {
        self.0.pipe.not_written(id, step);
        self.of_open_requests(&mut step.events);
        for event in &step.events {
            match event {
                Event::SettingRefused { .. } => self.0.settings.forget(),
                // Else a later steer of the same text would be taken for this one.
                Event::Returned { instruction } => {
                    self.0.talk.handed.forget(instruction);
                    self.0.held.take_if(|held| held.instruction == *instruction);
                }
                // Else what is asked from now on would be cancelled unseen.
                Event::InterruptFailed { turn } => self.go_on(turn),
                _ => {}
            }
        }
    }
}
