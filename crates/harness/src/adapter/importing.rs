//! Reading a conversation that was made outside Devbox. It is only read: a reader never opens it
//! for writing, sends nothing to a model and changes no setting of the tool. Like an adapter, it
//! does no input or output itself.

use super::ProbeInput;
use crate::model::text::{clean, cut_end};
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use std::path::PathBuf;

/// How the conversations of a tool are taken in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Importing {
    /// The tool lists them, and tells their history. With `alone` reading one marks what another
    /// program does in it as stopped: the user has to say first that none has it open.
    List { alone: bool },
    /// By the whole ID, which the user knows, and without the history.
    ById,
    /// Not at all: the tool cannot open one without writing into it.
    Changes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastAsk {
    /// The newest first, a page at a time. `cursor` is the `next` of the page before.
    List {
        folder: PathBuf,
        cursor: Option<String>,
    },
    /// This one, which has to be of `folder`.
    One { id: String, folder: PathBuf },
}

/// The runner checks reported folders before the reader compares them or asks for history.
pub trait PastReader: Send {
    /// `ProbeInput::Files` and `Ran` are never given.
    fn step(&mut self, input: ProbeInput<'_>) -> PastStep;

    /// The same page with real folder paths. An inaccessible path is empty.
    fn checked(&mut self, talks: Vec<PastTalk>, next: Option<String>) -> PastStep;
}

#[derive(Debug, Clone, PartialEq)]
pub enum PastStep {
    /// Lines for the tool. None: wait.
    Write(Vec<String>),
    /// These requests name the selected folder. Check its settings before sending them.
    WriteFolder(Vec<String>),
    /// Resolve the folders of a page, or of the one conversation the user chose.
    Check(Vec<PastTalk>, Option<String>),
    Done(Result<PastFound, PastRefusal>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PastFound {
    List {
        talks: Vec<PastTalk>,
        next: Option<String>,
    },
    One {
        talk: PastTalk,
        /// The oldest first. Nothing in it is open: what had no end is `Stopped`.
        items: Vec<PastItem>,
        /// There was more before them.
        cut: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastTalk {
    pub id: String,
    /// One line, cleaned but neither masked nor cut to what is shown. Empty when the tool has none.
    pub title: String,
    pub folder: PathBuf,
    pub updated_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PastItem {
    pub turn: Option<String>,
    pub at_ms: Option<i64>,
    pub body: ChatItemBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PastRefusal {
    NotFound,
    OtherFolder,
    FolderSettings,
    SignIn,
    Failed,
}

/// The largest conversation ID that is kept.
const MAX_ID: usize = 1024;
/// Far more than is shown of a title.
const MAX_TITLE: usize = 4 * 1024;

/// Whether `id` can be stored, asked for and compared.
pub(super) fn is_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len()) && !id.chars().any(char::is_control)
}

/// The text of a tool as one line.
pub(super) fn one_line(text: &str) -> String {
    let words = clean(text);
    let words: Vec<&str> = words
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let mut line = words.join(" ");
    cut_end(&mut line, MAX_TITLE);
    line
}

/// An item of a history: what goes on there has no end that anybody will tell.
pub(super) fn over(mut body: ChatItemBody) -> ChatItemBody {
    if let ChatItemBody::Answer { questions, .. } = &mut body {
        questions.clear();
    }
    let goes_on = matches!(
        body,
        ChatItemBody::Command {
            status: ItemStatus::Running,
            ..
        } | ChatItemBody::Files {
            status: ItemStatus::Running,
            ..
        } | ChatItemBody::Tool {
            status: ItemStatus::Running,
            ..
        } | ChatItemBody::Compaction {
            status: ItemStatus::Running
        }
    );
    if goes_on {
        body.end(ItemStatus::Stopped);
    }
    body
}

/// A broken entry can occur anywhere, independently of a missing prefix.
pub(super) fn omissions(items: &mut Vec<PastItem>, unreadable: usize) {
    if unreadable > 0 {
        items.push(PastItem {
            turn: None,
            at_ms: None,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::ImportUnreadable,
                text: unreadable.to_string(),
            },
        });
    }
}

pub(super) fn placeholder(kind: &str) -> &'static str {
    match kind {
        "image" | "localImage" => "[그림 생략]",
        "audio" => "[소리 생략]",
        _ => "[첨부 생략]",
    }
}
