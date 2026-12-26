//! The images of an instruction. The app hands one over in pieces before the instruction is sent,
//! and it is kept in the folder of its task: `<data_dir>/agents/<task>/images/<image>`, with
//! `.part` behind the name until it is whole.
//!
//! How much of an image is there is the length of that file and nothing else. A piece that does
//! not go on there is answered with `image_offset`, and the app sends from there: after a lost
//! answer, after a piece that came twice and after a new start of the daemon.
//!
//! `Chats::images` is held while files and rows of images change. A deletion takes it to remove
//! the folder of its task, so that no late piece brings the folder back.

use super::{image_folder::Folder, submit::Refusal, takes_input};
use crate::{
    create::is_task_id,
    history::{DAY_MS, HOUR_MS, doubt},
    model::{AgentTask, AgentsError, GetAgent},
    service::{AgentsService, Result, now_ms},
    store,
};
use data_encoding::{BASE64, HEXLOWER};
use devbox_core::Paths;
use devbox_harness::model::ChatImage;
use devbox_protocol::{Done, Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io,
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::Semaphore;
use ts_rs::TS;

/// One image, and all images of an instruction together.
pub(super) const IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Images of an instruction.
pub(super) const IMAGE_COUNT: usize = 8;
/// One piece, before base64.
pub(super) const PIECE_BYTES: usize = 512 * 1024;
const NAME_CHARS: usize = 120;
/// How long an image waits for its instruction, and a file for the row of its image.
const UNUSED_MS: i64 = 7 * DAY_MS;
/// Whole images that are read for the app at the same time.
const READS: usize = 2;

/// What an image starts with, `?` for any byte. Its name and what a browser calls it say nothing.
const KINDS: [(&str, &[u8]); 5] = [
    ("image/png", b"\x89PNG\r\n\x1a\n"),
    ("image/jpeg", b"\xff\xd8\xff"),
    ("image/gif", b"GIF87a"),
    ("image/gif", b"GIF89a"),
    ("image/webp", b"RIFF????WEBP"),
];

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachPiece {
    /// The task.
    pub id: String,
    /// A UUID that the app makes, the same for every piece of the image.
    pub image: String,
    /// The name of the file without its folder, 1 to 120 characters. Only shown.
    pub name: String,
    /// Of the whole image, up to 10 MiB.
    pub size: u64,
    /// Of the whole image, 64 lower-case hex digits.
    pub sha256: String,
    /// Where in the image the piece starts.
    pub offset: u64,
    /// Up to 512 KiB in base64.
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachState {
    /// How many bytes of the image are there. The next piece starts here.
    pub received: u64,
    /// The image, once it is whole.
    pub done: Option<ChatImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetAttachment {
    /// The task.
    pub id: String,
    pub image: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentData {
    pub image: ChatImage,
    /// In base64.
    pub data: String,
}

/// Whole and partial images that no instruction has yet.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WaitingImages {
    pub images: Vec<String>,
}

/// Why an image is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ImageRefusal {
    /// Not a PNG, JPEG, GIF or WebP.
    Type,
    /// More than 10 MiB, alone or with the others that wait for an instruction.
    Size,
    /// Eight others wait for an instruction.
    Count,
    /// What came is not what was announced.
    Hash,
}

impl From<ImageRefusal> for AgentsError {
    fn from(reason: ImageRefusal) -> Self {
        AgentsError::ImageRefused { reason }
    }
}

/// Each of them is held twice for a moment: as it is, and in base64.
pub(crate) struct Reads(pub(super) Arc<Semaphore>);

impl Default for Reads {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(READS)))
    }
}

/// What Devbox keeps of the task in files. The ID has to be of the shape of one.
pub(super) fn own_folder(paths: &Paths, task: &str) -> PathBuf {
    paths.data_dir.join("agents").join(task)
}

/// Both IDs have to be of the shape that [`checked_ids`] asks for.
pub(crate) fn image_path(paths: &Paths, task: &str, image: &str) -> PathBuf {
    own_folder(paths, task).join("images").join(image)
}

pub(super) fn is_image_id(text: &str) -> bool {
    // Other ways to write a UUID would give one image several files.
    uuid::Uuid::try_parse(text).is_ok_and(|id| id.to_string() == text)
}

pub(super) fn checked_ids(task: &str, image: &str) -> std::result::Result<(), AgentsError> {
    if is_task_id(task) && is_image_id(image) {
        Ok(())
    } else {
        Err(AgentsError::InvalidInput)
    }
}

/// Whether `head` is the start of `signature`, or the other way round.
fn fits(signature: &[u8], head: &[u8]) -> bool {
    let mut pairs = signature.iter().zip(head);
    pairs.all(|(wanted, byte)| *wanted == b'?' || wanted == byte)
}

pub(super) fn kind(bytes: &[u8]) -> Option<&'static str> {
    let is =
        |(_, signature): &&(&str, &[u8])| bytes.len() >= signature.len() && fits(signature, bytes);
    KINDS.iter().find(is).map(|(mime, _)| *mime)
}

/// Takes the bytes out of a piece that can be one, before anything is looked up or written.
fn checked(p: &mut AttachPiece) -> std::result::Result<Vec<u8>, AgentsError> {
    checked_ids(&p.id, &p.image)?;
    let name = (1..=NAME_CHARS).contains(&p.name.chars().count())
        && !p.name.chars().any(|c| c.is_control() || c == '/');
    let hash = p.sha256.len() == 64
        && p.sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !name || !hash || p.data.len() > BASE64.encode_len(PIECE_BYTES) {
        return Err(AgentsError::InvalidInput);
    }
    if p.size > IMAGE_BYTES {
        return Err(ImageRefusal::Size.into());
    }
    let bytes = BASE64
        .decode(std::mem::take(&mut p.data).as_bytes())
        .map_err(|_| AgentsError::InvalidInput)?;
    let end = p.offset.checked_add(bytes.len() as u64);
    if bytes.is_empty() || bytes.len() > PIECE_BYTES || end.is_none_or(|end| end > p.size) {
        return Err(AgentsError::InvalidInput);
    }
    if p.offset == 0 && !KINDS.iter().any(|(_, signature)| fits(signature, &bytes)) {
        return Err(ImageRefusal::Type.into());
    }
    Ok(bytes)
}

pub(super) struct Row {
    pub task: String,
    name: String,
    mime: Option<String>,
    size: u64,
    pub sha256: String,
    done: bool,
}

impl Row {
    pub fn read(tx: &Transaction<'_>, image: &str) -> rusqlite::Result<Option<Self>> {
        tx.query_row(
            "SELECT chat,name,mime,size,sha256,done FROM agents_images WHERE id=?1",
            [image],
            |row| {
                Ok(Self {
                    task: row.get(0)?,
                    name: row.get(1)?,
                    mime: row.get(2)?,
                    size: row.get(3)?,
                    sha256: row.get(4)?,
                    done: row.get(5)?,
                })
            },
        )
        .optional()
    }

    fn is_of(&self, p: &AttachPiece) -> bool {
        (&self.task, &self.name, self.size, &self.sha256) == (&p.id, &p.name, p.size, &p.sha256)
    }

    /// The image, if it is whole.
    pub fn done(self, id: &str) -> Option<ChatImage> {
        let mime = self.mime.filter(|_| self.done)?;
        Some(ChatImage {
            id: id.to_owned(),
            name: self.name,
            mime,
            size: self.size,
        })
    }
}

/// The conversation that a piece is for, and the row of the image if its first piece was here.
fn found(
    tx: &Transaction<'_>,
    p: &AttachPiece,
) -> std::result::Result<(AgentTask, Option<Row>), Refusal> {
    let missing = || AgentsError::NotFound { id: p.id.clone() };
    let task = store::get(tx, &p.id)?.ok_or_else(missing)?;
    takes_input(&task)?;
    let row = Row::read(tx, &p.image)?;
    if row.as_ref().is_some_and(|row| !row.is_of(p)) {
        return Err(AgentsError::InvalidInput.into());
    }
    Ok((task, row))
}

/// Stores the row of a new image. What waits for an instruction already counts against the limits
/// of one: it is what the user has put together for the next.
fn begin(tx: &Transaction<'_>, p: &AttachPiece) -> std::result::Result<(), Refusal> {
    found(tx, p)?;
    let (count, bytes): (usize, u64) = tx.query_row(
        "SELECT count(*),ifnull(sum(size),0) FROM agents_images WHERE chat=?1 AND used=0",
        [&p.id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if count >= IMAGE_COUNT {
        return Err(AgentsError::from(ImageRefusal::Count).into());
    }
    if bytes + p.size > IMAGE_BYTES {
        return Err(AgentsError::from(ImageRefusal::Size).into());
    }
    tx.execute(
        "INSERT INTO agents_images(id,chat,name,size,sha256,at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
        params![p.image, p.id, p.name, p.size as i64, p.sha256, now_ms()],
    )?;
    Ok(())
}

/// For a transaction: a refusal undoes it, but is no error of the database.
fn settled<T>(
    asked: std::result::Result<T, Refusal>,
) -> rusqlite::Result<std::result::Result<T, AgentsError>> {
    match asked {
        Ok(value) => Ok(Ok(value)),
        Err(Refusal::Domain(error)) => Ok(Err(error)),
        Err(Refusal::Sql(error)) => Err(error),
    }
}

impl AgentsService {
    /// Takes one piece of an image. The same request again is answered with what is there.
    pub async fn attach(&self, mut p: AttachPiece) -> Result<AttachState> {
        let bytes = checked(&mut p)?;
        let _images = self.chats.images.lock().await;
        let asked = p.clone();
        let read = self.db.read(move |tx| settled(found(tx, &asked)));
        let (task, row) = read.await.internal("read image")?.map_err(Fail::Domain)?;
        let new = row.is_none();
        if let Some(done) = row.and_then(|row| row.done(&p.image)) {
            return Ok(AttachState {
                received: done.size,
                done: Some(done),
            });
        }
        if new && p.offset != 0 {
            return Err(AgentsError::ImageOffset { received: 0 }.into());
        }
        // The preparation of a task makes its folder and takes no folder that is there, so an
        // image never makes it first.
        let own = own_folder(&self.paths, &p.id);
        let made = tokio::task::spawn_blocking(move || Folder::make(&own)).await;
        let made = made.internal("folder of images")?;
        let Some(folder) = made.internal("folder of images")? else {
            let state = serde_json::to_value(task.state).internal("state of a task")?;
            let state = state.as_str().unwrap_or_default().to_owned();
            return Err(AgentsError::BadState { state }.into());
        };
        if new {
            let asked = p.clone();
            let write = self.db.write_checked(move |tx| settled(begin(tx, &asked)));
            write.await.internal("store image")?.map_err(Fail::Domain)?;
        }
        let piece = p.clone();
        let (folder, added) = tokio::task::spawn_blocking(move || {
            let added = folder.add(&piece, &bytes);
            (folder, added)
        })
        .await
        .internal("add to image")?;
        let received = added
            .internal("add to image")?
            .map_err(|received| AgentsError::ImageOffset { received })?;
        if received < p.size {
            return Ok(AttachState {
                received,
                done: None,
            });
        }
        let done = Some(self.finish_image(folder, p).await?);
        Ok(AttachState { received, done })
    }

    /// Checks an image of which all bytes are there. Nothing is left of a wrong one.
    async fn finish_image(&self, folder: Folder, p: AttachPiece) -> Result<ChatImage> {
        let piece = p.clone();
        let (folder, finished) = tokio::task::spawn_blocking(move || {
            let finished = folder.finish(&piece, File::sync_all);
            (folder, finished)
        })
        .await
        .internal("check image")?;
        let id = p.image.clone();
        let mime = match finished.internal("check image")? {
            Ok(mime) => mime,
            Err(reason) => {
                let write = self
                    .db
                    .write(move |tx| tx.execute("DELETE FROM agents_images WHERE id=?1", [id]));
                write.await.internal("forget image")?;
                folder.remove(&p.image);
                return Err(AgentsError::from(reason).into());
            }
        };
        let write = self.db.write(move |tx| {
            let sql = "UPDATE agents_images SET done=1,mime=?2 WHERE id=?1";
            tx.execute(sql, [id.as_str(), mime])
        });
        let (stored, _) = write.await.internal("store image")?;
        if stored == 0 {
            // The record of its task was deleted meanwhile.
            folder.remove(&p.image);
            return Err(AgentsError::NotFound { id: p.id }.into());
        }
        tracing::debug!(image = %p.image, size = p.size, "image kept");
        Ok(ChatImage {
            id: p.image,
            name: p.name,
            mime: mime.to_owned(),
            size: p.size,
        })
    }

    pub async fn attachments(&self, p: GetAgent) -> Result<WaitingImages> {
        let id = p.id.clone();
        let read = self.db.read(move |tx| {
            if store::get(tx, &id)?.is_none() {
                return Ok(None);
            }
            let images = tx
                .prepare("SELECT id FROM agents_images WHERE chat=?1 AND used=0")?
                .query_map([id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Some(WaitingImages { images }))
        });
        Ok(read
            .await
            .internal("read waiting images")?
            .ok_or(AgentsError::NotFound { id: p.id })?)
    }

    /// An image of a conversation, closed or not.
    pub async fn attachment(&self, p: GetAttachment) -> Result<AttachmentData> {
        checked_ids(&p.id, &p.image)?;
        let missing = || AgentsError::ImageMissing {
            id: p.image.clone(),
        };
        let asked = p.image.clone();
        let read_row = self.db.read(move |tx| Row::read(tx, &asked));
        let row = read_row.await.internal("read image")?;
        let row = row.filter(|row| row.task == p.id);
        let row = row.ok_or_else(missing)?;
        let expected = row.sha256.clone();
        let image = row.done(&p.image).ok_or_else(missing)?;
        let reads = self.chats.image_reads.0.clone();
        let one = reads.acquire_owned().await.internal("read image")?;
        let (own, id) = (own_folder(&self.paths, &p.id), p.image.clone());
        let read = tokio::task::spawn_blocking(move || {
            // Until the end of the work, which goes on when the request is given up.
            let _one = one;
            let Some(folder) = Folder::open(&own)? else {
                return Ok(None);
            };
            let bytes = folder
                .read(&id)?
                .filter(|bytes| HEXLOWER.encode(&Sha256::digest(bytes)) == expected);
            Ok::<_, io::Error>(bytes.map(|bytes| (bytes.len() as u64, BASE64.encode(&bytes))))
        });
        match read.await.internal("read image")?.internal("read image")? {
            Some((size, data)) if size == image.size => Ok(AttachmentData { image, data }),
            _ => Err(missing().into()),
        }
    }

    /// Removes an image that no instruction has. One that an instruction has stays: the row of
    /// the instruction shows it.
    pub async fn remove_attachment(&self, p: GetAttachment) -> Result<Done> {
        checked_ids(&p.id, &p.image)?;
        let _images = self.chats.images.lock().await;
        let asked = p.clone();
        let write = self.db.write_checked(move |tx| {
            let sql = "DELETE FROM agents_images WHERE id=?1 AND chat=?2 AND used=0";
            let removed = tx.execute(sql, [&asked.image, &asked.id])?;
            Ok(if removed == 0 { Err(()) } else { Ok(()) })
        });
        let rev = match write.await.internal("remove image")? {
            Ok(((), rev)) => {
                // After the row: a file without one is found again.
                self.remove_files(vec![(p.id, p.image)]).await?;
                rev
            }
            Err(()) => self.db.rev(),
        };
        Ok(Done {
            rev: rev.to_string(),
        })
    }

    /// Removes the files of images whose rows are gone. `images` are tasks and their images.
    async fn remove_files(&self, images: Vec<(String, String)>) -> Result<()> {
        let agents = self.paths.data_dir.join("agents");
        let removed = tokio::task::spawn_blocking(move || {
            let known = |(task, image): &(String, String)| checked_ids(task, image).is_ok();
            for (task, image) in images.into_iter().filter(known) {
                match Folder::open(&agents.join(task)) {
                    Ok(Some(folder)) => folder.remove(&image),
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%image, kind = ?error.kind(), "file of an image was not removed");
                    }
                }
            }
        });
        removed.await.internal("remove files of images")
    }

    /// Once a day: removes the images that waited a week for their instruction, and the files of
    /// images that have no row and are a week old. Not while the clock is in [`doubt`]. Folders of
    /// tasks that are not in the database stay as they are.
    pub(crate) async fn remove_unused_images(&self, now_ms: i64) -> Result<()> {
        let _images = self.chats.images.lock().await;
        let due = self.db.read(move |tx| {
            let last = "SELECT ran_ms FROM agents_images_upkeep";
            let last = tx.query_row(last, [], |row| row.get(0)).optional()?;
            let ran_ms: i64 = last.unwrap_or(0);
            if (0..DAY_MS).contains(&(now_ms - ran_ms)) {
                return Ok(None);
            }
            let ahead = "SELECT EXISTS(SELECT 1 FROM agents_images WHERE at_ms>?1)";
            let ahead = tx.query_row(ahead, [now_ms], |row| row.get(0))?;
            Ok(Some(doubt(ran_ms, now_ms, ahead)))
        });
        let Some(doubt) = due.await.internal("read when images were looked through")? else {
            return Ok(());
        };
        let mut ran_ms = now_ms;
        if let Some((why, wait_ms)) = doubt {
            tracing::warn!(why, hours = wait_ms / HOUR_MS, "unused images stay for now");
            // A time after which it is due again when the wait is over.
            ran_ms = now_ms - DAY_MS + wait_ms;
        } else {
            self.remove_unused_before(now_ms - UNUSED_MS).await?;
        }
        let write = self.db.write(move |tx| {
            let sql = "INSERT INTO agents_images_upkeep(one,ran_ms) VALUES(1,?1) ON CONFLICT(one) DO UPDATE SET ran_ms=excluded.ran_ms";
            tx.execute(sql, [ran_ms])
        });
        write
            .await
            .internal("note that images were looked through")?;
        Ok(())
    }

    async fn remove_unused_before(&self, limit_ms: i64) -> Result<()> {
        let write = self.db.write_checked(move |tx| {
            let sql = "DELETE FROM agents_images WHERE used=0 AND at_ms<=?1 RETURNING chat,id";
            let mut statement = tx.prepare(sql)?;
            let removed = statement.query_map([limit_ms], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let removed: Vec<_> = removed.collect::<rusqlite::Result<_>>()?;
            Ok(if removed.is_empty() {
                Err(())
            } else {
                Ok(removed)
            })
        });
        if let Ok((removed, _)) = write.await.internal("forget unused images")? {
            tracing::info!(count = removed.len(), "unused images were removed");
            self.remove_files(removed).await?;
        }
        let named = self.db.read(|tx| {
            let mut named: HashMap<String, HashSet<String>> = HashMap::new();
            let mut statement = tx.prepare(
                "SELECT c.id,i.id FROM agents_chats c LEFT JOIN agents_images i ON i.chat=c.id",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let images = named.entry(row.get(0)?).or_default();
                images.extend(row.get::<_, Option<String>>(1)?);
            }
            Ok(named)
        });
        let named = named.await.internal("read images")?;
        let agents = self.paths.data_dir.join("agents");
        let looked = tokio::task::spawn_blocking(move || {
            for (task, images) in named.iter().filter(|(task, _)| is_task_id(task)) {
                let folder = Folder::open(&agents.join(task));
                let looked = folder.and_then(|folder| {
                    folder.map_or(Ok(()), |folder| folder.remove_unnamed(images, limit_ms))
                });
                if let Err(error) = looked {
                    tracing::warn!(agent = %task, kind = ?error.kind(), "images were not looked through");
                }
            }
        });
        looked.await.internal("look for files of images")
    }
}
