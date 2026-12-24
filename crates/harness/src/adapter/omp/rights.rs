//! What omp may do without a question: what the user allowed for the conversation, and the notice
//! about what ran unasked all the same.

use super::items::{opened, unwrapped};
use crate::adapter::Step;
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::Reply;
use crate::adapter::rpc::items::{Call, ToolResult};
use crate::adapter::rpc::talk::Talk;
use crate::model::text::short_id;
use crate::model::{ChatAnswer, ChatChoice, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The schemes omp 19.8.0 never asks about under `always-ask`: its `write` takes the tier of the
/// handler of the scheme (`writeTier` in `internal-urls/router.ts`), and that mode allows only
/// the tier `read` unasked (`tools/approval.ts`), which these two have. `proc://` is `exec`, and
/// a path with no handler, `file://` among them, is `write`.
const UNASKED_SCHEMES: [&str; 2] = ["agent", "local"];

/// What this generation has settled about approvals. Part of `State`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Rights {
    /// What the user allowed for the conversation, each as [`allowance`] says it.
    allowed: BTreeSet<String>,
    /// Those whose answer is on its way, by request.
    unwritten: BTreeMap<String, String>,
    /// The notice about unasked work has been said.
    told: bool,
}

/// What omp takes a written path for, from what it asks about least. An edit counts as the most of
/// its paths.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Tier {
    Unasked,
    Files,
    /// `proc://`: into a running service.
    Service,
}

impl Tier {
    pub fn of(path: &str) -> Self {
        let path = unwrapped(path).to_ascii_lowercase();
        if path.starts_with("proc://") {
            Self::Service
        } else if never_asked(&path) {
            Self::Unasked
        } else {
            Self::Files
        }
    }
}

/// What a call of `write` or `edit` changes. `None` for another tool, and when nothing is named.
/// Read from what the call was given: the item of a path that is not plain shows no file.
pub(super) fn writes(tool: &str, args: &Map<String, Value>) -> Option<Tier> {
    let text = |name: &str| args.get(name).and_then(Value::as_str);
    match tool {
        "write" => text("path").map(Tier::of),
        "edit" if text("path").is_some() => Some(Tier::Files),
        "edit" => {
            let paths = opened(text("input")?);
            let most = paths.iter().map(|path| Tier::of(path)).max();
            Some(most.unwrap_or(Tier::Files))
        }
        _ => None,
    }
}

/// Under what omp keeps an allowance for the conversation: one to write files is none to write
/// into a service.
pub(super) fn allowance(tool: &str, to: Option<Tier>) -> String {
    match to {
        Some(Tier::Unasked) => format!("{tool} unasked"),
        Some(Tier::Files) => format!("{tool} files"),
        Some(Tier::Service) => format!("{tool} service"),
        None => tool.to_owned(),
    }
}

/// Whether omp takes this path, in lower case, to one of [`UNASKED_SCHEMES`]. It also reads
/// `local:/x`, and `local://x` after the slash of another path, as `local://x`.
fn never_asked(path: &str) -> bool {
    let [agent, local] = UNASKED_SCHEMES;
    if path.starts_with(&format!("{agent}://")) || path.starts_with(&format!("{local}:/")) {
        return true;
    }
    // A path that starts with a scheme, which a drive letter is not, is read as it is.
    let scheme = path.split_once(':').is_some_and(|(name, rest)| {
        let drive = name.len() == 1 && rest.starts_with(['/', '\\']);
        let of_a_scheme = |byte: u8| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte);
        name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.bytes().all(of_a_scheme)
            && !drive
    });
    let after = format!("{local}://");
    !scheme
        && path.match_indices(&after).any(|(at, _)| {
            path[..at].ends_with(['/', '\\'])
                && !matches!(path[at + after.len()..].chars().next(), None | Some('/'))
        })
}

/// Whether the result of a command says that it called tools, which are asked about one by one.
fn called_tools(result: &ToolResult) -> bool {
    let raw = result.details.as_deref().map(|raw| raw.get());
    let details: Option<Map<String, Value>> = raw.and_then(|raw| serde_json::from_str(raw).ok());
    details.is_some_and(|details| details.contains_key("toolCommands"))
}

impl Rights {
    /// Marks the call the user was asked about.
    pub fn asked(talk: &mut Talk, asked: &Asked) {
        let id = match asked.parent_tool_call_id.as_str() {
            "" => &asked.tool_call_id,
            parent => parent,
        };
        if let Some(call) = talk.calls.get_mut(&short_id(id)) {
            call.asked = true;
        }
    }

    /// Notes an answer before it is written. An allowance counts only once it is.
    pub fn answered(&mut self, talk: &mut Talk, request: &str, reply: &Reply, answer: &ChatAnswer) {
        let Reply::Approval { call, kept, .. } = reply else {
            return;
        };
        let picked = reply.picks(answer);
        if picked == ChatChoice::AllowChat {
            self.unwritten.insert(request.to_owned(), kept.clone());
        }
        if let Some(call) = talk.calls.get_mut(call) {
            call.denied = picked == ChatChoice::Refuse;
        }
    }

    /// The write of the answer to this request is confirmed, or it never left.
    pub fn settled(&mut self, request: &str, written: bool) {
        if let Some(kept) = self.unwritten.remove(request)
            && written
        {
            self.allowed.insert(kept);
        }
    }

    /// Says once that omp did not ask although it should have. Called after a call that went
    /// well or goes on.
    pub fn ran(
        &mut self,
        step: &mut Step,
        talk: &mut Talk,
        permission: Option<&str>,
        call: &Call,
        result: &ToolResult,
    ) {
        let Some(mode) = permission.filter(|mode| *mode != "yolo") else {
            return;
        };
        let edits = ["write", "edit"].contains(&call.name.as_str());
        let tier = match serde_json::from_str(&call.input) {
            Ok(args) => writes(&call.name, &args),
            // Arguments too long to be read again do not say that it was no file.
            Err(_) => (edits && call.cut).then_some(Tier::Files),
        };
        let asks = match call.name.as_str() {
            "bash" => !called_tools(result),
            "eval" | "task" => true,
            // `always-ask-cached` does not ask again for what the user remembered in omp.
            _ => edits && mode == "always-ask" && tier.is_some_and(|to| to != Tier::Unasked),
        };
        let kept = || self.allowed.contains(&allowance(&call.name, tier));
        if self.told || call.asked || !asks || kept() {
            return;
        }
        self.told = true;
        let text = format!(
            "omp가 {} 도구를 묻지 않고 썼습니다. omp의 설정에서 허용한 것인지 확인하세요.",
            call.name
        );
        talk.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &text);
    }
}
