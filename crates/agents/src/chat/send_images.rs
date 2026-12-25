//! The images of an instruction: whether it may carry them, what its tool gets of them and what
//! the conversation shows.
//!
//! An instruction never goes out without its images. A file can go away after the instruction was
//! taken, so it is looked at once more right before the tool gets the instruction.

use super::{
    conversation::features_of,
    image_folder::Folder,
    images::{IMAGE_BYTES, IMAGE_COUNT, ImageRefusal, Row, checked_ids, image_path, own_folder},
    model::ChatProcess,
    store::ChatRow,
    submit::Refusal,
};
use crate::{model::AgentsError, reserve::named_tool};
use data_encoding::{BASE64, HEXLOWER};
use devbox_core::Paths;
use devbox_harness::{
    adapter::{ChatContent, ImageForm, InstructImage, Tool},
    model::ChatImage,
};
use rusqlite::Transaction;
use sha2::{Digest, Sha256};
use std::io;

/// Why an instruction was not sent. The user sees it.
const UNREADABLE: &str = "그림을 읽을 수 없습니다";
/// It took them when the instruction was stored, and was opened as another version since.
const NOT_TAKEN: &str = "이 도구는 그림을 받지 않습니다";

/// A new process announces its own capabilities before the instruction goes out.
pub(super) fn takes(chat: &ChatRow, announced: bool) -> bool {
    match chat.record.process {
        ChatProcess::Off | ChatProcess::Starting => {
            named_tool(&chat.record.tool).is_some_and(|tool| tool.images() != ImageForm::No)
        }
        _ => announced,
    }
}

/// Whether an instruction for `task` may carry the images it names. `takes`: the tool takes images
/// with it. Writes nothing.
pub(super) fn check(
    tx: &Transaction<'_>,
    paths: &Paths,
    task: &str,
    content: &ChatContent,
    takes: bool,
) -> Result<(), Refusal> {
    let ids = content.images();
    if ids.is_empty() {
        return Ok(());
    }
    if !takes {
        return Err(AgentsError::ImagesUnsupported {}.into());
    }
    if ids.len() > IMAGE_COUNT {
        return Err(AgentsError::from(ImageRefusal::Count).into());
    }
    let files = Files::of(paths, task);
    let mut bytes = 0;
    for id in ids {
        checked_ids(task, id)?;
        let image = whole(tx, task, id)?.map(|(image, _)| image);
        let Some(image) = image.filter(|image| files.has(image)) else {
            return Err(AgentsError::ImageMissing { id: id.clone() }.into());
        };
        bytes += image.size;
    }
    if bytes > IMAGE_BYTES {
        return Err(AgentsError::from(ImageRefusal::Size).into());
    }
    Ok(())
}

/// The images of a stored instruction stay as long as its task.
pub(super) fn keep(tx: &Transaction<'_>, content: &ChatContent) -> rusqlite::Result<()> {
    for id in content.images() {
        tx.execute("UPDATE agents_images SET used=1 WHERE id=?1", [id])?;
    }
    Ok(())
}

/// What the tool gets of the images, or why the instruction must not go out.
pub(super) fn load(
    tx: &Transaction<'_>,
    paths: &Paths,
    chat: &ChatRow,
    tool: &dyn Tool,
    content: &ChatContent,
) -> rusqlite::Result<Result<Vec<InstructImage>, &'static str>> {
    let ids = content.images();
    if ids.is_empty() {
        return Ok(Ok(Vec::new()));
    }
    let form = tool.images();
    if form == ImageForm::No || !features_of(&chat.record).images {
        return Ok(Err(NOT_TAKEN));
    }
    let files = Files::of(paths, &chat.id);
    let mut images = Vec::new();
    for id in ids {
        let row = whole(tx, &chat.id, id)?;
        let data = row.and_then(|(image, sha256)| {
            // Catch damage or replacement of Devbox's private copy before handing it to the tool.
            let bytes = files.verified(&image, &sha256)?;
            let data = if form == ImageForm::Bytes {
                BASE64.encode(&bytes)
            } else {
                String::new()
            };
            Some((image.mime, data))
        });
        let Some((mime, data)) = data else {
            tracing::warn!(agent = %chat.id, image = %id, "an instruction was not sent without its image");
            return Ok(Err(UNREADABLE));
        };
        images.push(InstructImage {
            mime,
            path: image_path(paths, &chat.id, id),
            data,
        });
    }
    Ok(Ok(images))
}

/// The images as the conversation shows them.
pub(super) fn shown(
    tx: &Transaction<'_>,
    task: &str,
    content: &ChatContent,
) -> rusqlite::Result<Vec<ChatImage>> {
    let mut images = Vec::new();
    for id in content.images() {
        images.extend(whole(tx, task, id)?.map(|(image, _)| image));
    }
    Ok(images)
}

/// An image of `task` of which all bytes came, and their hash.
fn whole(
    tx: &Transaction<'_>,
    task: &str,
    id: &str,
) -> rusqlite::Result<Option<(ChatImage, String)>> {
    let row = Row::read(tx, id)?.filter(|row| row.task == task);
    Ok(row.and_then(|row| {
        let sha256 = row.sha256.clone();
        Some((row.done(id)?, sha256))
    }))
}

/// The files of a task's images. One that cannot be read is as good as gone.
struct Files(Option<Folder>);

impl Files {
    fn of(paths: &Paths, task: &str) -> Self {
        Self(told(task, Folder::open(&own_folder(paths, task))))
    }

    fn has(&self, image: &ChatImage) -> bool {
        let size = self.0.as_ref();
        let size = size.and_then(|folder| told(&image.id, folder.size(&image.id)));
        size == Some(image.size)
    }

    fn verified(&self, image: &ChatImage, sha256: &str) -> Option<Vec<u8>> {
        let bytes = told(&image.id, self.0.as_ref()?.read(&image.id))?;
        let same = HEXLOWER.encode(&Sha256::digest(&bytes)) == sha256;
        same.then_some(bytes)
    }
}

fn told<T>(id: &str, found: io::Result<Option<T>>) -> Option<T> {
    found.unwrap_or_else(|error| {
        tracing::warn!(id, kind = ?error.kind(), "images were not read");
        None
    })
}
