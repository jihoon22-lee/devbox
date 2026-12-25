//! Asking an installed tool what it can do, without a conversation. Like an adapter, a probe does
//! no input or output itself.

use super::{Support, SupportItem};
use crate::model::ChatModel;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::Path;

pub trait Probe: Send {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep;
    /// Set for each process of this probe and for no other. `folder` is Devbox's own one that it
    /// runs in. For a tool that leaves something behind which a conversation would meet.
    fn variables(&self, _folder: &Path) -> Vec<(&'static str, OsString)> {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeInput<'a> {
    Started,
    /// One line of standard output.
    Line(&'a [u8]),
    /// The files asked for, in the order of their names. `None`: they could not be had.
    Files(Option<Vec<Vec<u8>>>),
    /// The end of a `ProbeStep::Run`. No code: it did not end by itself in time.
    Ran {
        code: Option<i32>,
        out: Vec<u8>,
        err: Vec<u8>,
    },
    /// The tool ended before `Done`. Given once, after all its lines, with the cleaned last 4 KiB
    /// of its standard error.
    Ended {
        stderr: &'a str,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeStep {
    /// Lines for the tool. None: wait.
    Write(Vec<String>),
    /// Run the same command once more with these arguments and the path of a new empty folder,
    /// and read these files of that folder.
    Files {
        arguments: Vec<String>,
        names: Vec<String>,
    },
    /// Run the same command once more with these arguments and give its end as `Ran`. Only for a
    /// command that asks without making a conversation, such as a list of models.
    Run {
        arguments: Vec<String>,
    },
    Done(Probed),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Probed {
    /// The tool got through its initialization.
    Ready {
        /// Only of a tool Devbox does not know by name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        version: Option<String>,
        /// `None`: the tool did not say.
        #[serde(default)]
        models: Option<Vec<ChatModel>>,
        support: Vec<(SupportItem, Support)>,
    },
    SignIn,
    Old {
        version: String,
        needs: String,
    },
    Failed {
        message: String,
    },
}
