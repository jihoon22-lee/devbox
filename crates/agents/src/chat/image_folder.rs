//! The folder of a conversation's images, held open. What is done here is done in the folder that
//! was looked at, also when something else gets its name meanwhile.

use super::images::{AttachPiece, IMAGE_BYTES, ImageRefusal, is_image_id, kind};
use data_encoding::HEXLOWER;
use nix::{
    dir::Dir,
    errno::Errno,
    fcntl::{AT_FDCWD, AtFlags, OFlag, OpenHow, ResolveFlag, openat, openat2, renameat},
    sys::stat::{Mode, fstatat, mkdirat},
    unistd::{UnlinkatFlags, unlinkat},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

/// In the folder of a task.
const IMAGES: &str = "images";
/// Behind the name of an image that is not whole.
const PART: &str = ".part";
const FOLDER: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_CLOEXEC);

/// Its functions take the IDs of images, which are single names.
pub(super) struct Folder(File);

fn part_of(image: &str) -> String {
    format!("{image}{PART}")
}

/// What was looked for, or `None` if it is not there.
fn there<T>(found: nix::Result<T>) -> io::Result<Option<T>> {
    match found {
        Ok(found) => Ok(Some(found)),
        Err(Errno::ENOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl Folder {
    /// No link may be on the way to it.
    fn at(path: &Path) -> io::Result<Option<Self>> {
        let no_links = ResolveFlag::RESOLVE_NO_SYMLINKS | ResolveFlag::RESOLVE_NO_MAGICLINKS;
        let how = OpenHow::new().flags(FOLDER).resolve(no_links);
        let held = there(openat2(AT_FDCWD, path, how))?;
        Ok(held.map(|held| Self(held.into())))
    }

    /// The folder of images in `own`, the folder of a task. `None` if one of them is not there.
    pub fn open(own: &Path) -> io::Result<Option<Self>> {
        Self::at(&own.join(IMAGES))
    }

    /// The same, but made if only `own` is there.
    pub fn make(own: &Path) -> io::Result<Option<Self>> {
        let Some(own) = Self::at(own)? else {
            return Ok(None);
        };
        match mkdirat(&own.0, IMAGES, Mode::S_IRWXU) {
            Ok(()) => own.0.sync_all()?,
            Err(Errno::EEXIST) => {}
            Err(error) => return Err(error.into()),
        }
        let flags = FOLDER | OFlag::O_NOFOLLOW;
        let images = File::from(openat(&own.0, IMAGES, flags, Mode::empty())?);
        images.set_permissions(Permissions::from_mode(0o700))?;
        Ok(Some(Self(images)))
    }

    /// Opens a file, or `None` if it is not there. A link in its place is not followed.
    fn file(&self, name: &str, flags: OFlag) -> io::Result<Option<File>> {
        let flags = flags | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
        let private = Mode::S_IRUSR | Mode::S_IWUSR;
        let Some(file) = there(openat(&self.0, name, flags, private))? else {
            return Ok(None);
        };
        let file = File::from(file);
        let meta = file.metadata()?;
        if meta.is_file()
            && (!flags.contains(OFlag::O_APPEND)
                || (meta.nlink() == 1
                    && meta.uid() == devbox_harness::client::own_uid()
                    && meta.mode() & 0o077 == 0))
        {
            Ok(Some(file))
        } else {
            Err(io::Error::other(
                "not a private staging file or regular image",
            ))
        }
    }

    /// Adds a piece if it goes on where the image ends. How much is there then, or as an error how
    /// much there is, with nothing written.
    pub fn add(&self, p: &AttachPiece, bytes: &[u8]) -> io::Result<Result<u64, u64>> {
        let part = part_of(&p.image);
        let append = OFlag::O_WRONLY | OFlag::O_APPEND;
        let begun = self.file(&part, append)?;
        let received = match &begun {
            Some(file) => file.metadata()?.len(),
            None => 0,
        };
        // Whole, but the daemon ended before it was checked: the app has no piece left to go on
        // with.
        if received >= p.size {
            return Ok(Ok(received));
        }
        if received != p.offset {
            return Ok(Err(received));
        }
        let new = OFlag::O_CREAT | OFlag::O_EXCL;
        let mut file = match begun {
            Some(file) => file,
            None => self.file(&part, append | new)?.ok_or(Errno::ENOENT)?,
        };
        file.write_all(bytes)?;
        Ok(Ok(received + bytes.len() as u64))
    }

    /// Checks an image of which all bytes are there, gives it its own name and says its kind. When
    /// this returns, it is on the disk under that name: `sync` is asked for the file and then for
    /// the folder. After an error of `sync` nothing of the image stays, because asked again it can
    /// say yes without that.
    pub fn finish(
        &self,
        p: &AttachPiece,
        sync: impl Fn(&File) -> io::Result<()>,
    ) -> io::Result<Result<&'static str, ImageRefusal>> {
        let part = part_of(&p.image);
        let file = self.file(&part, OFlag::O_RDONLY)?.ok_or(Errno::ENOENT)?;
        let bytes = read(&file)?;
        if bytes.len() as u64 != p.size || HEXLOWER.encode(&Sha256::digest(&bytes)) != p.sha256 {
            return Ok(Err(ImageRefusal::Hash));
        }
        let Some(mime) = kind(&bytes) else {
            return Ok(Err(ImageRefusal::Type));
        };
        let kept = sync(&file).and_then(|()| {
            renameat(&self.0, part.as_str(), &self.0, p.image.as_str())?;
            sync(&self.0)
        });
        if let Err(error) = kept {
            self.remove(&p.image);
            return Err(error);
        }
        Ok(Ok(mime))
    }

    /// The bytes of a whole image, or `None` if it is not there.
    pub fn read(&self, image: &str) -> io::Result<Option<Vec<u8>>> {
        let file = self.file(image, OFlag::O_RDONLY)?;
        file.as_ref().map(read).transpose()
    }

    /// How long a whole image is, or `None` if it is not there.
    pub fn size(&self, image: &str) -> io::Result<Option<u64>> {
        let file = self.file(image, OFlag::O_RDONLY)?;
        let size = file.map(|file| file.metadata().map(|known| known.len()));
        size.transpose()
    }

    /// Removes an image, whole or not. What cannot be removed is looked for again when it is a
    /// week old.
    pub fn remove(&self, image: &str) {
        for name in [image, &part_of(image)] {
            self.remove_file(name, image);
        }
    }

    fn remove_file(&self, name: &str, image: &str) {
        let removed = there(unlinkat(&self.0, name, UnlinkatFlags::NoRemoveDir));
        if let Err(error) = removed {
            tracing::warn!(%image, kind = ?error.kind(), "file of an image was not removed");
        }
    }

    /// Removes the files of images that are not `named`, if they were last written at `limit_ms` or
    /// before. A name that Devbox does not give stays.
    pub fn remove_unnamed(&self, named: &HashSet<String>, limit_ms: i64) -> io::Result<()> {
        let list = openat(&self.0, ".", FOLDER, Mode::empty())?;
        for entry in Dir::from_fd(list)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            let image = name.strip_suffix(PART).unwrap_or(name);
            if !is_image_id(image) || named.contains(image) {
                continue;
            }
            let found = there(fstatat(&self.0, name, AtFlags::AT_SYMLINK_NOFOLLOW))?;
            if found.is_some_and(|file| file.st_mtime.saturating_mul(1000) <= limit_ms) {
                self.remove_file(name, image);
            }
        }
        Ok(())
    }
}

/// The bytes of an image, and one more if there are more than it can have.
fn read(file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    file.take(IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}
