//! What Pi and Oh My Pi are asked before a conversation: their state and their models, and the
//! same command once more for its version, which neither says through the pipes.

use super::lists::{self, Model};
use super::message;
use super::settings::ToolState;
use super::wire::{Line, odd};
use crate::adapter::{
    IgnoredOption, Probe, ProbeInput, ProbeStep, Probed, Support, SupportItem, older,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::ffi::OsString;
use std::path::Path;

const STATE: &str = "state";
const MODELS: &str = "models";

/// In what the two tools differ.
pub struct Asks {
    /// The lowest version that was checked.
    pub needs: &'static str,
    pub support: &'static [(SupportItem, Support)],
    pub efforts: fn(&Model) -> Vec<String>,
    /// [`Probe::variables`].
    pub variables: fn(&Path) -> Vec<(&'static str, OsString)>,
    pub opens: Opens,
}

pub enum Opens {
    /// It reads what it is asked at once. It hears no answer to what an extension asks at the
    /// start and ends then, for which it has no words: these are ours.
    AtOnce { unheard: &'static str },
    /// It says `ready` first, and then answers nothing before what an extension asks is answered.
    Ready {
        /// Why the protocol it tells of is not ours.
        speaks: fn(&Line<'_>) -> Result<(), &'static str>,
        /// Whether its standard error says that nobody is signed in.
        signed_out: fn(&str) -> bool,
        /// What its standard error says when it is from before an option of ours.
        unknown: &'static str,
    },
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    success: bool,
    #[serde(deserialize_with = "odd")]
    error: String,
}

#[derive(Default, Deserialize)]
#[serde(default, bound = "T: DeserializeOwned + Default")]
struct Data<T> {
    #[serde(deserialize_with = "odd")]
    data: T,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Models {
    #[serde(deserialize_with = "odd")]
    models: Vec<Model>,
}

/// `notice` and `extension_ui_request`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Told {
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    method: String,
    #[serde(deserialize_with = "odd")]
    level: String,
    #[serde(deserialize_with = "odd")]
    message: String,
}

pub struct Probing {
    asks: &'static Asks,
    /// The two questions were written.
    asked: bool,
    /// Why the tool will end, in words that its standard error does not have.
    reason: Option<String>,
    /// The answer to `get_state`, or the text of its error.
    state: Option<Result<ToolState, String>>,
    /// The answer to `get_available_models`. The inner `None`: the tool did not say.
    models: Option<Option<Vec<Model>>>,
}

impl Probing {
    pub fn new(asks: &'static Asks) -> Self {
        Self {
            asks,
            asked: false,
            reason: None,
            state: None,
            models: None,
        }
    }

    fn ask(&mut self) -> ProbeStep {
        self.asked = true;
        let line = |id: &str, name: &str| json!({"id": id, "type": name}).to_string();
        ProbeStep::Write(vec![
            line(STATE, "get_state"),
            line(MODELS, "get_available_models"),
        ])
    }

    fn line(&mut self, bytes: &[u8]) -> ProbeStep {
        let waiting = ProbeStep::Write(Vec::new());
        let Some(line) = Line::parse(bytes) else {
            return waiting;
        };
        match line.kind.as_str() {
            "ready" if !self.asked => {
                if let Opens::Ready { speaks, .. } = &self.asks.opens
                    && let Err(other) = speaks(&line)
                {
                    return failed(other);
                }
                self.ask()
            }
            "extension_ui_request" => self.asked_by_an_extension(&line.read()),
            "notice" if !self.asked => {
                let told: Told = line.read();
                if told.level == "error" {
                    self.reason.get_or_insert(told.message);
                }
                waiting
            }
            "response" => self.answered(&line),
            _ => waiting,
        }
    }

    fn asked_by_an_extension(&mut self, asked: &Told) -> ProbeStep {
        let waits = matches!(
            asked.method.as_str(),
            "select" | "confirm" | "input" | "editor" | "form"
        );
        let mut lines = Vec::new();
        match &self.asks.opens {
            Opens::AtOnce { unheard } if waits => self.reason = Some((*unheard).into()),
            Opens::Ready { .. } if waits && !asked.id.is_empty() => {
                let no =
                    json!({"type": "extension_ui_response", "id": asked.id, "cancelled": true});
                lines.push(no.to_string());
            }
            _ => {}
        }
        ProbeStep::Write(lines)
    }

    fn answered(&mut self, line: &Line<'_>) -> ProbeStep {
        let waiting = ProbeStep::Write(Vec::new());
        // One that was answered before starts no second run.
        if self.state.is_some() && self.models.is_some() {
            return waiting;
        }
        let head: Head = line.read();
        match head.id.as_str() {
            STATE if head.success => {
                self.state = Some(Ok(line.read::<Data<ToolState>>().data));
            }
            STATE => self.state = Some(Err(head.error)),
            MODELS => {
                let models = || line.read::<Data<Models>>().data.models;
                self.models = Some(head.success.then(models));
            }
            _ => return waiting,
        }
        if self.state.is_none() || self.models.is_none() {
            return waiting;
        }
        ProbeStep::Run {
            arguments: vec!["--version".into()],
        }
    }

    /// The version came, or did not: the tool works either way. An old one is said first, since
    /// its answers may have another shape.
    fn ran(&mut self, code: Option<i32>, out: &[u8], err: &[u8]) -> ProbeStep {
        let needs = self.asks.needs;
        let version = version_of(code, out, err, needs);
        if let Some(version) = &version
            && older(version, needs) == Some(true)
        {
            return ProbeStep::Done(Probed::Old {
                version: version.clone(),
                needs: needs.into(),
            });
        }
        let state = match self.state.take() {
            Some(Ok(state)) => state,
            Some(Err(error)) => return failed(&error),
            None => return failed(""),
        };
        let Some(standing) = state.model() else {
            return ProbeStep::Done(Probed::SignIn);
        };
        let models = self.models.take().flatten();
        ProbeStep::Done(Probed::Ready {
            name: None,
            version,
            models: models.map(|all| lists::models(&all, Some(&standing), self.asks.efforts)),
            support: self.asks.support.to_vec(),
        })
    }

    fn ended(&mut self, stderr: &str) -> ProbeStep {
        if let Opens::Ready {
            signed_out,
            unknown,
            ..
        } = &self.asks.opens
        {
            if signed_out(stderr) {
                return ProbeStep::Done(Probed::SignIn);
            }
            if stderr.contains(unknown) {
                return ProbeStep::Done(Probed::Old {
                    version: String::new(),
                    needs: self.asks.needs.into(),
                });
            }
        }
        failed(self.reason.as_deref().unwrap_or(stderr.trim_end()))
    }
}

impl Probe for Probing {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        match input {
            ProbeInput::Started => match self.asks.opens {
                Opens::AtOnce { .. } => self.ask(),
                Opens::Ready { .. } => ProbeStep::Write(Vec::new()),
            },
            ProbeInput::Line(line) => self.line(line),
            ProbeInput::Ran { code, out, err } => self.ran(code, &out, &err),
            ProbeInput::Ended { stderr } => self.ended(stderr),
            ProbeInput::Files(_) => ProbeStep::Write(Vec::new()),
        }
    }

    fn variables(&self, folder: &Path) -> Vec<(&'static str, OsString)> {
        (self.asks.variables)(folder)
    }
}

/// The options of the profile's command, among `names`, that lose against the ones we append. None
/// is about approvals.
pub fn ignored(words: &[String], names: &[&str]) -> Vec<IgnoredOption> {
    let mut found: Vec<IgnoredOption> = Vec::new();
    for word in words {
        let name = word.split('=').next().unwrap_or(word);
        if names.contains(&name) && !found.iter().any(|option| option.name == name) {
            found.push(IgnoredOption {
                name: name.to_owned(),
                rights: false,
            });
        }
    }
    found
}

fn failed(text: &str) -> ProbeStep {
    ProbeStep::Done(Probed::Failed {
        message: message(text),
    })
}

/// The version in a successful standalone reply, shared with cold launches.
pub fn version_of(code: Option<i32>, out: &[u8], err: &[u8], needs: &str) -> Option<String> {
    // omp writes it to the standard error when the command has `--mode json`.
    let [out, err] = [out, err].map(String::from_utf8_lossy);
    // `1.10.0` or `omp/19.8.0`.
    let words = out.split_whitespace().chain(err.split_whitespace());
    let words = words.filter(|_| code == Some(0));
    words
        .filter_map(|word| word.rsplit('/').next())
        .find(|word| older(word, needs).is_some())
        .map(message)
}
