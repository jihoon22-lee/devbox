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

use super::{submit::Refusal, takes_input};
use crate::{
    create::is_task_id,
    model::{AgentTask, AgentsError},
    prepare::{no_symlink_ancestors, private_dir},
    service::{AgentsService, Result, now_ms},
    store,
};
use data_encoding::{BASE64, HEXLOWER};
use devbox_core::Paths;
use devbox_protocol::{Done, Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use ts_rs::TS;

/// One image, and all images of an instruction together.
pub(super) const IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Images of an instruction.
pub(super) const IMAGE_COUNT: usize = 8;
/// One piece, before base64.
pub(super) const PIECE_BYTES: usize = 512 * 1024;
const NAME_CHARS: usize = 120;
/// How long an image waits for its instruction.
const UNUSED_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Behind the name of an image that is not whole.
const PART: &str = ".part";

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    pub id: String,
    pub name: String,
    /// What its first bytes say: PNG, JPEG, GIF or WebP.
    pub mime: String,
    pub size: u64,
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

/// Both IDs have to be of the shape that [`checked_ids`] asks for.
pub(crate) fn image_path(paths: &Paths, task: &str, image: &str) -> PathBuf {
    let folder = paths.data_dir.join("agents").join(task);
    folder.join("images").join(image)
}

fn is_image_id(text: &str) -> bool {
    // Other ways to write a UUID would give one image several files.
    uuid::Uuid::try_parse(text).is_ok_and(|id| id.to_string() == text)
}

fn checked_ids(task: &str, image: &str) -> std::result::Result<(), AgentsError> {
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

fn kind(bytes: &[u8]) -> Option<&'static str> {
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

struct Row {
    task: String,
    name: String,
    mime: Option<String>,
    size: u64,
    sha256: String,
    done: bool,
}

impl Row {
    fn read(tx: &Transaction<'_>, image: &str) -> rusqlite::Result<Option<Self>> {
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
    fn done(self, id: &str) -> Option<ChatImage> {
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

/// Opens a file that Devbox keeps. A link in its place is not followed.
fn open(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    let file = options
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::other("not a file"))
    }
}

fn folder_of(file: &Path) -> io::Result<&Path> {
    file.parent()
        .ok_or_else(|| io::Error::other("no folder of images"))
}

/// Adds a piece to `part` if it goes on where that ends. The length of the file then, or as an
/// error the length it has, with nothing written.
fn add(part: &Path, p: &AttachPiece, bytes: &[u8]) -> io::Result<std::result::Result<u64, u64>> {
    private_dir(folder_of(part)?)?;
    let received = match fs::symlink_metadata(part) {
        Ok(found) if found.is_file() => found.len(),
        Ok(_) => return Err(io::Error::other("not a file")),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    // Whole, but the daemon ended before it was checked: the app has no piece left to go on with.
    if received >= p.size {
        return Ok(Ok(received));
    }
    if received != p.offset {
        return Ok(Err(received));
    }
    let mut options = OpenOptions::new();
    let mut file = open(options.append(true).create(true).mode(0o600), part)?;
    file.write_all(bytes)?;
    Ok(Ok(received + bytes.len() as u64))
}

/// The bytes of an image that is not longer than one can be.
fn read(file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    file.take(IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Gives a whole `part` its own name and says its kind. A wrong one keeps its name.
fn finish(
    part: &Path,
    image: &Path,
    p: &AttachPiece,
) -> io::Result<std::result::Result<&'static str, ImageRefusal>> {
    let file = open(OpenOptions::new().read(true), part)?;
    let bytes = read(&file)?;
    if bytes.len() as u64 != p.size || HEXLOWER.encode(&Sha256::digest(&bytes)) != p.sha256 {
        return Ok(Err(ImageRefusal::Hash));
    }
    let Some(mime) = kind(&bytes) else {
        return Ok(Err(ImageRefusal::Type));
    };
    file.sync_all()?;
    fs::rename(part, image)?;
    Ok(Ok(mime))
}

/// Removes files of images from their folder. What stays has no row, so `hourly` finds it again.
fn remove(files: &[PathBuf], image: &str) {
    for file in files {
        let removed = folder_of(file)
            .and_then(no_symlink_ancestors)
            .and_then(|()| fs::remove_file(file));
        if let Err(error) = removed
            && error.kind() != ErrorKind::NotFound
        {
            tracing::warn!(%image, kind = ?error.kind(), "file of an image was not removed");
        }
    }
}

/// Removes the files in a folder of images that no row names. A name that Devbox does not give
/// stays.
fn sweep(folder: &Path, named: &HashSet<String>) -> io::Result<()> {
    let entries = match fs::read_dir(folder) {
        // Most conversations have none.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    no_symlink_ancestors(folder)?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let image = name.strip_suffix(PART).unwrap_or(name);
        if is_image_id(image) && !named.contains(image) {
            remove(&[entry.path()], image);
        }
    }
    Ok(())
}

impl AgentsService {
    fn image_files(&self, task: &str, image: &str) -> [PathBuf; 2] {
        let part = format!("{image}{PART}");
        [image, &part].map(|name| image_path(&self.paths, task, name))
    }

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
        // The preparation of a task makes its folder and takes no folder that is there, so an
        // image never makes it first.
        let own = self.paths.data_dir.join("agents").join(&p.id);
        let prepared = tokio::fs::symlink_metadata(own).await;
        if !prepared.is_ok_and(|folder| folder.is_dir()) {
            let state = serde_json::to_value(task.state).internal("state of a task")?;
            let state = state.as_str().unwrap_or_default().to_owned();
            return Err(AgentsError::BadState { state }.into());
        }
        if new {
            if p.offset != 0 {
                return Err(AgentsError::ImageOffset { received: 0 }.into());
            }
            let asked = p.clone();
            let write = self.db.write_checked(move |tx| settled(begin(tx, &asked)));
            write.await.internal("store image")?.map_err(Fail::Domain)?;
        }
        let [_, part] = self.image_files(&p.id, &p.image);
        let piece = p.clone();
        let added = tokio::task::spawn_blocking(move || add(&part, &piece, &bytes))
            .await
            .internal("add to image")?
            .internal("add to image")?;
        let received = added.map_err(|received| AgentsError::ImageOffset { received })?;
        if received < p.size {
            return Ok(AttachState {
                received,
                done: None,
            });
        }
        let done = Some(self.finish_image(p).await?);
        Ok(AttachState { received, done })
    }

    /// Checks an image of which all bytes are there. Nothing is left of a wrong one.
    async fn finish_image(&self, p: AttachPiece) -> Result<ChatImage> {
        let files = self.image_files(&p.id, &p.image);
        let ([image, part], piece) = (files.clone(), p.clone());
        let finished = tokio::task::spawn_blocking(move || finish(&part, &image, &piece))
            .await
            .internal("check image")?
            .internal("check image")?;
        let id = p.image.clone();
        let mime = match finished {
            Ok(mime) => mime,
            Err(reason) => {
                let write = self
                    .db
                    .write(move |tx| tx.execute("DELETE FROM agents_images WHERE id=?1", [id]));
                write.await.internal("forget image")?;
                remove(&files, &p.image);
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
            remove(&files, &p.image);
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
        let image = row.and_then(|row| row.done(&p.image)).ok_or_else(missing)?;
        let file = image_path(&self.paths, &p.id, &p.image);
        let read_file = tokio::task::spawn_blocking(move || {
            no_symlink_ancestors(folder_of(&file)?)?;
            let bytes = read(&open(OpenOptions::new().read(true), &file)?)?;
            Ok::<_, io::Error>((bytes.len() as u64, BASE64.encode(&bytes)))
        });
        match read_file.await.internal("read image")? {
            Ok((size, data)) if size == image.size => Ok(AttachmentData { image, data }),
            Ok(_) => Err(missing().into()),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(missing().into()),
            Err(error) => Err(error).internal("read image"),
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
                remove(&self.image_files(&p.id, &p.image), &p.image);
                rev
            }
            Err(()) => self.db.rev(),
        };
        Ok(Done {
            rev: rev.to_string(),
        })
    }

    /// Removes the images that waited a week for their instruction, and every file of an image
    /// that has no row. Folders of tasks that are not in the database stay as they are.
    pub(crate) async fn remove_unused_images(&self, now_ms: i64) -> Result<()> {
        let _images = self.chats.images.lock().await;
        let write = self.db.write_checked(move |tx| {
            let sql = "DELETE FROM agents_images WHERE used=0 AND at_ms<=?1";
            let removed = tx.execute(sql, [now_ms - UNUSED_MS])?;
            Ok(if removed == 0 { Err(()) } else { Ok(removed) })
        });
        if let Ok((count, _)) = write.await.internal("forget unused images")? {
            tracing::info!(count, "unused images were removed");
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
        let swept = tokio::task::spawn_blocking(move || {
            for (task, images) in named.iter().filter(|(task, _)| is_task_id(task)) {
                if let Err(error) = sweep(&agents.join(task).join("images"), images) {
                    tracing::warn!(agent = %task, kind = ?error.kind(), "images were not looked through");
                }
            }
        });
        swept.await.internal("look for files of images")
    }
}
