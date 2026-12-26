//! What Codex is asked before a conversation: the handshake, the account and the models, and for
//! a version that was not checked the methods it still has. No thread and no `config/read`.

use super::open::{UNREADABLE, initialize_params, offered};
use super::wire::{self, Envelope};
use super::{CODEX_MIN_VERSION, SUPPORT, codex_version, message};
use crate::adapter::{
    IgnoredOption, Probe, ProbeInput, ProbeStep, Probed, Support, SupportItem, older,
};
use crate::model::ChatModel;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const INITIALIZE: u64 = 1;
const ACCOUNT: u64 = 2;
const MODELS: u64 = 3;

const SCHEMA_FILES: [&str; 2] = ["ClientRequest.json", "ServerRequest.json"];
/// Without one of these a conversation cannot be held.
const REQUIRED: [&str; 8] = [
    "thread/start",
    "thread/resume",
    "turn/start",
    "turn/interrupt",
    "config/read",
    "item/commandExecution/requestApproval",
    "item/fileChange/requestApproval",
    "item/permissions/requestApproval",
];
/// An item does not work when one of these is not there.
const NEEDS: [(SupportItem, &[&str]); 5] = [
    (SupportItem::Steer, &["turn/steer"]),
    (SupportItem::Compact, &["thread/compact/start"]),
    (
        SupportItem::Work,
        &[
            "thread/backgroundTerminals/list",
            "thread/backgroundTerminals/terminate",
        ],
    ),
    (SupportItem::Commands, &["skills/list"]),
    (
        SupportItem::History,
        &["thread/items/list", "thread/turns/list"],
    ),
];
/// A question comes by either, so it is lost only without both.
const QUESTIONS: [&str; 2] = [
    "item/tool/requestUserInput",
    "mcpServer/elicitation/request",
];

/// The options a conversation passes on, and those that only concern Codex's own screen.
const NOT_IGNORED: [&str; 7] = [
    "-c",
    "--config",
    "--enable",
    "--disable",
    "--approve-for-me",
    "--no-alt-screen",
    "--no-daemon",
];

pub(super) fn ignored(words: &[String]) -> Vec<IgnoredOption> {
    let mut found: Vec<IgnoredOption> = Vec::new();
    for word in words.iter().filter(|word| word.starts_with('-')) {
        let name: String = if word.starts_with("--") {
            word.split('=').next().unwrap_or(word).to_owned()
        } else {
            // A short option may carry its value without a space.
            word.chars().take(2).collect()
        };
        if NOT_IGNORED.contains(&name.as_str()) || found.iter().any(|option| option.name == name) {
            continue;
        }
        let rights = name == "-s"
            || name == "-a"
            || ["sandbox", "approv", "permission", "bypass"]
                .iter()
                .any(|part| name.contains(part));
        found.push(IgnoredOption { name, rights });
    }
    found
}

pub(super) struct Probing {
    client: String,
    initialized: bool,
    version: Option<String>,
    signed_in: bool,
    /// The outer `None`: no reply yet. The inner one: Codex did not say.
    models: Option<Option<Vec<ChatModel>>>,
    /// The schema was asked for.
    asked: bool,
}

impl Probing {
    pub(super) fn new(client: &str) -> Self {
        Self {
            client: client.to_owned(),
            initialized: false,
            version: None,
            signed_in: false,
            models: None,
            asked: false,
        }
    }

    fn line(&mut self, line: &[u8]) -> ProbeStep {
        let waiting = ProbeStep::Write(Vec::new());
        // A request or notification of Codex has a method.
        let Some(reply) = Envelope::parse(line).filter(|reply| reply.method.is_none()) else {
            return waiting;
        };
        let id = reply.id.as_deref().and_then(wire::read::<u64>);
        let error = reply.error.map(|error| message(&error.message));
        let result = reply.result.as_deref();
        match id {
            Some(INITIALIZE) if !self.initialized => {
                if let Some(message) = error {
                    return failed(message);
                }
                let Some(reply) = result.and_then(wire::read::<wire::Initialized>) else {
                    return failed(UNREADABLE.into());
                };
                self.initialized = true;
                self.version = codex_version(&reply.user_agent).map(|version| message(&version));
                if let Some(version) = &self.version
                    && older(version, CODEX_MIN_VERSION) == Some(true)
                {
                    return ProbeStep::Done(Probed::Old {
                        version: version.clone(),
                        needs: CODEX_MIN_VERSION.into(),
                    });
                }
                ProbeStep::Write(vec![
                    json!({"method": "initialized"}).to_string(),
                    wire::request(ACCOUNT, "account/read", &json!({"refreshToken": false})),
                    wire::request(MODELS, "model/list", &json!({})),
                ])
            }
            Some(ACCOUNT) if self.initialized && !self.signed_in => {
                if let Some(message) = error {
                    return failed(message);
                }
                let Some(reply) = result.and_then(wire::read::<wire::Account>) else {
                    return failed(UNREADABLE.into());
                };
                if reply.account.is_none() && reply.requires_openai_auth {
                    return ProbeStep::Done(Probed::SignIn);
                }
                self.signed_in = true;
                self.both()
            }
            Some(MODELS) if self.initialized && self.models.is_none() => {
                let listed = result.and_then(wire::read::<wire::Models>);
                self.models = Some(listed.map(|listed| offered(&listed.data)));
                self.both()
            }
            _ => waiting,
        }
    }

    /// The step once the account and the models are known.
    fn both(&mut self) -> ProbeStep {
        if !self.signed_in || self.models.is_none() || self.asked {
            return ProbeStep::Write(Vec::new());
        }
        let checked = self
            .version
            .as_deref()
            .and_then(|version| older(CODEX_MIN_VERSION, version))
            == Some(false);
        if checked {
            return self.ready(SUPPORT.to_vec());
        }
        self.asked = true;
        let arguments = [
            "app-server",
            "generate-json-schema",
            "--experimental",
            "--out",
        ];
        ProbeStep::Files {
            arguments: arguments.map(String::from).to_vec(),
            names: SCHEMA_FILES.map(String::from).to_vec(),
        }
    }

    fn ready(&mut self, support: Vec<(SupportItem, Support)>) -> ProbeStep {
        ProbeStep::Done(Probed::Ready {
            name: None,
            version: self.version.clone(),
            models: self.models.take().flatten(),
            support,
        })
    }

    fn files(&mut self, files: Option<Vec<Vec<u8>>>) -> ProbeStep {
        let mut support = SUPPORT.to_vec();
        let Some(there) = files.and_then(|files| methods(&files)) else {
            for (_, support) in &mut support {
                if *support == Support::Yes {
                    *support = Support::Unknown;
                }
            }
            return self.ready(support);
        };
        if let Some(method) = REQUIRED.iter().find(|method| !there.contains(**method)) {
            return failed(format!("이 버전의 Codex에는 {method}가 없습니다."));
        }
        for (item, support) in &mut support {
            let missing = NEEDS.iter().any(|(of, needed)| {
                of == item && !needed.iter().all(|method| there.contains(*method))
            });
            let no_question = *item == SupportItem::Question
                && !QUESTIONS.iter().any(|method| there.contains(*method));
            if missing || no_question {
                *support = Support::No;
            }
        }
        self.ready(support)
    }
}

impl Probe for Probing {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        match input {
            ProbeInput::Started => {
                let params = initialize_params(&self.client);
                ProbeStep::Write(vec![wire::request(INITIALIZE, "initialize", &params)])
            }
            ProbeInput::Line(line) => self.line(line),
            ProbeInput::Files(files) => self.files(files),
            ProbeInput::Ended { stderr } => failed(message(stderr)),
            ProbeInput::Ran { .. } => ProbeStep::Write(Vec::new()),
        }
    }
}

fn failed(message: String) -> ProbeStep {
    ProbeStep::Done(Probed::Failed { message })
}

/// The methods the two files name. `None` when one of them names none: that is a shape that
/// cannot be read, not a Codex without methods.
fn methods(files: &[Vec<u8>]) -> Option<BTreeSet<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Schema {
        one_of: Vec<Value>,
    }
    if files.len() != SCHEMA_FILES.len() {
        return None;
    }
    let mut all = BTreeSet::new();
    for file in files {
        let schema: Schema = serde_json::from_slice(file).ok()?;
        let mut names = schema
            .one_of
            .iter()
            .filter_map(|one| one.pointer("/properties/method/enum")?.as_array())
            .flatten()
            .filter_map(Value::as_str)
            .peekable();
        names.peek()?;
        all.extend(names.map(str::to_owned));
    }
    Some(all)
}
