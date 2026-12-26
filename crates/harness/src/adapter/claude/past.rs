//! Claude Code's own history of a conversation: what it says of instructions whose delivery the
//! daemon could not store.

use super::config_folder;
use crate::adapter::checkout::present;
use crate::adapter::{Conversation, Kept, Open, PastRefusal, Place};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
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

/// What [`crate::adapter::Tool::kept`] means.
pub fn kept(conversation: &Conversation, place: &Place<'_>) -> Kept {
    let mut file = None;
    let looked = histories(&conversation.id, place, |found| {
        file.get_or_insert_with(|| found.to_owned());
        Ok(())
    });
    match (file, looked) {
        (Some(file), _) => Kept::Yes(Some(file)),
        (None, Ok(())) => Kept::Gone,
        (None, Err(_)) => Kept::Unknown,
    }
}

/// The name of the folder in which Claude Code keeps the histories of the work folder `folder`,
/// a real path. `/a-b` and `/a/b` have the same one.
pub fn project_name(folder: &str) -> String {
    folder
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Whether the conversation `id` was held in the folder of `place`: the tool itself would open it
/// in any other. Only looks where its history is.
pub fn linked(id: &str, place: &Place<'_>) -> Result<(), PastRefusal> {
    let name = place.folder.to_str().map(project_name);
    let name = name.ok_or(PastRefusal::Failed)?;
    let (mut found, mut here) = (false, false);
    let looked = histories(id, place, |file| {
        found = true;
        let project = file.parent().and_then(Path::file_name);
        here |= project == Some(OsStr::new(&name));
        Ok(())
    });
    match looked {
        _ if here => Ok(()),
        Err(_) => Err(PastRefusal::Failed),
        Ok(()) if found => Err(PastRefusal::OtherFolder),
        Ok(()) => Err(PastRefusal::NotFound),
    }
}

fn look(
    open: &mut Open,
    place: &Place<'_>,
    wanted: &[String],
    found: &mut BTreeSet<String>,
) -> io::Result<()> {
    let Some(conversation) = &mut open.conversation else {
        return Ok(());
    };
    let Conversation { id, used } = conversation;
    histories(id, place, |file| {
        *used = true;
        if wanted.is_empty() {
            return Ok(());
        }
        read(file, wanted, MAX_READ, MAX_LINE, found)
    })
}

/// Gives every history of the conversation `id` to `each`. Looks in every project folder: the
/// tool finds a conversation by its id from any folder.
fn histories(
    id: &str,
    place: &Place<'_>,
    mut each: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let invalid = |what| io::Error::new(ErrorKind::InvalidInput, what);
    if !is_uuid(id) {
        return Err(invalid("the conversation id is not a UUID"));
    }
    let Some(config) = config_folder(place) else {
        return Err(invalid("the config folder of Claude Code cannot be read"));
    };
    let projects = config.join("projects");
    if present(fs::symlink_metadata(&projects))?.is_some_and(|m| m.is_symlink()) {
        return Err(invalid("linked history folder"));
    }
    let Some(projects) = present(fs::read_dir(projects))? else {
        return Ok(());
    };
    let name = format!("{id}.jsonl");
    let mut folders = 0;
    for project in projects {
        let project = project?.path();
        if !present(fs::symlink_metadata(&project))?.is_some_and(|meta| meta.is_dir()) {
            continue;
        }
        folders += 1;
        if folders > MAX_FOLDERS {
            return Err(io::Error::other("too many history folders"));
        }
        let file = project.join(&name);
        if present(fs::symlink_metadata(&file))?.is_some_and(|meta| meta.is_file()) {
            each(&file)?;
        }
    }
    Ok(())
}

/// Whether this is a whole ID.
pub fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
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
