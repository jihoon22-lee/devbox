//! Local, read-only projection. Only the connection service masks and encodes
//! these events. No endpoint, tool arguments or conversation IDs are exported.
use crate::state::Services;
use devbox_agents::{
    ItemStatus,
    chat::replay::{ReplayFault, ReplayItem},
};
use devbox_api::connections::{
    AgUiReplay, ConnectionError, ExternalEvent, ExternalEventKind, ExternalFault, ReplayTurn,
};
use devbox_protocol::Fail;

#[cfg(test)]
mod tests;

fn binding(prefix: &str) -> bool {
    // A2UI uses a JSON Pointer here, not a path on the local file system.
    prefix
        .strip_suffix('"')
        .and_then(|s| s.trim_end().strip_suffix(':'))
        .is_some_and(|s| s.trim_end().ends_with("\"@path\""))
}

fn contains_path(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if lower.contains("file://")
        || lower.contains("![")
        || lower.contains("<img")
        || lower.contains(":\\")
        || lower.contains(".\\")
        || lower.contains("~\\")
        || lower.contains("\\\\")
    {
        return true;
    }
    lower.match_indices('/').any(|(at, _)| {
        let before = &lower[..at];
        let after = &lower[at + 1..];
        if after.is_empty() || after.starts_with(char::is_whitespace) || binding(before) {
            return false;
        }
        if after.starts_with('/') && (before.ends_with("https:") || before.ends_with("http:")) {
            return false;
        }
        // Punctuation includes Markdown emphasis, Unicode quotes, wide
        // delimiters, bullets and invisible separators. The second slash of
        // an ordinary HTTP URL is not a new path.
        before
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '/')
    })
}

// File paths and attachments have no place in a standalone replay. Remove a
// whole affected line rather than retaining a path suffix after a space.
fn visible(text: String) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.to_ascii_lowercase().contains("data:image/") {
            // An inline image can wrap over multiple lines. Keep only the
            // preceding text instead of leaking a suffix of its encoded data.
            out.push_str("[이미지 생략]");
            break;
        }
        if contains_path(line) {
            out.push_str("[경로 또는 첨부 생략]");
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

fn status(value: ItemStatus) -> Result<&'static str, ExternalFault> {
    match value {
        ItemStatus::Done => Ok("완료"),
        ItemStatus::Failed => Ok("실패"),
        ItemStatus::Refused => Ok("거절"),
        ItemStatus::Stopped => Ok("중지"),
        ItemStatus::Running => Err(ExternalFault::Changed),
    }
}

fn convert(rows: Vec<ReplayItem>) -> Result<Vec<ExternalEvent>, ExternalFault> {
    use ExternalEventKind as Kind;
    let mut events = Vec::new();
    for row in rows {
        let event = |kind, text| ExternalEvent {
            kind,
            id: None,
            name: None,
            text,
        };
        let (name, state) = match row {
            ReplayItem::User(text) => {
                events.push(event(Kind::User, visible(text)));
                continue;
            }
            ReplayItem::Answer(text) => {
                events.push(event(Kind::Answer, visible(text)));
                continue;
            }
            ReplayItem::Plan => {
                events.push(event(Kind::Progress, "계획 갱신".into()));
                continue;
            }
            ReplayItem::Tool(value) => ("도구", value),
            ReplayItem::Command(value) => ("명령", value),
            ReplayItem::Files(value) => ("파일 변경", value),
        };
        // A local command is not an advertised AG-UI function. A synthetic
        // pair gives it a closed lifecycle without disclosing any arguments.
        let key = Some(format!("step-{}", events.len()));
        events.push(ExternalEvent {
            kind: Kind::Tool,
            id: key.clone(),
            name: Some(name.into()),
            text: "{}".into(),
        });
        events.push(ExternalEvent {
            kind: Kind::ToolResult,
            id: key,
            name: None,
            text: status(state)?.into(),
        });
    }
    if events.len() > 256 {
        return Err(ExternalFault::TooLarge);
    }
    Ok(events)
}

pub(super) async fn read(s: &Services, p: ReplayTurn) -> Result<AgUiReplay, Fail<ConnectionError>> {
    let rows = s
        .agents
        .replay_turn(p.id, p.generation, p.turn, p.position)
        .await
        .map_err(|fault| match fault {
            ReplayFault::Changed => ExternalFault::Changed,
            ReplayFault::TooLarge => ExternalFault::TooLarge,
            ReplayFault::Unavailable => ExternalFault::Unavailable,
        })?;
    s.connections.replay(convert(rows)?).await
}
