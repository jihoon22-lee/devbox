//! What a tool is asked before a conversation: the handshake, then a run of its own that lists
//! the models. Never `session/new`, which would leave a conversation behind.

use super::open::{handshake, judge};
use super::settings::{MAX_EFFORTS, MAX_VALUES, choosable};
use super::wire::{self, Initialized, Message};
use super::{Part, Reopening, message};
use crate::adapter::{OpenFailure, Probe, ProbeInput, ProbeStep, Probed, Support, SupportItem};
use crate::model::ChatModel;
use crate::model::text::mend_surrogates;

const INITIALIZE: u64 = 1;

pub(in crate::adapter) struct Probing {
    part: &'static dyn Part,
    client: String,
    /// The reply to `initialize`.
    told: Option<Initialized>,
    /// The list failed once and is asked for again.
    again: bool,
}

impl Probing {
    pub fn new(part: &'static dyn Part, client: &str) -> Self {
        Self {
            part,
            client: client.to_owned(),
            told: None,
            again: false,
        }
    }

    fn line(&mut self, line: &[u8]) -> ProbeStep {
        let waiting = ProbeStep::Write(Vec::new());
        let line = mend_surrogates(line);
        let Some(Message::Reply {
            id: INITIALIZE,
            result,
        }) = wire::parse(&line)
        else {
            return waiting;
        };
        if self.told.is_some() {
            return waiting;
        }
        let told = match result {
            Ok(result) => Initialized::read(&result),
            Err(error) if error.code == wire::SIGN_IN => return ProbeStep::Done(Probed::SignIn),
            Err(error) => return failed(&error.message),
        };
        match judge(self.part, &told) {
            Ok(()) => {}
            Err(OpenFailure::TooOld { version }) => {
                return ProbeStep::Done(Probed::Old {
                    version,
                    needs: self.part.needs().unwrap_or_default().into(),
                });
            }
            Err(OpenFailure::Tool { message }) => return failed(&message),
            Err(_) => return failed(""),
        }
        self.told = Some(told);
        if self.part.listing().is_empty() {
            return self.ready(None);
        }
        self.list()
    }

    fn list(&self) -> ProbeStep {
        let arguments = self.part.listing().iter();
        ProbeStep::Run {
            arguments: arguments.map(ToString::to_string).collect(),
        }
    }

    /// The list of models came, or did not: the tool works either way.
    fn listed(&mut self, code: Option<i32>, out: &[u8], err: &[u8]) -> ProbeStep {
        if self.told.is_none() {
            return ProbeStep::Write(Vec::new());
        }
        if code.is_some_and(|code| code != 0) {
            if self.part.signed_out(&String::from_utf8_lossy(err)) {
                return ProbeStep::Done(Probed::SignIn);
            }
            // Two processes of a tool that start at once may fail over its data.
            if !self.again {
                self.again = true;
                return self.list();
            }
        }
        let models = (code == Some(0)).then(|| {
            let mut models = self.part.models(&String::from_utf8_lossy(out));
            models.retain(|model| choosable(&model.value));
            models.truncate(MAX_VALUES);
            for model in &mut models {
                model.label = message(&model.label);
                model.efforts.retain(|effort| choosable(effort));
                model.efforts.truncate(MAX_EFFORTS);
            }
            models
        });
        self.ready(models.filter(|models| !models.is_empty()))
    }

    fn ready(&self, models: Option<Vec<ChatModel>>) -> ProbeStep {
        let Some(told) = &self.told else {
            return ProbeStep::Write(Vec::new());
        };
        ProbeStep::Done(Probed::Ready {
            name: self.part.named(told).map(message),
            version: told.version.as_deref().map(message),
            models,
            support: self.support(told),
        })
    }

    fn support(&self, told: &Initialized) -> Vec<(SupportItem, Support)> {
        let mut support = self.part.support().to_vec();
        for (item, support) in &mut support {
            let lacks = match item {
                SupportItem::Steer => !self.part.steers(told),
                SupportItem::Work => !self.part.works(told),
                SupportItem::Resume => {
                    let not = self.part.reopening(told) == Reopening::Not;
                    if !not && *support == Support::Unknown {
                        *support = Support::Yes;
                    }
                    not
                }
                _ => false,
            };
            if lacks {
                *support = Support::No;
            }
        }
        support
    }
}

impl Probe for Probing {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        match input {
            ProbeInput::Started => {
                let params = handshake(self.part, &self.client);
                ProbeStep::Write(vec![wire::request(INITIALIZE, "initialize", &params)])
            }
            ProbeInput::Line(line) => self.line(line),
            ProbeInput::Ran { code, out, err } => self.listed(code, &out, &err),
            ProbeInput::Ended { stderr } => failed(stderr),
            ProbeInput::Files(_) => ProbeStep::Write(Vec::new()),
        }
    }
}

fn failed(text: &str) -> ProbeStep {
    ProbeStep::Done(Probed::Failed {
        message: message(text),
    })
}

/// A model of a list that says nothing else of it.
pub(in crate::adapter) fn listed_model(value: &str, label: &str) -> ChatModel {
    ChatModel {
        value: value.into(),
        label: label.into(),
        ..ChatModel::default()
    }
}
