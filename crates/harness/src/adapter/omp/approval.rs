//! Approvals of omp and the dialogs of its extensions: the card of an approval, what an answer
//! to it allows, and the notice about what ran unasked.

use super::items::plain;
use super::work::Jobs;
use super::{Session, State, form};
use crate::adapter::Step;
use crate::adapter::diff::whole;
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::{self, Card, Reply};
use crate::adapter::rpc::items::{Call, ELIDED, ToolResult, path};
use crate::adapter::rpc::talk::Talk;
use crate::model::text::{patch, short_id, visible};
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatFile, ChatFileChange, ChatItemBody, ChatRequest,
    NoticeCode, NoticeLevel, PermissionAction, RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// How the title of an approval starts.
const ASKS: &str = "Allow tool: ";
const INNER: &str = "실행 중인 명령이나 코드가 이 도구를 쓰려고 합니다.";
const UNTOLD: &str = "omp가 이 요청의 입력을 모두 알려 주지 않습니다.";
const OVERWRITES: &str = "이 파일 전체를 아래 내용으로 씁니다. 이미 있던 내용은 남지 않습니다.";
const EMPTIES: &str = "이 파일을 빈 파일로 만듭니다.";
const DELEGATES: &str = "맡긴 일은 명령 실행과 파일 수정을 묻지 않고 합니다.";
const SERVICE: &str = "답이 끝난 뒤에도 계속 실행되는 서비스로 띄웁니다";
const SETTINGS: &str = "omp의 설정 폴더(.omp)가 들어 있습니다. 설정이 바뀌면 그 뒤로 omp가 묻지 않고 실행할 수 있습니다.";
const KEEP_COMMAND: &str = "계속 허용하면 이 대화에서 모든 명령을 묻지 않고 실행합니다.";
const KEEP_FILES: &str = "계속 허용하면 이 대화에서 이 도구로 모든 파일을 묻지 않고 바꿉니다. omp의 설정 파일도 들어가므로 그 뒤로 명령도 묻지 않게 될 수 있습니다.";
const KEEP_SERVICE: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다. 실행 중인 서비스에 명령을 넣는 것도 묻지 않습니다.";
const KEEP_TOOL: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다.";

/// What this generation has settled about approvals. Part of `State`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Rights {
    /// The tools the user allowed for the conversation.
    allowed: BTreeSet<String>,
    /// Allowances whose answer is on its way, by request.
    unwritten: BTreeMap<String, String>,
    /// The notice about unasked work has been said.
    told: bool,
}

/// What a card shows of a call.
struct Shown<'a> {
    action: PermissionAction,
    subject: String,
    folder: Option<String>,
    files: Vec<ChatFile>,
    /// The arguments that are in the parts above.
    args: Vec<&'a str>,
}

impl Shown<'_> {
    fn new(action: PermissionAction, subject: &str) -> Self {
        Self {
            action,
            subject: visible(subject),
            folder: None,
            files: Vec::new(),
            args: Vec::new(),
        }
    }
}

fn drawn<'a>(tool: &str, args: &'a Map<String, Value>, folder: &Path) -> Shown<'a> {
    let text = |name: &str| args.get(name).and_then(Value::as_str);
    match tool {
        "bash" if let Some(command) = text("command") => {
            let mut shown = Shown::new(PermissionAction::Command, command);
            shown.folder = Some(visible(&folder.to_string_lossy()));
            shown.args = vec!["command"];
            if text("name").is_some() {
                shown.args.push("name");
            }
            shown
        }
        "write"
            if let (Some(to), Some(content)) = (text("path"), text("content"))
                && plain(to) =>
        {
            let mut shown = Shown::new(PermissionAction::Files, "");
            shown.files = vec![ChatFile {
                path: visible(&path(folder, to)),
                change: ChatFileChange::Write,
                // First, since `whole` takes the line endings apart.
                diff: whole(&patch(content), '+'),
                left_out: 0,
            }];
            shown.args = vec!["path", "content"];
            shown
        }
        "edit" if let Some(input) = text("input") => {
            let mut shown = Shown::new(PermissionAction::Files, input);
            shown.args = vec!["input"];
            shown
        }
        "eval" if let Some(code) = text("code") => {
            let mut shown = Shown::new(PermissionAction::Tool, &format!("{tool}\n{code}"));
            shown.args = vec!["code"];
            shown
        }
        _ => {
            // Maps and strings always serialize.
            let all = serde_json::to_string_pretty(args).unwrap_or_default();
            let mut shown = Shown::new(PermissionAction::Tool, &format!("{tool}\n{all}"));
            shown.args = args.keys().map(String::as_str).collect();
            shown
        }
    }
}

/// Whether omp cut something out of a title.
fn elided(title: &str) -> bool {
    let cut = |rest: &str| {
        let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        after.len() < rest.len() && after.starts_with("ch elided…]")
    };
    title.contains(ELIDED) || title.split("[…").skip(1).any(cut)
}

fn of_omp(line: &str) -> bool {
    line.starts_with("Origin: ") || line.starts_with("Reason: ")
}

/// The tools of omp 19.8.0 that have a title of their own, which says their input. The others,
/// MCP and extension tools among them, are titled with `Arguments:`, and without any not at all.
const OWN_TITLE: [&str; 14] = [
    "ast_edit",
    "ast_grep",
    "bash",
    "debug",
    "edit",
    "eval",
    "find",
    "glob",
    "grep",
    "lsp",
    "read",
    "task",
    "web_search",
    "write",
];

/// The tools of omp 19.8.0 that have the generic title. With the MCP tools, the only ones whose
/// title says by its one line that there was no input: a tool of an extension may have its own.
const GENERIC_TITLE: [&str; 20] = [
    "ask",
    "checkpoint",
    "context_notes",
    "github",
    "gitlab",
    "goal",
    "learn",
    "manage_skill",
    "memory_edit",
    "new_context",
    "recall",
    "reflect",
    "retain",
    "rewind",
    "security_scan",
    "think",
    "todo",
    "video_read",
    "wait",
    "yield",
];

/// The schemes omp 19.8.0 never asks about under `always-ask`: its `write` takes the tier of the
/// handler of the scheme (`writeTier` in `internal-urls/router.ts`), and that mode allows only
/// the tier `read` unasked (`tools/approval.ts`), which these two have. `proc://` is `exec`, and
/// a path with no handler, `file://` among them, is `write`.
const UNASKED_SCHEMES: [&str; 2] = ["agent", "local"];

/// Whether the title of a call made inside another says all of its input. It has no other source.
fn told_whole(tool: &str, title: &str) -> bool {
    let mut lines = title.lines().skip(1).skip_while(|line| of_omp(line));
    // Without arguments omp says nothing after what it says of the call.
    let generic = tool.starts_with("mcp__") || GENERIC_TITLE.contains(&tool);
    if generic && title.lines().skip(1).all(of_omp) {
        return !elided(title);
    }
    let says_input = match lines.next() {
        Some("Arguments:") => true,
        Some(line) => {
            tool == "write" && line.starts_with("Path: ") && lines.any(|line| line == "Content:")
        }
        None => false,
    };
    says_input && !elided(title)
}

/// What omp itself says of the call, between the head of the title and its input.
fn said_by_omp<'a>(tool: &str, title: &'a str) -> Vec<&'a str> {
    let lines: Vec<&str> = title.lines().skip(1).collect();
    let first = lines.iter().take_while(|line| of_omp(line)).count();
    let all = !OWN_TITLE.contains(&tool) && lines.get(first) != Some(&"Arguments:");
    let count = if all { lines.len() } else { first };
    lines[..count].to_vec()
}

/// A name or a value as it is written on the line of an argument.
fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn hidden(args: &Map<String, Value>, shown: &[&str]) -> Vec<String> {
    let plain = |name: &str| {
        let of_a_name = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
        !name.is_empty() && name.bytes().all(of_a_name)
    };
    let mut hidden: Vec<(&String, &Value)> = args
        .iter()
        .filter(|(name, _)| *name != "timeout" && !shown.contains(&name.as_str()))
        .collect();
    hidden.sort_by_key(|(name, _)| *name);
    hidden
        .into_iter()
        .map(|(name, value)| {
            let name = if plain(name) {
                name.clone()
            } else {
                json(name)
            };
            format!("{name}: {}", json(value))
        })
        .collect()
}

/// What "always" widens. `to` is the path a `write` is for.
fn scope(tool: &str, to: Option<&str>) -> &'static str {
    match tool {
        "bash" => KEEP_COMMAND,
        "write" if to.is_some_and(|to| !plain(to)) => KEEP_SERVICE,
        "write" | "edit" => KEEP_FILES,
        _ => KEEP_TOOL,
    }
}

/// Whether a card with this would be cut on its way to the screen.
fn cut(ask: &ChatAsk) -> bool {
    let mut body = ChatItemBody::Request(ChatRequest {
        id: String::new(),
        about: None,
        ask: ask.clone(),
        answers: Vec::new(),
        complete: true,
        state: RequestState::Open,
    });
    body.bound();
    matches!(body, ChatItemBody::Request(request) if !request.complete)
}

/// The card of an approval. What it does not show cannot be allowed.
pub(super) fn card(asked: &Asked, talk: &Talk, jobs: &Jobs) -> Card {
    let card = written_card(asked, talk, jobs, true);
    // A card that is cut hides a part, so it is written again as one that cannot allow.
    if card.complete && cut(&card.ask) {
        return written_card(asked, talk, jobs, false);
    }
    card
}

/// `fits` is false for a card that is known to be cut.
fn written_card(asked: &Asked, talk: &Talk, jobs: &Jobs, fits: bool) -> Card {
    let head = asked.title.lines().next().unwrap_or_default();
    let titled = head.strip_prefix(ASKS).unwrap_or(head);
    let inner = !asked.parent_tool_call_id.is_empty();
    let id = short_id(if inner {
        &asked.parent_tool_call_id
    } else {
        &asked.tool_call_id
    });
    let call = talk.calls.get(&id).or_else(|| jobs.call(&id));
    // The call made inside another has no line of its own.
    let own = call.filter(|_| !inner);
    let tool = own.map_or(titled, |call| &call.name);
    let args: Option<Map<String, Value>> = own
        .filter(|call| !call.cut)
        .and_then(|call| serde_json::from_str(&call.input).ok());
    let shown = match &args {
        Some(args) => drawn(tool, args, talk.folder()),
        None => {
            let all = asked.title.strip_prefix(ASKS).unwrap_or(&asked.title);
            Shown::new(PermissionAction::Tool, all)
        }
    };
    let whole = if inner {
        told_whole(tool, &asked.title)
    } else {
        args.is_some()
    };
    let complete = fits && whole && !asked.unread;

    let offered = |option: &str| {
        let listed = asked.options.iter().any(|o| o.as_str() == Some(option));
        listed.then(|| option.to_owned())
    };
    let kept = format!("Approve {tool} for this session");
    let once = offered("Approve Once")
        .or_else(|| offered("Approve"))
        .filter(|_| complete);
    let chat = offered(&kept).filter(|_| complete);
    let answers = [
        once.as_ref().map(|_| ChatChoice::AllowOnce),
        chat.as_ref().map(|_| ChatChoice::AllowChat),
        Some(ChatChoice::Refuse),
    ]
    .into_iter()
    .flatten()
    .collect();

    let text = |name: &str| args.as_ref()?.get(name)?.as_str();
    let mut reason: Vec<String> = Vec::new();
    let mut say = |line: &str| reason.push(line.to_owned());
    if inner {
        say(INNER);
    }
    if !complete {
        say(UNTOLD);
    }
    if tool == "write" && !shown.files.is_empty() {
        let empty = text("content") == Some("");
        say(if empty { EMPTIES } else { OVERWRITES });
    }
    if tool == "task" {
        say(DELEGATES);
    }
    if tool == "bash"
        && let Some(name) = text("name")
    {
        // A name with a line of its own would read as a sentence of the card.
        say(&format!("{SERVICE}: {}", name.replace('\n', "\\n")));
    }
    if let Some(args) = &args {
        hidden(args, &shown.args).iter().for_each(|line| say(line));
    }
    let everything = args.as_ref().map_or_else(|| asked.title.clone(), json);
    if everything.contains(".omp") {
        say(SETTINGS);
    }
    if chat.is_some() {
        // Of a call made inside another only the title says the path.
        let of_title = asked.title.lines().find_map(|l| l.strip_prefix("Path: "));
        say(scope(tool, if inner { of_title } else { text("path") }));
    }
    if args.is_some() {
        let said = said_by_omp(tool, &asked.title);
        if !said.is_empty() {
            say("omp의 설명:");
            said.into_iter().for_each(say);
        }
    }
    let reason = (!reason.is_empty()).then(|| visible(&reason.join("\n")));

    Card {
        about: call.map(|call| call.key.clone()),
        loose: inner,
        ask: ChatAsk::Permission {
            action: shown.action,
            subject: shown.subject,
            folder: shown.folder,
            files: shown.files,
            reason,
        },
        answers,
        complete,
        reply: Reply::Approval {
            call: own.map_or_else(String::new, |_| id.clone()),
            tool: tool.to_owned(),
            once,
            chat,
            refuse: offered("Deny"),
        },
    }
}

/// Whether a `write` or an `edit` is one that omp asks about in `always-ask`. Read from what the
/// call was given: the item of a path that is not plain shows no file.
fn changes_a_file(call: &Call) -> bool {
    // Arguments too long to be read again do not say that it was no file.
    let Ok(args) = serde_json::from_str::<Map<String, Value>>(&call.input) else {
        return call.cut;
    };
    let path = args.get("path").and_then(Value::as_str);
    if call.name == "edit" {
        return path.is_some() || args.get("input").is_some_and(Value::is_string);
    }
    path.is_some_and(|path| !never_asked(path))
}

/// Whether omp takes a `write` of this path to one of [`UNASKED_SCHEMES`]. It takes brackets
/// around a whole path off first, with the tag of a file after `#`. It also reads `local:/x`, and
/// `local://x` after the slash of another path, as `local://x`.
fn never_asked(path: &str) -> bool {
    let tagged = |inner: &&str| match inner.split_once('#') {
        Some((_, tag)) => tag.len() == 4 && tag.bytes().all(|byte| byte.is_ascii_hexdigit()),
        None => true,
    };
    let inner = path.trim_end().strip_prefix('[');
    let inner = inner.and_then(|rest| rest.strip_suffix(']')).filter(tagged);
    let path = inner.unwrap_or(path).to_ascii_lowercase();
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
        let Reply::Approval { call, tool, .. } = reply else {
            return;
        };
        let picked = reply.picks(answer);
        if picked == ChatChoice::AllowChat {
            self.unwritten.insert(request.to_owned(), tool.clone());
        }
        if let Some(call) = talk.calls.get_mut(call) {
            call.denied = picked == ChatChoice::Refuse;
        }
    }

    /// The write of the answer to this request is confirmed, or it never left.
    pub fn settled(&mut self, request: &str, written: bool) {
        if let Some(tool) = self.unwritten.remove(request)
            && written
        {
            self.allowed.insert(tool);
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
        let asks = match call.name.as_str() {
            "bash" => !called_tools(result),
            "eval" | "task" => true,
            // `always-ask-cached` does not ask again for what the user remembered in omp.
            "write" | "edit" => mode == "always-ask" && changes_a_file(call),
            _ => false,
        };
        if self.told || call.asked || !asks || self.allowed.contains(&call.name) {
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

impl Session {
    /// One `extension_ui_request` of an open conversation.
    pub(super) fn asked(&mut self, step: &mut Step, asked: &Asked) {
        let State {
            dialogs,
            pipe,
            talk,
            jobs,
            asking,
            ..
        } = &mut self.0;
        if asked.method == "cancel" {
            return dialogs.withdrawn(step, &asked.target_id);
        }
        // An extension may say `approval` too; only omp's own names a call.
        let approval = asked.method == "select" && asked.approval && !asked.tool_call_id.is_empty();
        dialogs.asked(step, pipe, talk, asked, |asked, talk| {
            if approval {
                Some(card(asked, talk, jobs))
            } else if asked.method == "form" {
                Some(form::card(asked, !asking.is_empty()))
            } else {
                dialogs::card(asked)
            }
        });
        if approval {
            Rights::asked(talk, asked);
        }
    }

    pub(super) fn answer(&mut self, step: &mut Step, request: &str, answer: &ChatAnswer) {
        let State {
            dialogs,
            pipe,
            talk,
            rights,
            ..
        } = &mut self.0;
        let reply = dialogs.reply(request).cloned();
        dialogs.answer(step, pipe, talk, request, answer);
        // Nothing is noted of an answer that is not written: another one is on its way.
        if !step.writes.is_empty()
            && let Some(reply) = reply
        {
            rights.answered(talk, request, &reply, answer);
        }
    }
}
