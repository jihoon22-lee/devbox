//! What a card says: built from the request's input, every field of it, and how far "always"
//! would reach.

use super::Rule;
use crate::adapter::claude::{items, wire};
use crate::adapter::diff::sides;
use crate::model::text::visible;
use crate::model::{ChatAsk, ChatChoice, ChatItemBody, ChatRequest, PermissionAction};
use serde_json::{Map, Value};

const SUBAGENT: &str = "Claude Code가 따로 맡긴 일이 묻습니다.";
const ONLY_THAT: &str = " [거절하고 중단]은 그 일만 멈춥니다.";
const WRITES_ALL: &str = "이 파일 전체를 아래 내용으로 씁니다. 이미 있던 내용은 남지 않습니다.";
const PART: &str = "바꾸는 글은 줄의 일부일 수 있습니다.";
const EMPTIES: &str = "이 파일을 빈 파일로 만듭니다. 이미 있던 내용은 남지 않습니다.";
const KEEP_COMMAND: &str = "계속 허용하면 이 대화에서 이 명령을 다시 묻지 않습니다. \
    배경에서 돌리거나, 다른 명령에 이어 쓰거나, 샌드박스 밖에서 돌려도 같습니다.";
const KEEP_EDIT: &str = "계속 허용하면 이 대화에서 이 파일은 묻지 않고 고칩니다.";
const KEEP_READ: &str = "계속 허용하면 이 대화에서 이 파일은 묻지 않고 읽습니다.";
const KEEP_TOOL: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다.";
/// A path with one of these would be read as a pattern by a rule.
const PATTERN: [char; 9] = ['*', '?', '[', ']', '{', '}', '!', '\\', '#'];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bash,
    Write,
    Edit,
    Notebook,
    Read,
    Fetch,
    Mcp,
    Plan,
    Other,
}

impl Kind {
    fn of(tool: &str) -> Self {
        match tool {
            "Bash" => Self::Bash,
            "Write" => Self::Write,
            "Edit" => Self::Edit,
            "NotebookEdit" => Self::Notebook,
            "Read" => Self::Read,
            "WebFetch" => Self::Fetch,
            "ExitPlanMode" => Self::Plan,
            tool if tool.starts_with("mcp__") => Self::Mcp,
            _ => Self::Other,
        }
    }

    /// The fields the card shows in its subject or its file.
    fn shown(self) -> &'static [&'static str] {
        match self {
            Self::Bash => &["command"],
            Self::Write => &["file_path", "content"],
            Self::Edit => &["file_path", "old_string", "new_string"],
            Self::Notebook => &["notebook_path", "new_source"],
            Self::Read => &["file_path"],
            Self::Fetch => &["url"],
            Self::Plan => &["plan"],
            Self::Mcp | Self::Other => &[],
        }
    }

    fn is_file(self) -> bool {
        matches!(self, Self::Write | Self::Edit | Self::Notebook)
    }
}

/// A name on its own line cannot start another one.
fn one_line(text: &str) -> String {
    visible(text).replace('\n', "\\u{a}")
}

fn text<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    fields.get(name).and_then(Value::as_str)
}

/// The domain of the rule the tool suggests. We do not read addresses ourselves.
fn domain(request: &wire::CanUseTool) -> Option<&str> {
    request
        .permission_suggestions
        .iter()
        .flatten()
        .filter(|s| s.kind.as_deref() == Some("addRules") && s.behavior.as_deref() == Some("allow"))
        .flat_map(|s| s.rules.iter().flatten())
        .filter(|rule| rule.tool_name.as_deref() == Some("WebFetch"))
        .find_map(|rule| rule.rule_content.as_deref()?.strip_prefix("domain:"))
}

/// Every suggestion adds rules for commands and nothing else: a command that also needs a folder
/// or another mode is asked about again whatever the rule says.
fn only_command_rules(request: &wire::CanUseTool) -> bool {
    let suggestions = request
        .permission_suggestions
        .as_deref()
        .unwrap_or_default();
    !suggestions.is_empty()
        && suggestions.iter().all(|s| {
            let rules = s.rules.as_deref().unwrap_or_default();
            s.kind.as_deref() == Some("addRules")
                && s.behavior.as_deref() == Some("allow")
                && !rules.is_empty()
                && rules.iter().all(|r| r.tool_name.as_deref() == Some("Bash"))
        })
}

/// The tool suggests to read the folder a file is in, and for a folder that folder itself. A rule
/// for a folder would open all that is in it.
fn names_a_file(request: &wire::CanUseTool, path: &str) -> bool {
    let Some((parent, name)) = path.rsplit_once('/') else {
        return false;
    };
    let read = || {
        request
            .permission_suggestions
            .iter()
            .flatten()
            .filter(|s| {
                s.kind.as_deref() == Some("addRules") && s.behavior.as_deref() == Some("allow")
            })
            .flat_map(|s| s.rules.iter().flatten())
            .filter(|rule| rule.tool_name.as_deref() == Some("Read"))
            .filter_map(|rule| rule.rule_content.as_deref())
    };
    let (above, itself) = (format!("/{parent}/**"), format!("/{path}/**"));
    !name.is_empty() && read().any(|rule| rule == above) && read().all(|rule| rule != itself)
}

/// The rule that allows exactly what is shown, and the sentence that says so.
fn always(
    kind: Kind,
    request: &wire::CanUseTool,
    fields: &Map<String, Value>,
) -> Option<(Rule, String)> {
    if request.suppress_always_allow_rule == Some(true)
        || request.requires_user_interaction == Some(true)
    {
        return None;
    }
    let reason = request.decision_reason_type.as_deref();
    let rule = |tool: &str, content: Option<String>| Rule {
        tool: tool.to_owned(),
        content,
    };
    match kind {
        Kind::Bash => {
            let command = text(fields, "command")?;
            let exact = !command.is_empty() && !command.contains('*');
            (exact && only_command_rules(request)).then(|| {
                let rule = rule("Bash", Some(command.to_owned()));
                (rule, KEEP_COMMAND.to_owned())
            })
        }
        Kind::Write | Kind::Edit | Kind::Notebook | Kind::Read => {
            let name = if kind == Kind::Notebook {
                "notebook_path"
            } else {
                "file_path"
            };
            let path = text(fields, name)?;
            let plain = path.starts_with('/') && !path.contains(PATTERN);
            let plain = plain && (kind != Kind::Read || names_a_file(request, path));
            (plain && matches!(reason, None | Some("workingDir"))).then(|| {
                let (tool, said) = if kind == Kind::Read {
                    ("Read", KEEP_READ)
                } else {
                    ("Edit", KEEP_EDIT)
                };
                (rule(tool, Some(format!("/{path}"))), said.to_owned())
            })
        }
        Kind::Fetch => {
            // With a `*` it would be a rule for more than the domain that was shown.
            let host = domain(request).filter(|host| reason.is_none() && !host.contains('*'))?;
            let said =
                format!("계속 허용하면 이 대화에서 {host}의 모든 주소를 묻지 않고 읽습니다.");
            Some((rule("WebFetch", Some(format!("domain:{host}"))), said))
        }
        Kind::Mcp => {
            let tool = request.tool_name.as_deref()?;
            reason
                .is_none()
                .then(|| (rule(tool, None), KEEP_TOOL.to_owned()))
        }
        Kind::Plan | Kind::Other => None,
    }
}

/// What the fields that are not shown elsewhere say, in the order of their names.
fn others(kind: Kind, fields: &Map<String, Value>, said: &mut Vec<String>) {
    for (name, value) in fields {
        // Of a cell that is deleted the new source is in no diff.
        let deleted =
            name == "new_source" && text(fields, "edit_mode") == Some("delete") && *value != "";
        if kind.shown().contains(&name.as_str()) && value.is_string() && !deleted {
            continue;
        }
        let sentence = match (name.as_str(), value) {
            ("run_in_background", Value::Bool(true)) => "배경에서 실행합니다.",
            ("replace_all", Value::Bool(true)) => "같은 글을 모두 바꿉니다.",
            ("edit_mode", value) if *value == "delete" => "이 셀을 지웁니다.",
            ("edit_mode", value) if *value == "insert" => "이 셀 뒤에 새 셀을 넣습니다.",
            ("run_in_background" | "replace_all", Value::Bool(false)) => continue,
            ("edit_mode", value) if *value == "replace" => continue,
            // The model's words, and a time limit: what is allowed stays the same.
            ("description" | "timeout", _) if kind == Kind::Bash => continue,
            ("planFilePath", Value::String(path)) if kind == Kind::Plan => {
                said.push(format!("계획 파일: {path}"));
                continue;
            }
            _ => {
                said.push(format!("{}: {value}", one_line(name)));
                continue;
            }
        };
        said.push(sentence.to_owned());
    }
}

/// Of a subagent's card whose request has no turn any more.
pub(super) fn stops_only_that(card: &mut ChatRequest) {
    if let ChatAsk::Permission {
        reason: Some(reason),
        ..
    } = &mut card.ask
    {
        *reason = reason.replacen(SUBAGENT, &format!("{SUBAGENT}{ONLY_THAT}"), 1);
    }
}

/// The card without its id, what it is about and its state, and the rule of "always". `after`
/// is what a plan's card says comes after it.
pub(super) fn of(
    request: &wire::CanUseTool,
    input: Option<&Value>,
    turnless: bool,
    after: Option<String>,
) -> (ChatRequest, Option<Rule>) {
    let tool = request.tool_name.as_deref();
    let name = tool.unwrap_or_default();
    let kind = Kind::of(name);
    let none = Map::new();
    let fields = input.and_then(Value::as_object);
    let empty_plan =
        kind == Kind::Plan && fields.and_then(|fields| text(fields, "plan")) == Some("");
    let complete = tool.is_some()
        && !empty_plan
        && fields.is_some_and(|fields| {
            // A cell deletion has no diff for the user to inspect.
            !(kind == Kind::Notebook && text(fields, "edit_mode") == Some("delete"))
                && kind.shown().iter().all(|name| text(fields, name).is_some())
        });
    let fields = fields.unwrap_or(&none);
    // Two texts that differ and are drawn the same are not all on the card.
    let complete = complete
        && !(kind == Kind::Edit
            && sides(
                text(fields, "old_string").unwrap_or_default(),
                text(fields, "new_string").unwrap_or_default(),
            )
            .hidden);
    let of_field = |name: &str| visible(text(fields, name).unwrap_or_default());
    let pretty = || {
        input
            .and_then(|input| serde_json::to_string_pretty(input).ok())
            .map_or_else(String::new, |input| visible(&input))
    };
    let (action, subject) = match kind {
        Kind::Bash => (PermissionAction::Command, of_field("command")),
        Kind::Write | Kind::Edit | Kind::Notebook => (PermissionAction::Files, String::new()),
        Kind::Read => (PermissionAction::Access, of_field("file_path")),
        Kind::Fetch => {
            let url = of_field("url");
            let subject = match domain(request) {
                Some(host) => format!("{}\n{url}", one_line(host)),
                None => url,
            };
            (PermissionAction::Access, subject)
        }
        Kind::Mcp => {
            let rest = name.strip_prefix("mcp__").unwrap_or(name);
            let (server, tool) = rest.split_once("__").unwrap_or(("", rest));
            let named = request.mcp_server.as_ref();
            let server = named.and_then(|s| s.name.as_deref()).unwrap_or(server);
            let head = format!("{} · {}", one_line(server), one_line(tool));
            (PermissionAction::Tool, format!("{head}\n{}", pretty()))
        }
        Kind::Plan => (PermissionAction::Tool, of_field("plan")),
        Kind::Other => {
            let subject = format!("{}\n{}", one_line(name), pretty());
            (PermissionAction::Tool, subject)
        }
    };
    let files = match input.filter(|_| kind.is_file()) {
        Some(input) => match items::body(name, input) {
            Some(ChatItemBody::Files { files, .. }) => files,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };

    let mut said = Vec::new();
    if request.agent_id.is_some() {
        let only = if turnless { ONLY_THAT } else { "" };
        said.push(format!("{SUBAGENT}{only}"));
    }
    if kind == Kind::Write {
        let empty = text(fields, "content") == Some("");
        said.push(if empty { EMPTIES } else { WRITES_ALL }.to_owned());
    }
    if kind == Kind::Edit {
        said.push(PART.to_owned());
    }
    said.extend(after);
    if !matches!(kind, Kind::Mcp | Kind::Other) {
        others(kind, fields, &mut said);
    }
    said.extend(request.decision_reason.clone());
    let path = text(fields, "file_path").or_else(|| text(fields, "notebook_path"));
    if let Some(blocked) = &request.blocked_path
        && path != Some(blocked.as_str())
    {
        said.push(format!("경로: {blocked}"));
    }
    if kind == Kind::Other {
        said.extend(request.description.clone());
    }
    let rule = always(kind, request, fields)
        .filter(|_| complete)
        .map(|(rule, sentence)| {
            said.push(sentence);
            rule
        });
    let mut answers = vec![ChatChoice::Refuse, ChatChoice::RefuseAndStop];
    if complete {
        let allows = [ChatChoice::AllowOnce, ChatChoice::AllowChat];
        let count = if rule.is_some() { 2 } else { 1 };
        answers.splice(0..0, allows.into_iter().take(count));
    }
    let reason = (!said.is_empty()).then(|| visible(&said.join("\n")));
    let card = ChatRequest {
        ask: ChatAsk::Permission {
            action,
            subject,
            folder: None,
            files,
            reason,
        },
        answers,
        complete,
        ..ChatRequest::default()
    };
    (card, rule)
}
