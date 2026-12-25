//! Approvals of omp and the dialogs of its extensions: the card of an approval and its answer.

use super::items::plain;
use super::rights::{Rights, allowance};
use super::work::Jobs;
use super::{Session, State, form};
use crate::adapter::Step;
use crate::adapter::diff::whole;
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::{self, Card, Reply};
use crate::adapter::rpc::items::{ELIDED, Tier, path};
use crate::adapter::rpc::talk::Talk;
use crate::model::text::{patch, short_id, visible};
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatFile, ChatFileChange, ChatItemBody, ChatRequest,
    PermissionAction, RequestState,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;

/// How the title of an approval starts.
const ASKS: &str = "Allow tool: ";
const INNER: &str = "실행 중인 명령이나 코드가 이 도구를 쓰려고 합니다.";
const UNTOLD: &str = "omp가 이 요청의 입력을 모두 알려 주지 않습니다.";
const OVERWRITES: &str = "이 파일 전체를 아래 내용으로 씁니다. 이미 있던 내용은 남지 않습니다.";
const EMPTIES: &str = "이 파일을 빈 파일로 만듭니다.";
const RUNNABLE: &str = "내용이 #!로 시작해서 omp가 이 파일을 실행할 수 있는 파일로 만듭니다.";
const DELEGATES: &str = "맡긴 일은 명령 실행과 파일 수정을 묻지 않고 합니다.";
const SERVICE: &str = "답이 끝난 뒤에도 계속 실행되는 서비스로 띄웁니다";
const SETTINGS: &str = "omp의 설정 폴더(.omp)가 들어 있습니다. 설정이 바뀌면 그 뒤로 omp가 묻지 않고 실행할 수 있습니다.";
const KEEP_COMMAND: &str = "계속 허용하면 이 대화에서 모든 명령을 묻지 않고 실행합니다.";
const KEEP_FILES: &str = "계속 허용하면 이 대화에서 이 도구로 이 PC의 모든 파일을 묻지 않고 바꿉니다. omp의 설정 파일도 들어가므로 그 뒤로 명령도 묻지 않게 될 수 있습니다.";
const KEEP_BEYOND: &str = "계속 허용하면 이 대화에서 이 도구로 실행 중인 서비스에 입력이나 명령을 넣는 것과 다른 컴퓨터(ssh)의 파일을 바꾸는 것을 묻지 않습니다. 이 PC의 파일을 바꾸는 것은 들어가지 않습니다.";
const KEEP_ANY: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 쓰게 될 수 있습니다. 실행 중인 서비스나 다른 컴퓨터(ssh)에 쓰는 것도 들어갈 수 있습니다.";
const KEEP_TOOL: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다.";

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

/// The line in the title of a `task` that says which agents work, when the input leaves that to
/// omp.
fn agent<'a>(title: &'a str, args: &Map<String, Value>) -> Option<&'a str> {
    let named = |of: &Map<String, Value>| {
        let agent = of.get("agent").and_then(Value::as_str);
        agent.is_some_and(|agent| !agent.trim().is_empty())
    };
    let tasks = args.get("tasks").and_then(Value::as_array);
    let (head, told) = match tasks.filter(|tasks| !tasks.is_empty()) {
        Some(tasks) => {
            let named = |task: &Value| task.as_object().is_some_and(named);
            ("Batch agents: ", tasks.iter().all(named))
        }
        None => ("Agent: ", named(args)),
    };
    // A line like it in a text of the input is the model's, and so is one that omp cut there.
    let input = json(args);
    let of_the_input = |line: &str| input.contains(json(&line).trim_matches('"'));
    let mut lines = title.lines().rev().filter(|line| line.starts_with(head));
    lines.find(|line| !told && !elided(line) && !of_the_input(line))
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

/// What "always" widens.
fn scope(tool: &str, tier: Option<Tier>) -> &'static str {
    match tier {
        Some(Tier::Files) => KEEP_FILES,
        Some(Tier::Beyond) => KEEP_BEYOND,
        Some(Tier::Unasked | Tier::Unplaced) => KEEP_ANY,
        None if tool == "bash" => KEEP_COMMAND,
        None => KEEP_TOOL,
    }
}

/// Whether a card with this would be cut on its way to the screen.
fn cut(ask: &ChatAsk) -> bool {
    let mut body = ChatItemBody::Request(ChatRequest {
        id: String::new(),
        about: None,
        ask: ask.clone(),
        answers: Vec::new(),
        options: Vec::new(),
        complete: true,
        state: RequestState::Open,
    });
    body.bound();
    matches!(body, ChatItemBody::Request(request) if !request.complete)
}

/// Compare the title with the start before hiding any repeated arguments.
fn consistent(tool: &str, args: &Map<String, Value>, title: &str) -> bool {
    let mut lines = title.split('\n').skip(1).skip_while(|line| of_omp(line));
    let Some(first) = lines.next() else {
        return true;
    };
    let agrees = |key: &str, shown: &str| {
        let Some(value) = args.get(key).and_then(Value::as_str) else {
            return false;
        };
        if elided(shown) {
            let prefix = shown.split_once("[…").map_or(shown, |(start, _)| start);
            value.starts_with(prefix)
        } else {
            value == shown
        }
    };
    match tool {
        "bash" => {
            let Some(start) = first.strip_prefix("Command: ") else {
                return false;
            };
            agrees(
                "command",
                &std::iter::once(start)
                    .chain(lines)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "edit" if first.starts_with("File: ") => {
            let path = first.trim_start_matches("File: ");
            agrees("path", path)
                || args
                    .get("input")
                    .and_then(Value::as_str)
                    .is_some_and(|input| {
                        input
                            .lines()
                            .any(|line| line.strip_prefix("@@:open ") == Some(path))
                    })
        }
        "eval" if first.starts_with("Language: ") => {
            lines.next() == Some("Code:") && agrees("code", &lines.collect::<Vec<_>>().join("\n"))
        }
        "read" if first.starts_with("Path: ") => agrees("path", &first["Path: ".len()..]),
        "write" => {
            let Some(path) = first.strip_prefix("Path: ") else {
                return false;
            };
            agrees("path", path)
                && (lines.next() != Some("Content:")
                    || agrees("content", &lines.collect::<Vec<_>>().join("\n")))
        }
        _ if first == "Arguments:" => {
            let body = lines.collect::<Vec<_>>().join("\n");
            elided(&body)
                || serde_json::from_str::<Map<String, Value>>(&body)
                    .is_ok_and(|shown| shown == *args)
        }
        _ => true,
    }
}

/// The card of an approval. What it does not show cannot be allowed.
pub(super) fn card(asked: &Asked, talk: &Talk, jobs: &Jobs, mode: Option<&str>) -> Card {
    let card = written_card(asked, talk, jobs, mode, true);
    // A card that is cut hides a part, so it is written again as one that cannot allow.
    if card.complete && cut(&card.ask) {
        return written_card(asked, talk, jobs, mode, false);
    }
    card
}

/// `fits` is false for a card that is known to be cut.
fn written_card(asked: &Asked, talk: &Talk, jobs: &Jobs, mode: Option<&str>, fits: bool) -> Card {
    let head = asked.title.lines().next().unwrap_or_default();
    let titled = head.strip_prefix(ASKS).unwrap_or(head);
    let inner = !asked.parent_tool_call_id.is_empty();
    let id = short_id(if inner {
        &asked.parent_tool_call_id
    } else {
        &asked.tool_call_id
    });
    let call = if inner {
        talk.calls.get(&id).or_else(|| jobs.call(&id))
    } else {
        talk.turn.as_ref().and_then(|turn| {
            talk.calls
                .get(&id)
                .filter(|call| call.turn.as_ref() == Some(&turn.id))
        })
    };
    // The call made inside another has no line of its own.
    let own = call.filter(|call| !inner && !call.cut && call.name == titled);
    let tool = own.map_or(titled, |call| &call.name);
    let args: Option<Map<String, Value>> = own
        .and_then(|call| serde_json::from_str(&call.input).ok())
        .filter(|args| consistent(tool, args, &asked.title));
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
    let known = matches!(mode, Some("always-ask" | "write" | "always-ask-cached"));
    let cached = mode == Some("always-ask-cached");
    let explicit = offered("Approve Once");
    let directory = offered("Approve").filter(|_| complete && cached && explicit.is_none());
    let once = explicit
        .or_else(|| offered("Approve").filter(|_| !cached))
        .filter(|_| complete && known);
    let chat = offered(&kept).filter(|_| complete && known && directory.is_none());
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
        let content = text("content").unwrap_or_default();
        say(if content.is_empty() {
            EMPTIES
        } else {
            OVERWRITES
        });
        if content.starts_with("#!") && !content.starts_with("#![") {
            say(RUNNABLE);
        }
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
    // Of a call made inside another only the title says the path.
    let of_title = || asked.title.lines().find_map(|l| l.strip_prefix("Path: "));
    let tier = own.and_then(|call| call.tier).or_else(|| match tool {
        "write" if inner => Some(of_title().map_or(Tier::Unplaced, Tier::of)),
        "write" | "edit" => Some(Tier::Unplaced),
        _ => None,
    });
    if chat.is_some() {
        say(scope(tool, tier));
    }
    if let Some(args) = &args {
        let mut said = said_by_omp(tool, &asked.title);
        if tool == "task" {
            said.extend(agent(&asked.title, args));
        }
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
            kept: allowance(tool, tier),
            directory,
            once,
            chat,
            refuse: offered("Deny"),
        },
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
            open,
            ..
        } = &mut self.0;
        if asked.method == "cancel" {
            return dialogs.withdrawn(step, &asked.target_id);
        }
        // An extension may say `approval` too; only omp's own names a call.
        let approval = asked.method == "select" && asked.approval && !asked.tool_call_id.is_empty();
        dialogs.asked(step, pipe, talk, asked, |asked, talk| {
            if approval {
                let certain = !open.unsure && !super::launch::overridden(open.trust, &open.shown);
                let mode =
                    certain.then_some(open.settings.permission.as_deref().unwrap_or("always-ask"));
                Some(card(asked, talk, jobs, mode))
            } else if asked.method == "form" {
                Some(form::card(asked, !asking.is_empty()))
            } else {
                let mut card = dialogs::card(asked)?;
                if asked.secret
                    && matches!(asked.method.as_str(), "editor" | "input")
                    && let ChatAsk::Question { text, .. } = &mut card.ask
                {
                    form::warn(text);
                }
                Some(card)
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
