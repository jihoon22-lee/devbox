//! What omp is started with: its arguments and the mode of approvals.

use super::own;
use super::trust::SETTINGS;
use crate::adapter::checkout::{Seen, seen};
use crate::adapter::rpc::Record;
use crate::adapter::rpc::settings::flags;
use crate::adapter::{FolderSettings, Open, Place};
use crate::model::PermissionChoice;
use crate::profile::invocation;
use std::io::Read;
use std::path::PathBuf;

/// An earlier selector can add names. An option terminator can hide ours.
pub(super) fn selectable(command: &str) -> bool {
    invocation(command, None).is_some_and(|line| {
        !line.unresolved
            && !line.words[1..].iter().any(|arg| {
                matches!(
                    arg.split('=').next(),
                    Some("--" | "--only-mcp" | "--mcp" | "--mcp-config" | "--config" | "--profile")
                )
            })
    })
}

fn selector() -> String {
    let mut bytes = [0u8; 16];
    // A failure to obtain randomness must fail the launch, never fall back to a fixed name.
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .expect("random MCP selector");
    format!("--only-mcp=devbox-{:032x}", u128::from_le_bytes(bytes))
}

/// The record whose file the conversation is reopened from. `None` where it is made anew.
pub(super) fn reopened(open: &Open) -> Option<Record> {
    open.conversation.as_ref().filter(|c| c.used)?;
    Record::of(open).ok().flatten()
}

pub(super) fn arguments(open: &Open) -> Vec<String> {
    let cwd = format!("--cwd={}", open.folder.to_string_lossy());
    let mut arguments: Vec<String> = ["--mode", "rpc-ui", "--allow-home", &cwd]
        .map(Into::into)
        .into();
    let mut add = |words: &[&str]| arguments.extend(words.iter().map(|&w| w.to_owned()));
    // Else it starts the language servers that lie in the folder, asking nobody.
    if open.trust != FolderSettings::Use {
        add(&["--no-lsp"]);
    }
    if open.trust == FolderSettings::Without {
        // Only a name chosen after the folder settings were written is selected.
        add(&["--no-extensions", "--no-skills", "--no-rules", &selector()]);
    }
    match reopened(open) {
        // Never by the id: omp would open the folder the record names and run its files.
        Some(record) => add(&["--resume", &record.file.to_string_lossy()]),
        None => add(&["--session-id", &open.fresh]),
    }
    let mode = open.settings.permission.as_deref();
    let mode = mode.filter(|mode| !mode.is_empty());
    add(&["--approval-mode", mode.unwrap_or("always-ask")]);
    arguments.extend(flags(open));
    arguments
}

/// The folder's settings win over the mode we ask for.
pub(super) fn overridden(trust: FolderSettings, shown: &[PathBuf]) -> bool {
    let wins =
        |path: &PathBuf| SETTINGS.iter().any(|name| path.ends_with(name)) || path.ends_with(".env");
    trust == FolderSettings::Use && shown.iter().any(wins)
}

pub(super) fn permissions(
    trust: FolderSettings,
    shown: &[PathBuf],
    command: &str,
) -> Vec<PermissionChoice> {
    let choice = |value: &str, label: &str, note: &str| PermissionChoice {
        value: value.into(),
        label: label.into(),
        note: note.into(),
    };
    let mut choices = vec![
        choice(
            "always-ask",
            "실행 전에 묻기",
            "파일 수정과 명령 실행을 먼저 묻습니다. 파일과 웹을 읽고 찾는 것, omp 설정에서 허용한 도구, 허용한 하위 작업이 하는 일은 묻지 않습니다.",
        ),
        choice(
            "write",
            "명령만 묻기",
            "명령 실행을 먼저 묻습니다. 파일 수정과 MCP 도구는 묻지 않습니다. omp가 이 폴더의 omp 설정을 고치면 명령도 묻지 않게 될 수 있습니다.",
        ),
        choice(
            "yolo",
            "묻지 않고 실행",
            "모든 일을 묻지 않고 합니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다.",
        ),
    ];
    if invocation(command, None).is_some_and(|line| own::unasked(&line.words[1..]))
        || overridden(trust, shown)
    {
        choices.retain(|choice| choice.value == "yolo");
    }
    choices
}

/// See `Tool::recall`. What cannot be read leaves the narrower side.
pub(super) fn recall(open: &mut Open, place: &Place<'_>) {
    open.unsettled.clear();
    let parsed = invocation(place.command, None);
    let line = parsed.as_ref();
    let args = line.map_or(&[][..], |line| &line.words[1..]);
    open.program = own::program(line);
    // A conversation without an instruction has no file, so one that may be there was used.
    if open.conversation.as_ref().is_some_and(|c| !c.used)
        && let Ok(Some(record)) = Record::of(open)
        && !matches!(seen(&record.file), Ok(Seen::Absent))
        && let Some(conversation) = &mut open.conversation
    {
        conversation.used = true;
    }
    open.unsure = line.is_none_or(|line| line.unresolved);
    // A literal flag overrides the selected mode. Text inside a prompt does not.
    let mode = if own::unasked(args) {
        "yolo".to_owned()
    } else {
        let chosen = open.settings.permission.take();
        chosen.filter(|mode| !mode.is_empty()).unwrap_or_else(|| {
            let kept = line
                .filter(|line| !line.unresolved)
                .and_then(|line| own::named(args).or_else(|| own::written(place, line)));
            kept.or_else(|| own::narrowest(place, args))
                .unwrap_or("always-ask")
                .to_owned()
        })
    };
    open.settings.permission = Some(mode);
}
