//! What omp may do without a question: what the user allowed for the conversation, and the notice
//! about what ran unasked all the same.

use super::items::{opened, unwrapped};
use crate::adapter::Step;
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::Reply;
use crate::adapter::rpc::items::{Call, ELIDED, ELIDED_KEYS, Tier, ToolLine, ToolResult};
use crate::adapter::rpc::talk::Talk;
use crate::model::text::short_id;
use crate::model::{ChatAnswer, ChatChoice, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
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

/// The schemes whose writes omp 19.8.11 takes for commands (`exec`): into a running service, and to
/// another computer.
const BEYOND_SCHEMES: [&str; 2] = ["proc", "ssh"];

/// Those that name files of this computer. `cfg`, the settings of omp, is none of them, although
/// omp keeps what is allowed there with the files.
const FILE_SCHEMES: [&str; 3] = ["conflict", "file", "vault"];

impl Tier {
    /// The tier of a starting call. `None` for a tool that has no path to write to.
    pub fn of_call(line: &ToolLine) -> Option<Self> {
        let read: fn(&Map<String, Value>) -> Self = match line.tool_name.as_str() {
            "write" => |args| args.get("path").map_or(Self::Unplaced, Self::named),
            "edit" => Self::of_edit,
            _ => return None,
        };
        let args = line.args.as_deref().map(RawValue::get);
        let args = args.and_then(|args| serde_json::from_str(args).ok());
        Some(args.as_ref().map_or(Self::Unplaced, read))
    }

    /// An edit counts as the most of its paths.
    fn of_edit(args: &Map<String, Value>) -> Self {
        let mut to: Vec<Self> = args.get("path").into_iter().map(Self::named).collect();
        // What omp left out to fit a line may have been a path.
        let edits = args.get("edits").and_then(Value::as_array);
        let mut parts = edits.into_iter().flatten().map(Value::as_object);
        let whole = |part: &Map<String, Value>| !part.contains_key(ELIDED_KEYS);
        if !whole(args) || !parts.all(|part| part.is_some_and(whole)) {
            to.push(Self::Unplaced);
        }
        match args.get("edits") {
            None => {}
            Some(Value::Array(edits)) => {
                let renamed = edits.iter().filter_map(|edit| edit.get("rename"));
                to.extend(renamed.filter(|name| !name.is_null()).map(Self::named));
            }
            Some(_) => to.push(Self::Unplaced),
        }
        if let Some(input) = args.get("input") {
            let input = input.as_str().filter(|input| !input.contains(ELIDED));
            let paths = input.map(opened).unwrap_or_default();
            // One that is still quoted could not be read as omp reads it.
            let read = |path: &String| match path.strip_prefix('"') {
                Some(_) => Self::Unplaced,
                None => Self::of(path),
            };
            to.push(paths.iter().map(read).max().unwrap_or(Self::Unplaced));
        }
        to.into_iter().max().unwrap_or(Self::Unplaced)
    }

    fn named(path: &Value) -> Self {
        path.as_str().map_or(Self::Unplaced, Self::of)
    }

    pub fn of(path: &str) -> Self {
        // A part of it was cut or lost.
        if path.contains(ELIDED) || path.contains(char::REPLACEMENT_CHARACTER) {
            return Self::Unplaced;
        }
        let path = unwrapped(path).to_ascii_lowercase();
        if never_asked(&path) {
            return Self::Unasked;
        }
        match path.split_once("://") {
            // Also `app.db:users:1` and `C:\…`, and `ssh:/x`: only `local` may have one slash.
            None => Self::Files,
            Some((scheme, _)) if BEYOND_SCHEMES.contains(&scheme) => Self::Beyond,
            Some((scheme, _)) if FILE_SCHEMES.contains(&scheme) => Self::Files,
            Some(_) => Self::Unplaced,
        }
    }
}

/// Under what an allowance for the conversation is kept. One for a call that could not be placed
/// counts for such calls alone: omp may have kept less than its card had to say.
pub(super) fn allowance(tool: &str, tier: Option<Tier>) -> String {
    match tier {
        Some(Tier::Unasked) => format!("{tool} unasked"),
        Some(Tier::Files) => format!("{tool} files"),
        Some(Tier::Beyond) => format!("{tool} beyond"),
        Some(Tier::Unplaced) => format!("{tool} unplaced"),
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
        // One that was kept without a tier says nothing of where it wrote.
        let writes = ["write", "edit"].contains(&call.name.as_str());
        let tier = call.tier.or(writes.then_some(Tier::Unplaced));
        let asks = match call.name.as_str() {
            "bash" => !called_tools(result),
            "eval" | "task" => true,
            _ => match mode {
                "always-ask" => tier.is_some_and(|tier| tier != Tier::Unasked),
                // Asks about commands alone, which omp takes such a write for.
                "write" => tier == Some(Tier::Beyond),
                // `always-ask-cached` does not ask again for what the user remembered in omp.
                _ => false,
            },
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
