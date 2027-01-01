//! Opening: the handshake, then the conversation that is resumed or made anew.

use super::wire::{ErrorReply, Initialized, Listed, SIGN_IN, SessionReply, UNREADABLE};
use super::{Part, Pending, Phase, Reopening, Session, message};
use crate::adapter::{Event, Open, OpenFailure, Step, older};
use serde_json::value::RawValue;
use serde_json::{Value, json};

/// The largest conversation id an actor keeps.
const MAX_CONVERSATION: usize = 1024;
const MAX_PAGES: usize = 20;

/// What both tools do in `Tool::recall`. Neither can be asked what it took: nothing is left to
/// confirm, and a conversation that may hold an unconfirmed instruction counts as used.
pub(in crate::adapter) fn recall(open: &mut Open) {
    if open.unsettled.is_empty() {
        return;
    }
    if let Some(conversation) = &mut open.conversation {
        conversation.used = true;
    }
    open.unsettled.clear();
}

/// What `initialize` says of us.
pub(super) fn handshake(part: &dyn Part, client: &str) -> Value {
    let mut capabilities = json!({"elicitation": {"form": {}}, "subagents": {}});
    for (name, value) in part.announce() {
        capabilities[name] = value;
    }
    json!({
        "protocolVersion": 1,
        "clientCapabilities": capabilities,
        "clientInfo": {"name": "devbox", "title": "Devbox", "version": client},
    })
}

/// Whether the tool that said this can be talked to.
pub(super) fn judge(part: &dyn Part, told: &Initialized) -> Result<(), OpenFailure> {
    let version = told.version.as_deref().map(message);
    if let (Some(version), Some(needed)) = (version, part.needs())
        && older(&version, needed) == Some(true)
    {
        return Err(OpenFailure::TooOld { version });
    }
    if told.protocol != Some(1) {
        let message = "Devbox가 아는 ACP 판이 아닙니다.".into();
        return Err(OpenFailure::Tool { message });
    }
    Ok(())
}

impl Session {
    pub(super) fn initialize(&mut self, step: &mut Step) {
        let open = &self.state.open;
        let mut paths = std::iter::once(&open.folder).chain(&open.shown);
        if paths.any(|path| path.to_str().is_none()) {
            let message = "폴더 경로를 읽을 수 없습니다.".into();
            self.fail(step, OpenFailure::Tool { message });
            return;
        }
        let params = handshake(self.part, &open.client);
        self.request(step, Pending::Initialize, "initialize", params);
    }

    /// A reply to one of the requests of the opening.
    pub(super) fn opening(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Box<RawValue>, ErrorReply>,
    ) {
        if self.state.phase != Phase::Opening {
            return;
        }
        match (pending, reply) {
            (Pending::Initialize, Ok(result)) => self.initialized(step, &result),
            (Pending::List, reply) => self.listed(step, reply.ok().as_deref()),
            (Pending::New | Pending::Resume | Pending::Load, Ok(result)) => {
                self.opened(step, &SessionReply::read(&result));
            }
            // Neither has to say anything. Only a new conversation has to have an id.
            (Pending::Resume | Pending::Load, Err(error)) if error.empty => {
                self.opened(step, &SessionReply::default());
            }
            (Pending::Initialize | Pending::New | Pending::Resume | Pending::Load, Err(error))
                if error.code == SIGN_IN =>
            {
                self.fail(step, OpenFailure::SignIn);
            }
            (Pending::Initialize | Pending::New, Err(error)) => self.refused_opening(step, &error),
            (Pending::Resume | Pending::Load, Err(error)) => self.not_resumed(step, &error),
            (Pending::Set { key, value }, reply) => self.set_answered(step, key, &value, reply),
            // Not of the opening.
            (Pending::Change, _) => {}
        }
    }

    fn refused_opening(&mut self, step: &mut Step, error: &ErrorReply) {
        let message = message(&error.message);
        self.fail(step, OpenFailure::Tool { message });
    }

    fn initialized(&mut self, step: &mut Step, result: &RawValue) {
        let told = Initialized::read(result);
        self.state.version = told.version.as_deref().map(message);
        if let Err(failure) = judge(self.part, &told) {
            self.fail(step, failure);
            return;
        }
        self.state.steers = self.part.steers(&told);
        self.state.works = self.part.works(&told);
        self.state.images = told.images;
        if self.state.open.conversation.is_none() {
            self.start(step);
        } else if self.part.lists_first() {
            // Without a folder: a conversation of another folder has to show too.
            self.request(step, Pending::List, "session/list", json!({}));
        } else {
            match self.part.reopening(&told) {
                Reopening::Resume => self.resume(step),
                Reopening::Load => self.reopen(step, Pending::Load, "session/load"),
                Reopening::Not => self.not_reopened(step),
            }
        }
    }

    /// The conversation to resume. Only asked for when there is one.
    pub(super) fn saved_id(&self) -> &str {
        let conversation = self.state.open.conversation.as_ref();
        conversation.map_or("", |conversation| &conversation.id)
    }

    fn folder(&self) -> Value {
        json!(self.state.open.folder.to_str())
    }

    pub(super) fn servers(&self) -> Value {
        match (&self.state.open.delegate, self.part.delegation_option()) {
            (Some(d), Some(_)) => json!([{
                "name": d.server, "command": d.program, "args": d.arguments, "env": [],
            }]),
            _ => json!([]),
        }
    }

    fn start(&mut self, step: &mut Step) {
        let params = json!({"cwd": self.folder(), "mcpServers": self.servers()});
        self.request(step, Pending::New, "session/new", params);
    }

    fn resume(&mut self, step: &mut Step) {
        self.reopen(step, Pending::Resume, "session/resume");
    }

    fn reopen(&mut self, step: &mut Step, pending: Pending, method: &str) {
        let params = json!({
            "sessionId": self.saved_id(),
            "cwd": self.folder(),
            "mcpServers": self.servers(),
        });
        self.request(step, pending, method, params);
    }

    /// An error proves nothing either way, so the conversation is resumed all the same.
    fn listed(&mut self, step: &mut Step, result: Option<&RawValue>) {
        if let Some(result) = result {
            let listed = Listed::read(result, self.saved_id());
            let here = self.state.open.folder.to_str();
            let mut folders = listed.folders.iter().flatten();
            if folders.any(|folder| Some(folder.as_str()) != here) {
                self.fail(step, OpenFailure::OtherConversation);
                return;
            }
            // A repeated cursor or the page limit leaves the result inconclusive.
            if listed.folders.is_empty() {
                let seen = &mut self.state.cursors;
                if let Some(cursor) = listed.next
                    && !cursor.is_empty()
                    && cursor.len() <= MAX_CONVERSATION
                    && seen.len() + 1 < MAX_PAGES
                    && !seen.contains(&cursor)
                {
                    seen.push(cursor.clone());
                    self.request(
                        step,
                        Pending::List,
                        "session/list",
                        json!({"cursor":cursor}),
                    );
                    return;
                }
                self.state.unlisted = listed.complete;
            }
        }
        self.state.cursors.clear();
        self.resume(step);
    }

    /// Makes the conversation anew. `false` for one that may hold an instruction: that one is
    /// never replaced.
    fn replace(&mut self, step: &mut Step) -> bool {
        let conversation = self.state.open.conversation.as_ref();
        if conversation.is_none_or(|conversation| conversation.used) {
            return false;
        }
        self.state.replaced = true;
        self.start(step);
        true
    }

    fn not_reopened(&mut self, step: &mut Step) {
        if !self.replace(step) {
            self.fail(step, OpenFailure::NotReopened);
        }
    }

    fn not_resumed(&mut self, step: &mut Step, error: &ErrorReply) {
        self.closed_subagents(step);
        if self.replace(step) {
            return;
        }
        if self.state.unlisted || self.part.gone(error) {
            self.fail(step, OpenFailure::Gone);
        } else {
            self.refused_opening(step, error);
        }
    }

    fn opened(&mut self, step: &mut Step, reply: &SessionReply) {
        let resumed = !self.state.replaced && self.state.open.conversation.is_some();
        let conversation = if resumed {
            let other = reply.session_id.as_deref();
            if other.is_some_and(|id| id != self.saved_id()) {
                self.fail(step, OpenFailure::OtherConversation);
                return;
            }
            self.saved_id().to_owned()
        } else {
            let id = reply.session_id.clone();
            let Some(id) = id.filter(|id| (1..=MAX_CONVERSATION).contains(&id.len())) else {
                let message = UNREADABLE.into();
                self.fail(step, OpenFailure::Tool { message });
                return;
            };
            id
        };
        self.state.conversation = conversation;
        self.configure(step, reply, resumed);
    }

    /// The conversation has what was chosen.
    pub(super) fn finish_opening(&mut self, step: &mut Step) {
        self.state.phase = Phase::Opened;
        self.state.stderr = String::new();
        step.events.push(Event::Opened {
            conversation: self.state.conversation.clone(),
            version: self.state.version.clone(),
            replaced: self.state.replaced,
        });
        self.report(step);
        if !self.state.work.sessions.is_empty() {
            self.tell_work(step);
        }
    }
}
