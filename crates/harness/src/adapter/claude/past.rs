//! Claude Code's own history of a conversation: what it says of instructions whose delivery the
//! daemon could not store.

use super::config_folder;
use crate::adapter::{Open, Place};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs::{self, File, Metadata};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_FOLDERS: usize = 10_000;
/// Of one history, from its end.
const MAX_READ: u64 = 64 * 1024 * 1024;
const MAX_LINE: usize = 4 * 1024 * 1024;

/// What [`crate::adapter::Tool::recall`] means: `open` can be used after an error too.
pub fn recall(open: &mut Open, place: &Place<'_>) -> io::Result<()> {
    // Only what is found goes back, so an error leaves nothing that was not confirmed.
    let wanted = std::mem::take(&mut open.unsettled);
    let mut found = BTreeSet::new();
    let result = look(open, place, &wanted, &mut found);
    open.unsettled = wanted.into_iter().filter(|id| found.contains(id)).collect();
    result
}

/// Looks in every project folder: the tool finds a conversation by its id from any folder.
fn look(
    open: &mut Open,
    place: &Place<'_>,
    wanted: &[String],
    found: &mut BTreeSet<String>,
) -> io::Result<()> {
    let Some(conversation) = &mut open.conversation else {
        return Ok(());
    };
    let invalid = |what| io::Error::new(ErrorKind::InvalidInput, what);
    if !is_uuid(&conversation.id) {
        return Err(invalid("the conversation id is not a UUID"));
    }
    let Some(config) = config_folder(place) else {
        return Err(invalid("the config folder of Claude Code cannot be read"));
    };
    let projects = match fs::read_dir(config.join("projects")) {
        Ok(projects) => projects,
        Err(error) if missing(&error) => return Ok(()),
        Err(error) => return Err(error),
    };
    let name = format!("{}.jsonl", conversation.id);
    let mut folders = 0;
    for project in projects {
        let project = project?.path();
        if !metadata(&project)?.is_some_and(|meta| meta.is_dir()) {
            continue;
        }
        folders += 1;
        if folders > MAX_FOLDERS {
            return Err(io::Error::other("too many history folders"));
        }
        let file = project.join(&name);
        if metadata(&file)?.is_some_and(|meta| meta.is_file()) {
            conversation.used = true;
            if !wanted.is_empty() {
                read(&file, wanted, MAX_READ, MAX_LINE, found)?;
            }
        }
    }
    Ok(())
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// `None` for what is not there.
fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Adds to `found` the `wanted` ids that the last `max_read` bytes of `file` show in the
/// conversation. A line over `max_line` bytes is not collected.
pub(super) fn read(
    file: &Path,
    wanted: &[String],
    max_read: u64,
    max_line: usize,
    found: &mut BTreeSet<String>,
) -> io::Result<()> {
    let mut file = File::open(file)?;
    let start = file.metadata()?.len().saturating_sub(max_read);
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(file.take(max_read));
    // Begun in the middle, the first line is not whole.
    let mut skipped = start > 0;
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let end = chunk.iter().position(|&byte| byte == b'\n');
        let part = &chunk[..end.unwrap_or(chunk.len())];
        skipped |= line.len() + part.len() > max_line;
        if !skipped {
            line.extend_from_slice(part);
        }
        let taken = end.map_or(chunk.len(), |end| end + 1);
        reader.consume(taken);
        if end.is_some() {
            if !skipped {
                note(&line, wanted, found);
            }
            skipped = false;
            line.clear();
        }
    }
    if !skipped {
        note(&line, wanted, found);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    uuid: Option<String>,
    attachment: Option<Attachment>,
}

#[derive(Deserialize)]
struct Attachment {
    #[serde(rename = "type")]
    kind: Option<String>,
    source_uuid: Option<String>,
}

/// The two marks of an instruction that entered the conversation. A `queue-operation` names one
/// too, also one that was taken back, so it is none.
fn note(line: &[u8], wanted: &[String], found: &mut BTreeSet<String>) {
    let Ok(text) = std::str::from_utf8(line) else {
        return;
    };
    // Most lines name none of them and are not worth parsing.
    if !wanted.iter().any(|id| text.contains(id.as_str())) {
        return;
    }
    let Ok(line) = serde_json::from_str::<Line>(text) else {
        return;
    };
    let id = match (line.kind.as_str(), line.attachment) {
        ("user", _) => line.uuid,
        ("attachment", Some(attachment))
            if attachment.kind.as_deref() == Some("queued_command") =>
        {
            attachment.source_uuid
        }
        _ => return,
    };
    if let Some(id) = id.filter(|id| wanted.contains(id)) {
        found.insert(id);
    }
}
